//! Transporte Bluetooth Classic RFCOMM + Winsock2 SDP nativo para Windows 10/11.
//!
//! En Windows, unos Redmi Buds 6 Pro ya emparejados se conectan por Bluetooth Classic
//! (A2DP + RFCOMM/SDP) y normalmente dejan de emitir balizas BLE. Este módulo:
//! 1. Enumera dispositivos Classic actualmente conectados con `BluetoothFindFirstDevice`.
//! 2. Resuelve el canal RFCOMM vía SDP (`WSALookupServiceBeginW` / `WSALookupServiceNextW`)
//!    probando los UUIDs en orden: MIUI (`0xFD2D`), XiaoAI (`0x1101-8584`), SPP estándar (`0x1101`).
//! 3. Ejecuta la autenticación mutua SAFER+ (`CommandAuth` o `RawAuth`).
//! 4. Mantiene un hilo lector dedicado con `StreamDecoder` y emite eventos `FrameReceived`.

use crate::protocol::profile::{RFCOMM_FALLBACK_CHANNEL, RFCOMM_SERVICE_UUID};

#[derive(Debug, Clone)]
pub struct ClassicDevice {
    pub name: String,
    pub mac_u64: u64,
    pub mac_str: String,
    pub connected: bool,
}

pub struct RfcommConfig {
    pub service_uuid: &'static str,
    pub channel: u8,
}

impl Default for RfcommConfig {
    fn default() -> Self {
        Self {
            service_uuid: RFCOMM_SERVICE_UUID,
            channel: RFCOMM_FALLBACK_CHANNEL,
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::mem::size_of;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };
    use std::time::{Duration, Instant};

    use async_trait::async_trait;
    use rand::RngCore;
    use tokio::sync::broadcast;
    use tracing::{info, warn};
    use uuid::Uuid;
    use windows::core::{GUID, PWSTR};
    use windows::Win32::Devices::Bluetooth::{
        BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice,
        BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BTHPROTO_RFCOMM, SOCKADDR_BTH,
    };
    use windows::Win32::Foundation::{BOOL, HANDLE, WIN32_ERROR};
    use windows::Win32::Networking::WinSock::{
        closesocket, connect, recv, send, setsockopt, socket, WSAAddressToStringW,
        WSAGetLastError, WSALookupServiceBeginW, WSALookupServiceEnd, WSALookupServiceNextW,
        WSAStartup, CSADDR_INFO, INVALID_SOCKET, LUP_FLUSHCACHE, LUP_RETURN_ADDR, SEND_RECV_FLAGS,
        SOCKADDR, SOCKET, SOCK_STREAM, SOL_SOCKET, SO_RCVTIMEO, SO_SNDTIMEO, WSADATA, WSAQUERYSETW,
    };

    use crate::protocol::auth::{AuthMode, CommandAuth, RawAuth};
    use crate::protocol::frame::{Frame, StreamDecoder};
    use crate::protocol::profile::{
        DeviceProfile, RFCOMM_FALLBACK_CHANNEL, RFCOMM_SERVICE_UUID, STANDARD_SPP_UUID,
        XIAOAI_SPP_UUID,
    };
    use crate::transport::{EarbudTransport, TransportError, TransportEvent};

    use super::ClassicDevice;

    const AF_BTH: i32 = 32;
    const NS_BTH: u32 = 16;
    const WSAEFAULT: i32 = 10014;
    const WSAETIMEDOUT: i32 = 10060;
    const WSASERVICE_NOT_FOUND: i32 = 10108;
    const WSA_E_NO_MORE: i32 = 10110;
    const WSAENOMORE: i32 = 10102;

    const ERROR_INVALID_HANDLE: u32 = 6;
    const ERROR_NO_MORE_ITEMS: u32 = 259;
    const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

    fn ensure_wsa_started() -> Result<(), TransportError> {
        let mut data = WSADATA::default();
        let rc = unsafe { WSAStartup(0x0202, &mut data) };
        if rc != 0 {
            return Err(TransportError::Io(format!("WSAStartup falló: {rc}")));
        }
        Ok(())
    }

    fn parse_guid(uuid_str: &str) -> Result<GUID, TransportError> {
        let u = Uuid::parse_str(uuid_str)
            .map_err(|e| TransportError::Io(format!("UUID inválido '{uuid_str}': {e}")))?;
        Ok(GUID::from_u128(u.as_u128()))
    }

    fn format_mac(addr: u64) -> String {
        let masked = addr & 0xFFFF_FFFF_FFFF;
        format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            (masked >> 40) & 0xFF,
            (masked >> 32) & 0xFF,
            (masked >> 24) & 0xFF,
            (masked >> 16) & 0xFF,
            (masked >> 8) & 0xFF,
            masked & 0xFF
        )
    }

    fn wide_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn set_socket_timeout(sock: SOCKET, optname: i32, ms: u32) {
        let bytes = ms.to_le_bytes();
        let _ = unsafe { setsockopt(sock, SOL_SOCKET, optname, Some(&bytes)) };
    }

    fn send_all(sock: SOCKET, data: &[u8]) -> Result<(), TransportError> {
        let mut sent = 0;
        while sent < data.len() {
            let n = unsafe { send(sock, &data[sent..], SEND_RECV_FLAGS(0)) };
            if n <= 0 {
                let err = unsafe { WSAGetLastError().0 };
                return Err(TransportError::Io(format!("send() falló (WSA {err})")));
            }
            sent += n as usize;
        }
        Ok(())
    }

    /// Enumera únicamente los dispositivos Bluetooth Classic actualmente conectados.
    pub fn list_connected_classic_devices() -> Result<Vec<ClassicDevice>, TransportError> {
        let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: BOOL(0),
            fReturnRemembered: BOOL(0),
            fReturnUnknown: BOOL(0),
            fReturnConnected: BOOL(1),
            fIssueInquiry: BOOL(0),
            cTimeoutMultiplier: 0,
            hRadio: HANDLE::default(),
        };

        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };

        let handle = match unsafe { BluetoothFindFirstDevice(&params, &mut info) } {
            Ok(h) => h,
            Err(e) => {
                let code = WIN32_ERROR::from_error(&e).map(|w| w.0).unwrap_or(0);
                if matches!(
                    code,
                    ERROR_INVALID_HANDLE | ERROR_NO_MORE_ITEMS | ERROR_DEVICE_NOT_CONNECTED
                ) {
                    return Ok(Vec::new());
                }
                return Err(TransportError::AdapterUnavailable(format!(
                    "BluetoothFindFirstDevice falló: {e}"
                )));
            }
        };

        let mut devices = Vec::new();
        loop {
            let mac_u64 = unsafe { info.Address.Anonymous.ullLong } & 0xFFFF_FFFF_FFFF;
            if info.fConnected.as_bool() && mac_u64 != 0 {
                let mac_str = format_mac(mac_u64);
                if !devices.iter().any(|d: &ClassicDevice| d.mac_u64 == mac_u64) {
                    devices.push(ClassicDevice {
                        name: wide_to_string(&info.szName),
                        mac_u64,
                        mac_str,
                        connected: true,
                    });
                }
            }

            info = BLUETOOTH_DEVICE_INFO {
                dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                ..Default::default()
            };
            if let Err(e) = unsafe { BluetoothFindNextDevice(handle, &mut info) } {
                let code = WIN32_ERROR::from_error(&e).map(|w| w.0).unwrap_or(0);
                if code != ERROR_NO_MORE_ITEMS && code != 0 {
                    warn!("BluetoothFindNextDevice terminó con error: {e}");
                }
                break;
            }
        }

        let _ = unsafe { BluetoothFindDeviceClose(handle) };
        Ok(devices)
    }

    /// Resuelve los canales RFCOMM (1..=30) expuestos por un dispositivo vía SDP nativo.
    pub fn resolve_rfcomm_channels(mac_u64: u64, uuid_str: &str) -> Vec<u8> {
        resolve_rfcomm_channels_verbose(mac_u64, uuid_str).0
    }

    /// Igual que `resolve_rfcomm_channels`, pero devuelve `(canales, detalle_diagnostico)`.
    pub fn resolve_rfcomm_channels_verbose(mac_u64: u64, uuid_str: &str) -> (Vec<u8>, String) {
        if let Err(e) = ensure_wsa_started() {
            return (Vec::new(), format!("WSAStartup error: {e}"));
        }
        let guid_res = parse_guid(uuid_str);
        let mut guid = match guid_res {
            Ok(g) => g,
            Err(e) => return (Vec::new(), format!("GUID error: {e}")),
        };

        let peer = SOCKADDR_BTH {
            addressFamily: AF_BTH as u16,
            btAddr: mac_u64,
            serviceClassId: GUID::zeroed(),
            port: 0,
        };

        let mut context = vec![0u16; 128];
        let mut ctx_len = context.len() as u32;
        let rc = unsafe {
            WSAAddressToStringW(
                (&peer as *const SOCKADDR_BTH).cast::<SOCKADDR>(),
                size_of::<SOCKADDR_BTH>() as u32,
                None,
                PWSTR(context.as_mut_ptr()),
                &mut ctx_len,
            )
        };
        if rc != 0 {
            let err = unsafe { WSAGetLastError().0 };
            return (Vec::new(), format!("WSAAddressToStringW error WSA {err}"));
        }

        let query = WSAQUERYSETW {
            dwSize: size_of::<WSAQUERYSETW>() as u32,
            lpServiceClassId: &mut guid,
            dwNameSpace: NS_BTH,
            lpszContext: PWSTR(context.as_mut_ptr()),
            ..Default::default()
        };

        let mut handle = HANDLE::default();
        if unsafe { WSALookupServiceBeginW(&query, LUP_FLUSHCACHE, &mut handle) } != 0 {
            let err = unsafe { WSAGetLastError().0 };
            if matches!(err, WSASERVICE_NOT_FOUND | WSA_E_NO_MORE | WSAENOMORE) {
                return (Vec::new(), format!("sin registros (WSA {err})"));
            }
            warn!("WSALookupServiceBeginW({uuid_str}) falló: WSA {err}");
            return (Vec::new(), format!("WSALookupServiceBeginW error WSA {err}"));
        }

        let mut channels = Vec::new();
        let mut records = 0usize;
        let mut capacity: usize = 4096;
        let mut last_err = 0i32;

        loop {
            let mut raw_buf = vec![0u64; (capacity + 7) / 8];
            let qs_ptr = raw_buf.as_mut_ptr().cast::<WSAQUERYSETW>();
            unsafe {
                (*qs_ptr).dwSize = size_of::<WSAQUERYSETW>() as u32;
            }
            let mut size = (raw_buf.len() * size_of::<u64>()) as u32;

            let next_rc =
                unsafe { WSALookupServiceNextW(handle, LUP_RETURN_ADDR, &mut size, Some(qs_ptr)) };
            if next_rc != 0 {
                let err = unsafe { WSAGetLastError().0 };
                if err == WSAEFAULT && (size as usize) > capacity && (size as usize) <= 1_048_576 {
                    capacity = size as usize;
                    continue;
                }
                last_err = err;
                break;
            }

            records += 1;
            let result = unsafe { &*qs_ptr };
            if !result.lpcsaBuffer.is_null() && result.dwNumberOfCsAddrs > 0 {
                let addrs = unsafe {
                    std::slice::from_raw_parts(
                        result.lpcsaBuffer.cast::<CSADDR_INFO>(),
                        result.dwNumberOfCsAddrs as usize,
                    )
                };
                for addr in addrs {
                    if addr.iProtocol != BTHPROTO_RFCOMM as i32 {
                        continue;
                    }
                    // Los proveedores de Windows pueden exponer el endpoint en RemoteAddr o LocalAddr.
                    for sa in [&addr.RemoteAddr, &addr.LocalAddr] {
                        if !sa.lpSockaddr.is_null()
                            && (sa.iSockaddrLength as usize) >= size_of::<SOCKADDR_BTH>()
                        {
                            let bth = unsafe {
                                std::ptr::read_unaligned(sa.lpSockaddr.cast::<SOCKADDR_BTH>())
                            };
                            let port = bth.port;
                            let family = bth.addressFamily;
                            let bt_addr = bth.btAddr;
                            if family == AF_BTH as u16
                                && (bt_addr == mac_u64 || bt_addr == 0)
                                && (1..=30).contains(&port)
                                && !channels.contains(&(port as u8))
                            {
                                channels.push(port as u8);
                            }
                        }
                    }
                }
            }
        }

        let _ = unsafe { WSALookupServiceEnd(handle) };
        let detail = if channels.is_empty() {
            format!("registros={records}, WSA={last_err}")
        } else {
            format!("registros={records}")
        };
        (channels, detail)
    }

    fn run_command_auth(sock: SOCKET) -> Result<Vec<Frame>, TransportError> {
        let mut challenge = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut challenge);

        let mut auth = CommandAuth::new();
        let initial = auth.start(challenge);
        let initial_bytes = initial.encode()?;
        send_all(sock, &initial_bytes)?;

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut next_retry = Instant::now() + Duration::from_millis(2500);
        let mut decoder = StreamDecoder::new();
        let mut buf = [0u8; 512];
        let mut leftover_frames = Vec::new();

        while !auth.is_authenticated() {
            if Instant::now() >= deadline {
                return Err(TransportError::Io(
                    "Tiempo agotado en autenticación CommandAuth".into(),
                ));
            }
            if Instant::now() >= next_retry {
                let _ = send_all(sock, &initial_bytes);
                next_retry = Instant::now() + Duration::from_millis(2500);
            }

            let n = unsafe { recv(sock, &mut buf, SEND_RECV_FLAGS(0)) };
            if n < 0 {
                let err = unsafe { WSAGetLastError().0 };
                if err == WSAETIMEDOUT {
                    continue;
                }
                return Err(TransportError::Io(format!(
                    "recv() durante CommandAuth falló (WSA {err})"
                )));
            }
            if n == 0 {
                return Err(TransportError::Io(
                    "Los audífonos cerraron el canal durante CommandAuth".into(),
                ));
            }

            for frame in decoder.push(&buf[..n as usize]) {
                if auth.is_authenticated() {
                    leftover_frames.push(frame);
                    continue;
                }
                let replies = auth.handle_frame(&frame).map_err(TransportError::Io)?;
                for reply in replies {
                    send_all(sock, &reply.encode()?)?;
                }
            }
        }

        Ok(leftover_frames)
    }

    fn run_raw_auth(sock: SOCKET) -> Result<Vec<u8>, TransportError> {
        let mut challenge = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut challenge);

        let mut auth = RawAuth::new();
        let initial_bytes = auth.start(challenge);
        send_all(sock, &initial_bytes)?;

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut next_retry = Instant::now() + Duration::from_millis(2500);
        let mut buf = [0u8; 512];

        while !auth.is_authenticated() {
            if Instant::now() >= deadline {
                return Err(TransportError::Io(
                    "Tiempo agotado en autenticación RawAuth".into(),
                ));
            }
            if Instant::now() >= next_retry {
                let _ = send_all(sock, &initial_bytes);
                next_retry = Instant::now() + Duration::from_millis(2500);
            }

            let n = unsafe { recv(sock, &mut buf, SEND_RECV_FLAGS(0)) };
            if n < 0 {
                let err = unsafe { WSAGetLastError().0 };
                if err == WSAETIMEDOUT {
                    continue;
                }
                return Err(TransportError::Io(format!(
                    "recv() durante RawAuth falló (WSA {err})"
                )));
            }
            if n == 0 {
                return Err(TransportError::Io(
                    "Los audífonos cerraron el canal durante RawAuth".into(),
                ));
            }

            let (outbound, leftover) = auth.feed(&buf[..n as usize]).map_err(TransportError::Io)?;
            for msg in outbound {
                send_all(sock, &msg)?;
            }
            if auth.is_authenticated() {
                return Ok(leftover);
            }
        }

        Ok(Vec::new())
    }

    fn is_peer_still_connected(mac_u64: u64) -> bool {
        match list_connected_classic_devices() {
            Ok(devices) => devices.iter().any(|d| d.mac_u64 == mac_u64 && d.connected),
            // Si la API temporalmente falla, no forzar desconexión por un error transitorio
            Err(_) => true,
        }
    }

    pub fn has_connected_target_device(profile: &DeviceProfile) -> bool {
        list_connected_classic_devices()
            .map(|devices| devices.iter().any(|d| d.connected && profile.matches_name(&d.name)))
            .unwrap_or(false)
    }

    pub struct RfcommTransport {
        profile: DeviceProfile,
        connected: Arc<AtomicBool>,
        socket_handle: Arc<Mutex<Option<usize>>>,
        peer_mac: Arc<Mutex<Option<u64>>>,
        tx: broadcast::Sender<TransportEvent>,
        label: String,
    }

    impl RfcommTransport {
        pub fn new(profile: DeviceProfile) -> Self {
            let (tx, _) = broadcast::channel(64);
            Self {
                profile,
                connected: Arc::new(AtomicBool::new(false)),
                socket_handle: Arc::new(Mutex::new(None)),
                peer_mac: Arc::new(Mutex::new(None)),
                tx,
                label: "Bluetooth Classic (RFCOMM)".to_string(),
            }
        }

        fn open_and_auth(
            mac_u64: u64,
            channel: u8,
            auth_mode: AuthMode,
        ) -> Result<(SOCKET, Vec<Frame>, Vec<u8>), TransportError> {
            let sock = unsafe { socket(AF_BTH, SOCK_STREAM, BTHPROTO_RFCOMM as i32) }
                .map_err(|e| TransportError::Io(format!("socket(AF_BTH) falló: {e}")))?;

            set_socket_timeout(sock, SO_RCVTIMEO, 1000);
            set_socket_timeout(sock, SO_SNDTIMEO, 2000);

            let addr = SOCKADDR_BTH {
                addressFamily: AF_BTH as u16,
                btAddr: mac_u64,
                serviceClassId: GUID::zeroed(),
                port: channel as u32,
            };

            let rc = unsafe {
                connect(
                    sock,
                    (&addr as *const SOCKADDR_BTH).cast::<SOCKADDR>(),
                    size_of::<SOCKADDR_BTH>() as i32,
                )
            };
            if rc != 0 {
                let err = unsafe { WSAGetLastError().0 };
                let _ = unsafe { closesocket(sock) };
                return Err(TransportError::Io(format!(
                    "connect(canal {channel}) falló (WSA {err})"
                )));
            }

            let auth_res = match auth_mode {
                AuthMode::Command => run_command_auth(sock).map(|frames| (frames, Vec::new())),
                AuthMode::Raw => run_raw_auth(sock).map(|bytes| (Vec::new(), bytes)),
            };

            match auth_res {
                Ok((leftover_frames, leftover_bytes)) => {
                    set_socket_timeout(sock, SO_RCVTIMEO, 250);
                    Ok((sock, leftover_frames, leftover_bytes))
                }
                Err(e) => {
                    let _ = unsafe { closesocket(sock) };
                    Err(e)
                }
            }
        }
    }

    #[async_trait]
    impl EarbudTransport for RfcommTransport {
        fn transport_name(&self) -> &'static str {
            "RFCOMM (Classic BT)"
        }

        async fn connect(&mut self) -> Result<String, TransportError> {
            let devices = list_connected_classic_devices()?;
            let target = devices
                .into_iter()
                .find(|d| self.profile.matches_name(&d.name))
                .ok_or(TransportError::DeviceNotFound)?;

            let device_name = target.name.clone();
            let mac_u64 = target.mac_u64;
            info!(
                "Dispositivo Classic encontrado: {} ({})",
                device_name, target.mac_str
            );

            let (sock, used_channel, leftover_frames, leftover_bytes) =
                tokio::task::spawn_blocking(move || {
                    ensure_wsa_started()?;

                    let mut fd2d_channels = resolve_rfcomm_channels(mac_u64, RFCOMM_SERVICE_UUID);
                    let has_fd2d_sdp = !fd2d_channels.is_empty();
                    if fd2d_channels.is_empty() {
                        fd2d_channels.push(RFCOMM_FALLBACK_CHANNEL);
                    }
                    info!(
                        "SDP {RFCOMM_SERVICE_UUID} -> canales {:?} (sdp={has_fd2d_sdp})",
                        fd2d_channels
                    );

                    let mut fd2d_err: Option<TransportError> = None;
                    for ch in fd2d_channels {
                        match Self::open_and_auth(mac_u64, ch, AuthMode::Command) {
                            Ok((sock, lf, lb)) => return Ok((sock, ch, lf, lb)),
                            Err(e) => {
                                warn!("Canal MIWEAR {ch} ({RFCOMM_SERVICE_UUID}) falló: {e}");
                                fd2d_err = Some(e);
                            }
                        }
                    }

                    // Si el dispositivo anuncia MIWEAR (0xFD2D) y todos sus canales fallaron,
                    // NO probar SPP genérico (0x1101): en multipunto devuelve datos no-auth (ej. 0x05).
                    if has_fd2d_sdp {
                        let detail = fd2d_err
                            .as_ref()
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "canal MIWEAR rechazado".to_string());
                        if is_peer_still_connected(mac_u64) {
                            return Err(TransportError::ChannelBusy(detail));
                        }
                        return Err(TransportError::Io(detail));
                    }

                    // Fallback a XiaoAI SPP solo si 0xFD2D no apareció en SDP y XiaoAI sí existe.
                    let xiaoai_channels = resolve_rfcomm_channels(mac_u64, XIAOAI_SPP_UUID);
                    if !xiaoai_channels.is_empty() {
                        info!("SDP {XIAOAI_SPP_UUID} -> canales {:?}", xiaoai_channels);
                        for ch in xiaoai_channels {
                            match Self::open_and_auth(mac_u64, ch, AuthMode::Raw) {
                                Ok((sock, lf, lb)) => return Ok((sock, ch, lf, lb)),
                                Err(e) => {
                                    warn!("Canal XiaoAI {ch} ({XIAOAI_SPP_UUID}) falló: {e}");
                                    fd2d_err = Some(e);
                                }
                            }
                        }
                    }

                    let _ = STANDARD_SPP_UUID; // reservado solo para diagnóstico en --probe
                    if let Some(err) = fd2d_err {
                        if is_peer_still_connected(mac_u64) {
                            return Err(TransportError::ChannelBusy(err.to_string()));
                        }
                        return Err(err);
                    }
                    Err(TransportError::ServiceNotFound)
                })
                .await
                .map_err(|e| TransportError::Io(e.to_string()))??;

            // Cerrar cualquier socket anterior antes de asignar el nuevo.
            if let Some(old_raw) = self.socket_handle.lock().unwrap().take() {
                let old_s = SOCKET(old_raw);
                if old_s != INVALID_SOCKET {
                    let _ = unsafe { closesocket(old_s) };
                }
            }

            self.label = format!("RFCOMM ch {used_channel}");
            *self.socket_handle.lock().unwrap() = Some(sock.0);
            *self.peer_mac.lock().unwrap() = Some(mac_u64);
            self.connected.store(true, Ordering::SeqCst);

            let _ = self.tx.send(TransportEvent::Connected {
                device_name: device_name.clone(),
            });
            use crate::protocol::commands::build_notification_ack;

            let tx_clone = self.tx.clone();
            let connected_clone = self.connected.clone();
            let sock_handle = self.socket_handle.clone();
            let peer_mac_thread = self.peer_mac.clone();
            let sock_raw = sock.0;

            let maybe_ack = |frame: &Frame| {
                if let Some(ack) = build_notification_ack(frame) {
                    if let Ok(bytes) = ack.encode() {
                        if let Ok(guard) = sock_handle.lock() {
                            if let Some(raw) = *guard {
                                let _ = send_all(SOCKET(raw), &bytes);
                            }
                        }
                    }
                }
            };

            for frame in leftover_frames {
                maybe_ack(&frame);
                let _ = self.tx.send(TransportEvent::FrameReceived(frame));
            }

            let sock_handle_thread = self.socket_handle.clone();
            std::thread::spawn(move || {
                let send_ack = |frame: &Frame| {
                    if let Some(ack) = build_notification_ack(frame) {
                        if let Ok(bytes) = ack.encode() {
                            if let Ok(guard) = sock_handle_thread.lock() {
                                if let Some(raw) = *guard {
                                    let _ = send_all(SOCKET(raw), &bytes);
                                }
                            }
                        }
                    }
                };

                let s = SOCKET(sock_raw);
                let mut decoder = StreamDecoder::new();
                if !leftover_bytes.is_empty() {
                    for frame in decoder.push(&leftover_bytes) {
                        send_ack(&frame);
                        let _ = tx_clone.send(TransportEvent::FrameReceived(frame));
                    }
                }
                let mut buf = [0u8; 512];
                let mut idle_timeouts: u32 = 0;
                let mut disconnect_reason = "Conexión RFCOMM cerrada";

                while connected_clone.load(Ordering::SeqCst) {
                    let n = unsafe { recv(s, &mut buf, SEND_RECV_FLAGS(0)) };
                    if n > 0 {
                        idle_timeouts = 0;
                        for frame in decoder.push(&buf[..n as usize]) {
                            send_ack(&frame);
                            let _ = tx_clone.send(TransportEvent::FrameReceived(frame));
                        }
                    } else if n < 0 {
                        let err = unsafe { WSAGetLastError().0 };
                        if err == WSAETIMEDOUT {
                            idle_timeouts = idle_timeouts.saturating_add(1);
                            // Cada ~2 s (8 * 250 ms) confirmar con Windows si siguen conectados.
                            if idle_timeouts >= 8 {
                                idle_timeouts = 0;
                                if !is_peer_still_connected(mac_u64) {
                                    disconnect_reason = "Audífonos desconectados de Windows";
                                    break;
                                }
                            }
                            continue;
                        }
                        break;
                    } else {
                        break;
                    }
                }

                let mut owns_current_socket = false;
                if let Ok(mut guard) = sock_handle_thread.lock() {
                    if *guard == Some(sock_raw) {
                        guard.take();
                        owns_current_socket = true;
                        let _ = unsafe { closesocket(SOCKET(sock_raw)) };
                    }
                }
                if owns_current_socket {
                    if let Ok(mut pm) = peer_mac_thread.lock() {
                        *pm = None;
                    }
                    if connected_clone.swap(false, Ordering::SeqCst) {
                        let _ = tx_clone.send(TransportEvent::Disconnected {
                            reason: disconnect_reason.into(),
                        });
                    }
                }
            });

            Ok(device_name)
        }

        async fn disconnect(&mut self) -> Result<(), TransportError> {
            self.connected.store(false, Ordering::SeqCst);
            *self.peer_mac.lock().unwrap() = None;
            if let Some(raw) = self.socket_handle.lock().unwrap().take() {
                let s = SOCKET(raw);
                if s != INVALID_SOCKET {
                    let _ = unsafe { closesocket(s) };
                }
            }
            let _ = self.tx.send(TransportEvent::Disconnected {
                reason: "Desconexión manual".into(),
            });
            Ok(())
        }

        async fn send_frame(&self, frame: &Frame) -> Result<(), TransportError> {
            if !self.connected.load(Ordering::SeqCst) {
                return Err(TransportError::NotConnected);
            }
            let bytes = frame.encode()?;
            let raw = {
                let guard = self.socket_handle.lock().unwrap();
                (*guard).ok_or(TransportError::NotConnected)?
            };
            if let Err(e) = send_all(SOCKET(raw), &bytes) {
                // Limpiar socket inmediatamente para no dejar la interfaz pegada como conectada.
                let mut closed_now = false;
                {
                    let mut guard = self.socket_handle.lock().unwrap();
                    if *guard == Some(raw) {
                        guard.take();
                        closed_now = true;
                        let _ = unsafe { closesocket(SOCKET(raw)) };
                    }
                }
                if closed_now {
                    *self.peer_mac.lock().unwrap() = None;
                    if self.connected.swap(false, Ordering::SeqCst) {
                        let _ = self.tx.send(TransportEvent::Disconnected {
                            reason: "Conexión Bluetooth perdida".into(),
                        });
                    }
                }
                return Err(e);
            }
            Ok(())
        }

        fn subscribe(&self) -> broadcast::Receiver<TransportEvent> {
            self.tx.subscribe()
        }

        fn is_connected(&self) -> bool {
            self.connected.load(Ordering::SeqCst)
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{
    has_connected_target_device, list_connected_classic_devices, resolve_rfcomm_channels,
    resolve_rfcomm_channels_verbose, RfcommTransport,
};

#[cfg(not(target_os = "windows"))]
pub fn list_connected_classic_devices() -> Result<Vec<ClassicDevice>, crate::transport::TransportError>
{
    Ok(Vec::new())
}

#[cfg(not(target_os = "windows"))]
pub fn has_connected_target_device(_profile: &crate::protocol::profile::DeviceProfile) -> bool {
    false
}
