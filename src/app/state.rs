//! Estado reactivo de la aplicación y controlador de comandos para los audífonos.

use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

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
    state: SharedState,
}

impl Controller {
    pub fn new(state: SharedState) -> Self {
        Self {
            seq: AtomicU8::new(1),
            state,
        }
    }

    fn next_seq(&self) -> u8 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    /// Aplica un evento entrante. Devuelve `true` si cambió el estado de carga o colocación
    /// de algún auricular (p. ej. al quitarse uno y guardarlo en el estuche), para que el bucle
    /// de fondo vuelva a consultar el modo de ruido real (`0x000B`).
    pub fn apply_incoming_event(&self, event: TransportEvent) -> bool {
        let mut st = self.state.lock().unwrap();
        match event {
            TransportEvent::Connected { device_name } => {
                st.connected = true;
                st.device_name = device_name;
                st.noise_mode_known = false;
                st.wear_state = None;
                st.status_message = "Conectado · sincronizando...".to_string();
                false
            }
            TransportEvent::Disconnected { reason } => {
                st.connected = false;
                st.noise_mode_known = false;
                st.wear_state = None;
                st.status_message = format!("Desconectado: {reason}");
                false
            }
            TransportEvent::FrameReceived(frame) => {
                st.last_rx_hex = Some(frame.to_hex());
                self.apply_frame_locked(&mut st, &frame)
            }
        }
    }

    fn apply_frame_locked(&self, st: &mut AppState, frame: &Frame) -> bool {
        // Ignorar respuestas de error (STATUS != 0)
        if frame.status.unwrap_or(0) != 0 {
            return false;
        }

        let mut physical_state_changed = false;
        match frame.opcode {
            opcode::GET_DEVICE_INFO | opcode::REPORT_STATUS => {
                let info = parse_device_info_tlv(frame.opcode, &frame.payload);
                if let Some(raw_bat) = info.battery_raw {
                    let prev_left_ch = st.battery.left.charging;
                    let prev_right_ch = st.battery.right.charging;
                    let prev_left_ok = st.battery.left.percent.is_some();
                    let prev_right_ok = st.battery.right.percent.is_some();

                    st.battery.apply_raw_slice(&raw_bat);

                    let left_flipped =
                        prev_left_ok && st.battery.left.percent.is_some() && prev_left_ch != st.battery.left.charging;
                    let right_flipped =
                        prev_right_ok && st.battery.right.percent.is_some() && prev_right_ch != st.battery.right.charging;
                    if left_flipped || right_flipped {
                        physical_state_changed = true;
                    }
                }
                if let Some(fw) = info.firmware {
                    st.firmware = Some(fw);
                }
            }
            opcode::GET_CONFIG | opcode::NOTIFY_CONFIG => {
                let snap = parse_config_snapshot(&frame.payload);
                if let Some((mode, level)) = snap.noise {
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
                if let Some(wear) = snap.wear {
                    if let Some(prev) = st.wear_state {
                        if prev != wear {
                            physical_state_changed = true;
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

        physical_state_changed
    }

    pub async fn execute(&self, transport: &mut dyn EarbudTransport, cmd: AppCommand) {
        let mut frames: Vec<Frame> = Vec::new();
        let mut delay_before_readback = false;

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
                st.wear_state = None;
                st.status_message = "Desconectado".to_string();
            }
            AppCommand::RefreshInfo => {
                frames.push(build_get_device_info(self.next_seq()));
                frames.push(build_get_noise_state(self.next_seq()));
                frames.push(build_get_wear_state(self.next_seq()));
            }
            AppCommand::RefreshNoise => {
                frames.push(build_get_noise_state(self.next_seq()));
                frames.push(build_get_wear_state(self.next_seq()));
            }
            AppCommand::RotateNoiseMode => {
                let next = {
                    let mut st = self.state.lock().unwrap();
                    let next = if st.noise_mode_known {
                        st.noise_mode.next_in_rotation()
                    } else {
                        NoiseMode::Anc
                    };
                    st.noise_mode = next;
                    st.noise_mode_known = true;
                    st.status_message = format!("Rotado a {}", next.label_es());
                    next
                };
                info!("Rotando modo de ruido a {:?}", next);
                frames.push(build_set_noise_mode(self.next_seq(), next));
                delay_before_readback = true;
            }
            AppCommand::SetNoiseMode(mode) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.noise_mode = mode;
                    st.noise_mode_known = true;
                    st.status_message = format!("Modo: {}", mode.label_es());
                }
                frames.push(build_set_noise_mode(self.next_seq(), mode));
                delay_before_readback = true;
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
                st.status_message = format!("Error al enviar: {e}");
                warn!("Error enviando trama {}: {e}", frame.to_hex());
                return;
            }
        }

        // Confirmar el modo real tras cambiarlo (si el audífono lo rechazó por estar en el estuche,
        // la lectura `0xF3 0x000B` corrige la interfaz automáticamente).
        if delay_before_readback {
            tokio::time::sleep(Duration::from_millis(350)).await;
            let verify = build_get_noise_state(self.next_seq());
            let _ = transport.send_frame(&verify).await;
        }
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

    #[test]
    fn charging_and_wear_transitions_trigger_refresh_flag() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());

        // Primera lectura de batería: establece línea base (no dispara transición aún)
        let b1 = Frame::notify(opcode::REPORT_STATUS, 0x01, vec![0x04, 0x00, 90, 90, 70]);
        assert!(!controller.apply_incoming_event(TransportEvent::FrameReceived(b1)));

        // Auricular derecho entra al estuche (bit 7 encendido) -> dispara refresco
        let b2 = Frame::notify(
            opcode::REPORT_STATUS,
            0x02,
            vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70],
        );
        assert!(controller.apply_incoming_event(TransportEvent::FrameReceived(b2)));
        assert!(state.lock().unwrap().battery.right.charging);

        // Mismo estado sin cambios -> no dispara refresco repetido
        let b3 = Frame::notify(
            opcode::REPORT_STATUS,
            0x03,
            vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70],
        );
        assert!(!controller.apply_incoming_event(TransportEvent::FrameReceived(b3)));

        // Cambio en 0x000C (wear) -> dispara refresco
        let w1 = Frame::notify(opcode::NOTIFY_CONFIG, 0x04, vec![0x03, 0x00, 0x0C, 0x0C]);
        assert!(!controller.apply_incoming_event(TransportEvent::FrameReceived(w1)));
        let w2 = Frame::notify(opcode::NOTIFY_CONFIG, 0x05, vec![0x03, 0x00, 0x0C, 0x08]);
        assert!(controller.apply_incoming_event(TransportEvent::FrameReceived(w2)));
    }
}
