//! Estado reactivo de la aplicación y controlador de comandos para los audífonos.

use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc, Mutex,
};

use tracing::{info, warn};

use crate::protocol::commands::{
    build_get_device_info, build_get_noise_state, build_set_anc_level, build_set_dual_connection,
    build_set_eq_preset, build_set_low_latency, build_set_noise_mode, build_set_transparency_level,
    build_set_wear_detection, opcode, parse_noise_config, parse_tlv_info, AncLevel, BatteryStatus,
    EqPreset, NoiseMode, TransparencyLevel,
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
            noise_mode: NoiseMode::Anc,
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

    pub fn apply_incoming_event(&self, event: TransportEvent) {
        let mut st = self.state.lock().unwrap();
        match event {
            TransportEvent::Connected { device_name } => {
                st.connected = true;
                st.device_name = device_name;
                st.status_message = "Conectado".to_string();
            }
            TransportEvent::Disconnected { reason } => {
                st.connected = false;
                st.status_message = format!("Desconectado: {reason}");
            }
            TransportEvent::FrameReceived(frame) => {
                st.last_rx_hex = Some(frame.to_hex());
                self.apply_frame_locked(&mut st, &frame);
            }
        }
    }

    fn apply_frame_locked(&self, st: &mut AppState, frame: &Frame) {
        match frame.opcode {
            opcode::GET_DEVICE_INFO | opcode::REPORT_STATUS => {
                let info = parse_tlv_info(&frame.payload);
                if let Some(battery) = info.battery {
                    st.battery = battery;
                }
                if let Some(mode) = info.noise_mode {
                    st.noise_mode = mode;
                    st.status_message = format!("Modo: {}", mode.label_es());
                }
                if let Some(fw) = info.firmware {
                    st.firmware = Some(fw);
                }
            }
            opcode::GET_CONFIG | opcode::NOTIFY_CONFIG => {
                if let Some((mode, level)) = parse_noise_config(&frame.payload) {
                    st.noise_mode = mode;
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
            _ => {}
        }
    }

    pub async fn execute(&self, transport: &mut dyn EarbudTransport, cmd: AppCommand) {
        let mut extra_frame: Option<Frame> = None;
        let frame_opt: Option<Frame> = match cmd {
            AppCommand::Connect => {
                let label = transport.transport_name().to_string();
                match transport.connect().await {
                    Ok(name) => {
                        let mut st = self.state.lock().unwrap();
                        st.connected = true;
                        st.device_name = name;
                        st.transport_label = label;
                        st.status_message = "Conectado".to_string();
                        drop(st);
                        extra_frame = Some(build_get_noise_state(self.next_seq()));
                        Some(build_get_device_info(self.next_seq()))
                    }
                    Err(e) => {
                        let mut st = self.state.lock().unwrap();
                        st.connected = false;
                        st.status_message = format!("Error: {e}");
                        warn!("Error al conectar: {e}");
                        None
                    }
                }
            }
            AppCommand::Disconnect => {
                let _ = transport.disconnect().await;
                let mut st = self.state.lock().unwrap();
                st.connected = false;
                st.status_message = "Desconectado".to_string();
                None
            }
            AppCommand::RefreshInfo => {
                extra_frame = Some(build_get_noise_state(self.next_seq()));
                Some(build_get_device_info(self.next_seq()))
            }
            AppCommand::RotateNoiseMode => {
                let next = {
                    let mut st = self.state.lock().unwrap();
                    let next = st.noise_mode.next_in_rotation();
                    st.noise_mode = next;
                    st.status_message = format!("Rotado a {}", next.label_es());
                    next
                };
                info!("Rotando modo de ruido a {:?}", next);
                Some(build_set_noise_mode(self.next_seq(), next))
            }
            AppCommand::SetNoiseMode(mode) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.noise_mode = mode;
                    st.status_message = format!("Modo: {}", mode.label_es());
                }
                Some(build_set_noise_mode(self.next_seq(), mode))
            }
            AppCommand::SetAncLevel(level) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.anc_level = level;
                    st.status_message = format!("Intensidad ANC: {}", level.label_es());
                }
                Some(build_set_anc_level(self.next_seq(), level))
            }
            AppCommand::SetTransparencyLevel(level) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.transparency_level = level;
                    st.status_message = format!("Transparencia: {}", level.label_es());
                }
                Some(build_set_transparency_level(self.next_seq(), level))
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
                Some(build_set_wear_detection(self.next_seq(), enabled))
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
                Some(build_set_low_latency(self.next_seq(), enabled))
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
                Some(build_set_dual_connection(self.next_seq(), enabled))
            }
            AppCommand::SetEqPreset(preset) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.eq_preset = preset;
                    st.status_message = format!("Ecualizador: {}", preset.label_es());
                }
                Some(build_set_eq_preset(self.next_seq(), preset))
            }
        };

        for frame in [frame_opt, extra_frame].into_iter().flatten() {
            {
                let mut st = self.state.lock().unwrap();
                st.last_tx_hex = Some(frame.to_hex());
            }
            if let Err(e) = transport.send_frame(&frame).await {
                let mut st = self.state.lock().unwrap();
                st.status_message = format!("Error al enviar: {e}");
                warn!("Error enviando trama {}: {e}", frame.to_hex());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::MockTransport;

    #[tokio::test]
    async fn rotate_noise_mode_updates_mock_and_state() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::new();
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        assert!(state.lock().unwrap().connected);

        // Drain initial events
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
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Off);

        // Off -> ANC
        controller
            .execute(&mut transport, AppCommand::RotateNoiseMode)
            .await;
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Anc);
    }
}
