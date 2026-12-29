//! Estado reactivo de la aplicación y controlador de comandos para los audífonos.

use std::sync::{
    atomic::{AtomicU64, AtomicU8, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use tracing::{info, warn};

use crate::protocol::commands::{
    build_get_device_info, build_get_noise_state, build_get_wear_state, build_set_anc_level,
    build_set_dual_connection, build_set_eq_preset, build_set_low_latency, build_set_noise_mode,
    build_set_transparency_level, build_set_wear_detection, opcode, parse_config_snapshot,
    parse_device_info_tlv, AncLevel, BatteryStatus, EqPreset, NoiseMode, TransparencyLevel,
    WearState,
};
use crate::protocol::frame::Frame;
use crate::transport::{EarbudTransport, TransportEvent};

/// Ventana de asentamiento para que los Redmi Buds 6 Pro completen el cambio de modo
/// (tono/transición de firmware) antes de aceptar una lectura divergente.
pub const NOISE_SETTLE_WINDOW: Duration = Duration::from_millis(1800);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IncomingOutcome {
    /// Cambió el estado de carga o colocación de algún auricular -> reconsultar `0x000B`.
    pub physical_state_changed: bool,
    /// Los audífonos rechazaron un comando `SET_DEVICE_INFO` -> reconsultar modo real de inmediato.
    pub noise_write_rejected: bool,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub connected: bool,
    pub device_name: String,
    pub transport_label: String,
    pub is_demo: bool,
    pub status_message: String,
    pub noise_mode: NoiseMode,
    /// `true` solo después de recibir el modo real vía `0xF3`/`0xF4` (`0x000B`) o fijarlo el usuario.
    pub noise_mode_known: bool,
    /// Escritura manual en curso esperando confirmación real: `(modo_objetivo, deadline, epoch)`.
    pub pending_noise: Option<(NoiseMode, Instant, u64)>,
    pub wear_state: Option<WearState>,
    pub adaptive_anc: Option<bool>,
    pub anc_level: AncLevel,
    pub transparency_level: TransparencyLevel,
    pub battery: BatteryStatus,
    pub wear_detection: bool,
    pub low_latency: bool,
    pub dual_connection: bool,
    pub eq_preset: EqPreset,
    pub firmware: Option<String>,
    pub last_tx_hex: Option<String>,
    pub last_rx_hex: Option<String>,
}

impl AppState {
    pub fn is_pending_epoch(&self, epoch: u64) -> bool {
        self.pending_noise.is_some_and(|(_, _, e)| e == epoch)
    }

    pub fn has_active_pending_noise(&self) -> bool {
        self.pending_noise
            .is_some_and(|(_, deadline, _)| Instant::now() < deadline)
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            connected: false,
            device_name: "Redmi Buds 6 Pro".to_string(),
            transport_label: "Sin conexión".to_string(),
            is_demo: false,
            status_message: "Listo para conectar".to_string(),
            noise_mode: NoiseMode::Off,
            noise_mode_known: false,
            pending_noise: None,
            wear_state: None,
            adaptive_anc: None,
            anc_level: AncLevel::Balanced,
            transparency_level: TransparencyLevel::Normal,
            battery: BatteryStatus::default(),
            wear_detection: true,
            low_latency: false,
            dual_connection: true,
            eq_preset: EqPreset::Standard,
            firmware: None,
            last_tx_hex: None,
            last_rx_hex: None,
        }
    }
}

pub type SharedState = Arc<Mutex<AppState>>;

#[derive(Debug, Clone)]
pub enum AppCommand {
    Connect,
    Disconnect,
    RefreshInfo,
    RefreshNoise,
    VerifyNoise(u64),
    RotateNoiseMode,
    SetNoiseMode(NoiseMode),
    SetAncLevel(AncLevel),
    SetTransparencyLevel(TransparencyLevel),
    SetWearDetection(bool),
    SetLowLatency(bool),
    SetDualConnection(bool),
    SetEqPreset(EqPreset),
}

pub struct Controller {
    seq: AtomicU8,
    noise_epoch: AtomicU64,
    state: SharedState,
}

impl Controller {
    pub fn new(state: SharedState) -> Self {
        Self {
            seq: AtomicU8::new(1),
            noise_epoch: AtomicU64::new(1),
            state,
        }
    }

    fn next_seq(&self) -> u8 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    fn next_noise_epoch(&self) -> u64 {
        self.noise_epoch.fetch_add(1, Ordering::Relaxed)
    }

    /// Aplica un evento entrante e indica si conviene disparar una consulta de seguimiento.
    pub fn apply_incoming_event(&self, event: TransportEvent) -> IncomingOutcome {
        let mut st = self.state.lock().unwrap();
        match event {
            TransportEvent::Connected { device_name } => {
                st.connected = true;
                st.device_name = device_name;
                st.noise_mode_known = false;
                st.pending_noise = None;
                st.wear_state = None;
                st.status_message = "Conectado · sincronizando...".to_string();
                IncomingOutcome::default()
            }
            TransportEvent::Disconnected { reason } => {
                st.connected = false;
                st.noise_mode_known = false;
                st.pending_noise = None;
                st.wear_state = None;
                st.status_message = format!("Desconectado: {reason}");
                IncomingOutcome::default()
            }
            TransportEvent::FrameReceived(frame) => {
                st.last_rx_hex = Some(frame.to_hex());
                self.apply_frame_locked(&mut st, &frame)
            }
        }
    }

    fn apply_frame_locked(&self, st: &mut AppState, frame: &Frame) -> IncomingOutcome {
        let mut outcome = IncomingOutcome::default();

        // Si el auricular rechazó el cambio de modo (STATUS != 0), limpiar pendiente y leer estado real.
        if frame.status.unwrap_or(0) != 0 {
            if frame.opcode == opcode::SET_DEVICE_INFO && st.pending_noise.is_some() {
                st.pending_noise = None;
                outcome.noise_write_rejected = true;
            }
            return outcome;
        }

        match frame.opcode {
            opcode::GET_DEVICE_INFO | opcode::REPORT_STATUS => {
                let info = parse_device_info_tlv(frame.opcode, &frame.payload);
                if let Some(raw_bat) = info.battery_raw {
                    let prev_left_ch = st.battery.left.charging;
                    let prev_right_ch = st.battery.right.charging;
                    let prev_left_ok = st.battery.left.percent.is_some();
                    let prev_right_ok = st.battery.right.percent.is_some();

                    st.battery.apply_raw_slice(&raw_bat);

                    let left_flipped = prev_left_ok
                        && st.battery.left.percent.is_some()
                        && prev_left_ch != st.battery.left.charging;
                    let right_flipped = prev_right_ok
                        && st.battery.right.percent.is_some()
                        && prev_right_ch != st.battery.right.charging;
                    if left_flipped || right_flipped {
                        outcome.physical_state_changed = true;
                    }
                }
                if let Some(fw) = info.firmware {
                    st.firmware = Some(fw);
                }
            }
            opcode::GET_CONFIG | opcode::NOTIFY_CONFIG => {
                let snap = parse_config_snapshot(&frame.payload);
                if let Some((mode, level)) = snap.noise {
                    let accept = match st.pending_noise {
                        Some((target, deadline, _)) => {
                            if mode == target {
                                st.pending_noise = None;
                                true
                            } else if Instant::now() < deadline {
                                // Ignorar lectura obsoleta/intermedia mientras el auricular termina de cambiar.
                                false
                            } else {
                                // Venció la ventana de asentamiento y el auricular sigue en otro modo.
                                st.pending_noise = None;
                                true
                            }
                        }
                        None => true,
                    };

                    if accept {
                        st.noise_mode = mode;
                        st.noise_mode_known = true;
                        match mode {
                            NoiseMode::Anc => {
                                if let Some(lvl) = AncLevel::from_byte(level) {
                                    st.anc_level = lvl;
                                }
                            }
                            NoiseMode::Transparency => {
                                if let Some(lvl) = TransparencyLevel::from_byte(level) {
                                    st.transparency_level = lvl;
                                }
                            }
                            NoiseMode::Off => {}
                        }
                        st.status_message = format!("Modo: {}", mode.label_es());
                    }
                }
                if let Some(wear) = snap.wear {
                    if let Some(prev) = st.wear_state {
                        if prev != wear {
                            outcome.physical_state_changed = true;
                        }
                    }
                    st.wear_state = Some(wear);
                }
                if let Some(adaptive) = snap.adaptive_anc {
                    st.adaptive_anc = Some(adaptive);
                }
            }
            _ => {}
        }

        outcome
    }

    /// Ejecuta un comando sobre el transporte. Si se inició un cambio manual de modo de ruido,
    /// devuelve `Some(epoch)` para que el bucle principal programe la verificación sin bloquear
    /// el canal de comandos.
    pub async fn execute(
        &self,
        transport: &mut dyn EarbudTransport,
        cmd: AppCommand,
    ) -> Option<u64> {
        let mut frames: Vec<Frame> = Vec::new();
        let mut initiated_epoch: Option<u64> = None;

        match cmd {
            AppCommand::Connect => {
                let label = transport.transport_name().to_string();
                match transport.connect().await {
                    Ok(name) => {
                        let mut st = self.state.lock().unwrap();
                        st.connected = true;
                        st.device_name = name;
                        st.transport_label = label;
                        st.noise_mode_known = false;
                        st.pending_noise = None;
                        st.wear_state = None;
                        st.status_message = "Conectado · sincronizando...".to_string();
                        drop(st);
                        frames.push(build_get_device_info(self.next_seq()));
                        frames.push(build_get_noise_state(self.next_seq()));
                        frames.push(build_get_wear_state(self.next_seq()));
                    }
                    Err(e) => {
                        let mut st = self.state.lock().unwrap();
                        st.connected = false;
                        st.noise_mode_known = false;
                        st.pending_noise = None;
                        st.wear_state = None;
                        st.status_message = format!("Error: {e}");
                        warn!("Error al conectar: {e}");
                    }
                }
            }
            AppCommand::Disconnect => {
                let _ = transport.disconnect().await;
                let mut st = self.state.lock().unwrap();
                st.connected = false;
                st.noise_mode_known = false;
                st.pending_noise = None;
                st.wear_state = None;
                st.status_message = "Desconectado".to_string();
            }
            AppCommand::RefreshInfo => {
                let skip_noise = self.state.lock().unwrap().has_active_pending_noise();
                frames.push(build_get_device_info(self.next_seq()));
                if !skip_noise {
                    frames.push(build_get_noise_state(self.next_seq()));
                }
                frames.push(build_get_wear_state(self.next_seq()));
            }
            AppCommand::RefreshNoise => {
                let skip_noise = self.state.lock().unwrap().has_active_pending_noise();
                if !skip_noise {
                    frames.push(build_get_noise_state(self.next_seq()));
                }
                frames.push(build_get_wear_state(self.next_seq()));
            }
            AppCommand::VerifyNoise(epoch) => {
                let still_pending = self.state.lock().unwrap().is_pending_epoch(epoch);
                if still_pending {
                    frames.push(build_get_noise_state(self.next_seq()));
                }
            }
            AppCommand::RotateNoiseMode => {
                let epoch = self.next_noise_epoch();
                let next = {
                    let mut st = self.state.lock().unwrap();
                    let next = if st.noise_mode_known {
                        st.noise_mode.next_in_rotation()
                    } else {
                        NoiseMode::Anc
                    };
                    st.noise_mode = next;
                    st.noise_mode_known = true;
                    st.pending_noise = Some((next, Instant::now() + NOISE_SETTLE_WINDOW, epoch));
                    st.status_message = format!("Rotado a {}", next.label_es());
                    next
                };
                info!("Rotando modo de ruido a {:?}", next);
                frames.push(build_set_noise_mode(self.next_seq(), next));
                initiated_epoch = Some(epoch);
            }
            AppCommand::SetNoiseMode(mode) => {
                let epoch = self.next_noise_epoch();
                {
                    let mut st = self.state.lock().unwrap();
                    st.noise_mode = mode;
                    st.noise_mode_known = true;
                    st.pending_noise = Some((mode, Instant::now() + NOISE_SETTLE_WINDOW, epoch));
                    st.status_message = format!("Modo: {}", mode.label_es());
                }
                frames.push(build_set_noise_mode(self.next_seq(), mode));
                initiated_epoch = Some(epoch);
            }
            AppCommand::SetAncLevel(level) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.anc_level = level;
                    st.status_message = format!("Intensidad ANC: {}", level.label_es());
                }
                frames.push(build_set_anc_level(self.next_seq(), level));
            }
            AppCommand::SetTransparencyLevel(level) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.transparency_level = level;
                    st.status_message = format!("Transparencia: {}", level.label_es());
                }
                frames.push(build_set_transparency_level(self.next_seq(), level));
            }
            AppCommand::SetWearDetection(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.wear_detection = enabled;
                    st.status_message = if enabled {
                        "Detección de oído activada".to_string()
                    } else {
                        "Detección de oído desactivada".to_string()
                    };
                }
                frames.push(build_set_wear_detection(self.next_seq(), enabled));
            }
            AppCommand::SetLowLatency(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.low_latency = enabled;
                    st.status_message = if enabled {
                        "Baja latencia activada".to_string()
                    } else {
                        "Baja latencia desactivada".to_string()
                    };
                }
                frames.push(build_set_low_latency(self.next_seq(), enabled));
            }
            AppCommand::SetDualConnection(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.dual_connection = enabled;
                    st.status_message = if enabled {
                        "Conexión dual activada".to_string()
                    } else {
                        "Conexión dual desactivada".to_string()
                    };
                }
                frames.push(build_set_dual_connection(self.next_seq(), enabled));
            }
            AppCommand::SetEqPreset(preset) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.eq_preset = preset;
                    st.status_message = format!("Ecualizador: {}", preset.label_es());
                }
                frames.push(build_set_eq_preset(self.next_seq(), preset));
            }
        }

        for (idx, frame) in frames.into_iter().enumerate() {
            if idx > 0 {
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            {
                let mut st = self.state.lock().unwrap();
                st.last_tx_hex = Some(frame.to_hex());
            }
            if let Err(e) = transport.send_frame(&frame).await {
                let mut st = self.state.lock().unwrap();
                if initiated_epoch.is_some() {
                    st.pending_noise = None;
                }
                st.status_message = format!("Error al enviar: {e}");
                warn!("Error enviando trama {}: {e}", frame.to_hex());
                return None;
            }
        }

        initiated_epoch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::MockTransport;

    #[tokio::test]
    async fn connect_syncs_real_noise_mode_ignoring_attr_04() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::with_mode(NoiseMode::Transparency);
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }

        let st = state.lock().unwrap();
        assert!(st.connected);
        assert!(st.noise_mode_known);
        assert_eq!(st.noise_mode, NoiseMode::Transparency);
        assert_eq!(
            st.wear_state,
            Some(WearState {
                left_in_ear: true,
                right_in_ear: true
            })
        );
    }

    #[tokio::test]
    async fn rotate_noise_mode_updates_mock_and_state() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::new();
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Anc);

        // ANC -> Transparency
        controller
            .execute(&mut transport, AppCommand::RotateNoiseMode)
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Transparency);

        // Transparency -> Off
        controller
            .execute(&mut transport, AppCommand::RotateNoiseMode)
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Off);

        // Off -> ANC
        controller
            .execute(&mut transport, AppCommand::RotateNoiseMode)
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Anc);
    }

    #[tokio::test]
    async fn stale_readback_during_settle_window_does_not_flicker_ui() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::with_mode(NoiseMode::Anc);
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Anc);

        // Usuario cambia a Transparencia
        let epoch = controller
            .execute(&mut transport, AppCommand::SetNoiseMode(NoiseMode::Transparency))
            .await
            .expect("debe devolver epoch pendiente");
        assert!(state.lock().unwrap().is_pending_epoch(epoch));

        // Llega una lectura obsoleta (de un sondeo previo o transición en curso) diciendo ANC
        let stale = Frame::response(
            opcode::GET_CONFIG,
            0x00,
            0x99,
            vec![0x04, 0x00, 0x0B, NoiseMode::Anc.to_byte(), 0x00],
        );
        controller.apply_incoming_event(TransportEvent::FrameReceived(stale));
        // La UI NO debe parpadear ni volver a ANC
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Transparency);
        assert!(state.lock().unwrap().is_pending_epoch(epoch));

        // Cuando llega la confirmación real de Transparencia, se limpia el estado pendiente
        let confirm = Frame::notify(
            opcode::NOTIFY_CONFIG,
            0x9A,
            vec![0x04, 0x00, 0x0B, NoiseMode::Transparency.to_byte(), 0x00],
        );
        controller.apply_incoming_event(TransportEvent::FrameReceived(confirm));
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Transparency);
        assert!(!state.lock().unwrap().is_pending_epoch(epoch));
    }

    #[test]
    fn expired_pending_noise_or_rejection_reconciles_with_device() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());

        // Simular deadline ya vencido y el auricular sigue en Off
        {
            let mut st = state.lock().unwrap();
            st.noise_mode = NoiseMode::Anc;
            st.noise_mode_known = true;
            st.pending_noise = Some((
                NoiseMode::Anc,
                Instant::now() - Duration::from_millis(10),
                42,
            ));
        }
        let real = Frame::response(
            opcode::GET_CONFIG,
            0x00,
            0x10,
            vec![0x04, 0x00, 0x0B, NoiseMode::Off.to_byte(), 0x00],
        );
        controller.apply_incoming_event(TransportEvent::FrameReceived(real));
        let st = state.lock().unwrap();
        assert_eq!(st.noise_mode, NoiseMode::Off);
        assert!(st.pending_noise.is_none());
        drop(st);

        // Si SET_DEVICE_INFO devuelve STATUS != 0, limpia pendiente y pide refresco inmediato
        {
            let mut st = state.lock().unwrap();
            st.pending_noise = Some((
                NoiseMode::Anc,
                Instant::now() + NOISE_SETTLE_WINDOW,
                43,
            ));
        }
        let err = Frame::response(opcode::SET_DEVICE_INFO, 0x01, 0x11, vec![]);
        let outcome = controller.apply_incoming_event(TransportEvent::FrameReceived(err));
        assert!(outcome.noise_write_rejected);
        assert!(state.lock().unwrap().pending_noise.is_none());
    }

    #[test]
    fn charging_and_wear_transitions_trigger_refresh_flag() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());

        // Primera lectura de batería: establece línea base (no dispara transición aún)
        let b1 = Frame::notify(opcode::REPORT_STATUS, 0x01, vec![0x04, 0x00, 90, 90, 70]);
        assert!(
            !controller
                .apply_incoming_event(TransportEvent::FrameReceived(b1))
                .physical_state_changed
        );

        // Auricular derecho entra al estuche (bit 7 encendido) -> dispara refresco
        let b2 = Frame::notify(
            opcode::REPORT_STATUS,
            0x02,
            vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70],
        );
        assert!(
            controller
                .apply_incoming_event(TransportEvent::FrameReceived(b2))
                .physical_state_changed
        );
        assert!(state.lock().unwrap().battery.right.charging);

        // Mismo estado sin cambios -> no dispara refresco repetido
        let b3 = Frame::notify(
            opcode::REPORT_STATUS,
            0x03,
            vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70],
        );
        assert!(
            !controller
                .apply_incoming_event(TransportEvent::FrameReceived(b3))
                .physical_state_changed
        );

        // Cambio en 0x000C (wear) -> dispara refresco
        let w1 = Frame::notify(opcode::NOTIFY_CONFIG, 0x04, vec![0x03, 0x00, 0x0C, 0x0C]);
        assert!(
            !controller
                .apply_incoming_event(TransportEvent::FrameReceived(w1))
                .physical_state_changed
        );
        let w2 = Frame::notify(opcode::NOTIFY_CONFIG, 0x05, vec![0x03, 0x00, 0x0C, 0x08]);
        assert!(
            controller
                .apply_incoming_event(TransportEvent::FrameReceived(w2))
                .physical_state_changed
        );
    }
}
