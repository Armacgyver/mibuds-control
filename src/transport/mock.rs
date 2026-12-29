//! Transporte simulado (`--demo`) para probar la interfaz compacta/expandida,
//! la rotación de modos y todas las funciones de Redmi Buds 6 Pro sin Bluetooth real.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use async_trait::async_trait;
use tokio::sync::{broadcast, Mutex};

use crate::protocol::commands::{
    attr, opcode, ConfigCode, EqPreset, FindTarget, GestureAction, GestureBindings, GestureType,
    NoiseCycle, NoiseMode, SoundScene, TransparencyLevel,
};
use crate::protocol::frame::Frame;

use super::{EarbudTransport, TransportError, TransportEvent};

#[derive(Debug, Clone)]
struct MockDeviceState {
    noise_mode: NoiseMode,
    anc_level_raw: u8,
    transparency_level: TransparencyLevel,
    adaptive_anc: bool,
    adaptive_audio: bool,
    wear_detection: bool,
    dual_connection: bool,
    auto_answer: bool,
    low_latency: bool,
    eq_preset: EqPreset,
    spatial_enabled: bool,
    head_tracking: bool,
    scene_enabled: bool,
    sound_scene: SoundScene,
    gestures: GestureBindings,
    noise_cycle_left: NoiseCycle,
    noise_cycle_right: NoiseCycle,
    find_ringing: Option<FindTarget>,
    left_bat: u8,
    right_bat: u8,
    case_bat: u8,
    wear_bits: u8,
}

impl Default for MockDeviceState {
    fn default() -> Self {
        let mut gestures = GestureBindings::default();
        gestures.single_tap = (Some(GestureAction::None), Some(GestureAction::None));
        gestures.double_tap = (
            Some(GestureAction::PlayPause),
            Some(GestureAction::NextTrack),
        );
        gestures.triple_tap = (
            Some(GestureAction::PrevTrack),
            Some(GestureAction::NextTrack),
        );
        gestures.long_press = (
            Some(GestureAction::NoiseControl),
            Some(GestureAction::NoiseControl),
        );
        gestures.swipe = (
            Some(GestureAction::VolumeControl),
            Some(GestureAction::VolumeControl),
        );

        Self {
            noise_mode: NoiseMode::Anc,
            anc_level_raw: 10,
            transparency_level: TransparencyLevel::Normal,
            adaptive_anc: false,
            adaptive_audio: false,
            wear_detection: true,
            dual_connection: true,
            auto_answer: false,
            low_latency: false,
            eq_preset: EqPreset::Standard,
            spatial_enabled: false,
            head_tracking: false,
            scene_enabled: false,
            sound_scene: SoundScene::Music,
            gestures,
            noise_cycle_left: NoiseCycle::All,
            noise_cycle_right: NoiseCycle::All,
            find_ringing: None,
            left_bat: 92,
            right_bat: 88,
            case_bat: 0x80 | 65, // 65% cargando
            wear_bits: 0x0C,     // ambos puestos en el oído
        }
    }
}

impl MockDeviceState {
    fn encode_spatial(&self) -> u8 {
        let pref = 1u8; // baja latencia
        ((if self.head_tracking { 1 } else { 0 }) << 3)
            | (pref << 1)
            | (if self.spatial_enabled { 1 } else { 0 })
    }

    fn device_info_payload(&self) -> Vec<u8> {
        let name = b"Redmi Buds 6 Pro";
        let mut p = Vec::new();
        p.push((name.len() + 1) as u8);
        p.push(attr::DEVICE_NAME);
        p.extend_from_slice(name);
        // Firmware BCD 2.0.6.2 (ambos auriculares iguales)
        p.extend_from_slice(&[0x05, attr::FIRMWARE_VERSION, 0x20, 0x62, 0x20, 0x62]);
        // Hardware ID VID=0x2717 PID=0x509E
        p.extend_from_slice(&[0x05, attr::HARDWARE_ID, 0x27, 0x17, 0x50, 0x9E]);
        // Batería real [Izq, Der, Estuche]
        p.extend_from_slice(&[0x04, attr::MULTI_BATTERY, self.left_bat, self.right_bat, self.case_bat]);
        // Atributo 0x04 intencionalmente presente (NO debe interpretarse como modo ANC)
        p.extend_from_slice(&[0x02, 0x04, 0x01]);
        p
    }

    fn config_response_payload(&self, cfg_id: u16) -> Vec<u8> {
        let id = cfg_id.to_be_bytes();
        let val: Vec<u8> = match cfg_id {
            x if x == ConfigCode::Gestures as u16 => {
                let mut v = Vec::new();
                for gt in GestureType::ALL {
                    let l = self
                        .gestures
                        .get(gt, crate::protocol::commands::EarbudSide::Left)
                        .map(|a| a.wire_byte(gt))
                        .unwrap_or(0x08);
                    let r = self
                        .gestures
                        .get(gt, crate::protocol::commands::EarbudSide::Right)
                        .map(|a| a.wire_byte(gt))
                        .unwrap_or(0x08);
                    v.extend_from_slice(&[gt as u8, l, r]);
                }
                v
            }
            x if x == ConfigCode::AutoAnswer as u16 => vec![u8::from(self.auto_answer)],
            x if x == ConfigCode::DualConnection as u16 => vec![u8::from(self.dual_connection)],
            // Invertido en MMA/RCSP: 0x00 = activado
            x if x == ConfigCode::WearDetection as u16 => vec![u8::from(!self.wear_detection)],
            x if x == ConfigCode::EqPreset as u16 => vec![self.eq_preset as u8],
            x if x == ConfigCode::LongPressCycle as u16 => {
                vec![self.noise_cycle_left as u8, self.noise_cycle_right as u8]
            }
            x if x == ConfigCode::EffectIntensity as u16 => {
                let level = match self.noise_mode {
                    NoiseMode::Anc => self.anc_level_raw,
                    NoiseMode::Transparency => self.transparency_level as u8,
                    NoiseMode::Off => 0,
                };
                vec![self.noise_mode.to_byte(), level]
            }
            x if x == ConfigCode::EarbudPosition as u16 => vec![self.wear_bits],
            x if x == ConfigCode::SpatialRead as u16 => vec![self.encode_spatial()],
            x if x == ConfigCode::AdaptiveAnc as u16 => vec![u8::from(self.adaptive_anc)],
            x if x == ConfigCode::AdaptiveAudio as u16 => vec![u8::from(self.adaptive_audio)],
            x if x == ConfigCode::LowLatency as u16 => vec![u8::from(self.low_latency)],
            x if x == ConfigCode::SceneRendering as u16 => {
                vec![u8::from(self.scene_enabled), self.sound_scene as u8]
            }
            _ => return Vec::new(),
        };

        let mut payload = Vec::with_capacity(3 + val.len());
        payload.push((2 + val.len()) as u8);
        payload.push(id[0]);
        payload.push(id[1]);
        payload.extend_from_slice(&val);
        payload
    }
}

pub struct MockTransport {
    connected: Arc<AtomicBool>,
    state: Arc<Mutex<MockDeviceState>>,
    tx: broadcast::Sender<TransportEvent>,
}

impl MockTransport {
    pub fn new() -> Self {
        Self::with_mode(NoiseMode::Anc)
    }

    pub fn with_mode(noise_mode: NoiseMode) -> Self {
        let (tx, _) = broadcast::channel(128);
        Self {
            connected: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(MockDeviceState {
                noise_mode,
                ..MockDeviceState::default()
            })),
            tx,
        }
    }
}

impl Default for MockTransport {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl EarbudTransport for MockTransport {
    fn transport_name(&self) -> &'static str {
        "Demo (Simulador)"
    }

    async fn connect(&mut self) -> Result<String, TransportError> {
        let name = "Redmi Buds 6 Pro (Demo)".to_string();
        self.connected.store(true, Ordering::SeqCst);
        let _ = self.tx.send(TransportEvent::Connected {
            device_name: name.clone(),
        });
        let st = self.state.lock().await.clone();
        let info_frame = Frame::response(opcode::GET_DEVICE_INFO, 0x00, 0x00, st.device_info_payload());
        let _ = self.tx.send(TransportEvent::FrameReceived(info_frame));
        Ok(name)
    }

    async fn disconnect(&mut self) -> Result<(), TransportError> {
        self.connected.store(false, Ordering::SeqCst);
        let _ = self.tx.send(TransportEvent::Disconnected {
            reason: "Desconexión manual (demo)".into(),
        });
        Ok(())
    }

    async fn send_frame(&self, frame: &Frame) -> Result<(), TransportError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(TransportError::NotConnected);
        }

        let mut st = self.state.lock().await;
        match frame.opcode {
            opcode::GET_DEVICE_INFO => {
                let resp = Frame::response(
                    opcode::GET_DEVICE_INFO,
                    0x00,
                    frame.seq,
                    st.device_info_payload(),
                );
                let _ = self.tx.send(TransportEvent::FrameReceived(resp));
            }
            opcode::GET_CONFIG => {
                let cfg_id = if frame.payload.len() >= 2 {
                    u16::from_be_bytes([frame.payload[0], frame.payload[1]])
                } else {
                    0
                };
                let payload = st.config_response_payload(cfg_id);
                let resp = Frame::response(opcode::GET_CONFIG, 0x00, frame.seq, payload);
                let _ = self.tx.send(TransportEvent::FrameReceived(resp));
            }
            opcode::SET_DEVICE_INFO => {
                if frame.payload.len() >= 3 && frame.payload[1] == attr::ANC_MODE {
                    if let Some(mode) = NoiseMode::from_byte(frame.payload[2]) {
                        st.noise_mode = mode;
                        let ack = Frame::response(opcode::SET_DEVICE_INFO, 0x00, frame.seq, vec![]);
                        let _ = self.tx.send(TransportEvent::FrameReceived(ack));
                        let notify = Frame::notify(
                            opcode::NOTIFY_CONFIG,
                            frame.seq,
                            st.config_response_payload(ConfigCode::EffectIntensity as u16),
                        );
                        let _ = self.tx.send(TransportEvent::FrameReceived(notify));
                    }
                } else if frame.payload.len() >= 3 && frame.payload[1] == attr::WEAR_DETECTION {
                    st.wear_detection = frame.payload[2] == 0x00;
                    let ack = Frame::response(opcode::SET_DEVICE_INFO, 0x00, frame.seq, vec![]);
                    let _ = self.tx.send(TransportEvent::FrameReceived(ack));
                } else {
                    let ack = Frame::response(opcode::SET_DEVICE_INFO, 0x00, frame.seq, vec![]);
                    let _ = self.tx.send(TransportEvent::FrameReceived(ack));
                }
            }
            opcode::SET_CONFIG => {
                if frame.payload.len() >= 3 {
                    let cfg_id = u16::from_be_bytes([frame.payload[1], frame.payload[2]]);
                    let val = &frame.payload[3..];
                    match cfg_id {
                        x if x == ConfigCode::EffectIntensity as u16 && val.len() >= 2 => {
                            if let Some(m) = NoiseMode::from_byte(val[0]) {
                                match m {
                                    NoiseMode::Anc => st.anc_level_raw = val[1].min(19),
                                    NoiseMode::Transparency => {
                                        if let Some(t) = TransparencyLevel::from_byte(val[1]) {
                                            st.transparency_level = t;
                                        }
                                    }
                                    NoiseMode::Off => {}
                                }
                            }
                        }
                        x if x == ConfigCode::AdaptiveAnc as u16 && !val.is_empty() => {
                            st.adaptive_anc = val[0] == 0x01;
                        }
                        x if x == ConfigCode::AdaptiveAudio as u16 && !val.is_empty() => {
                            st.adaptive_audio = val[0] == 0x01;
                        }
                        x if x == ConfigCode::AutoAnswer as u16 && !val.is_empty() => {
                            st.auto_answer = val[0] == 0x01;
                        }
                        x if x == ConfigCode::DualConnection as u16 && !val.is_empty() => {
                            st.dual_connection = val[0] == 0x01;
                        }
                        x if x == ConfigCode::LowLatency as u16 && !val.is_empty() => {
                            st.low_latency = val[0] == 0x01;
                        }
                        x if x == ConfigCode::EqPreset as u16 && !val.is_empty() => {
                            if let Some(eq) = EqPreset::from_byte(val[0]) {
                                st.eq_preset = eq;
                            }
                        }
                        x if x == ConfigCode::SpatialWrite as u16 && !val.is_empty() => {
                            let (sp, _pref, head, _sur) =
                                crate::protocol::commands::decode_spatial_byte(val[0]);
                            st.spatial_enabled = sp;
                            st.head_tracking = head;
                        }
                        x if x == ConfigCode::SceneRendering as u16 && !val.is_empty() => {
                            st.scene_enabled = val[0] == 0x01;
                            if let Some(&b) = val.get(1) {
                                if let Some(sc) = SoundScene::from_byte(b) {
                                    st.sound_scene = sc;
                                }
                            }
                        }
                        x if x == ConfigCode::Gestures as u16 && val.len() >= 3 => {
                            if let Some(gt) = GestureType::from_byte(val[0]) {
                                if val[1] != 0xFF {
                                    if let Some(act) = GestureAction::from_wire_byte(val[1], gt) {
                                        st.gestures.set(
                                            gt,
                                            crate::protocol::commands::EarbudSide::Left,
                                            act,
                                        );
                                    }
                                }
                                if val[2] != 0xFF {
                                    if let Some(act) = GestureAction::from_wire_byte(val[2], gt) {
                                        st.gestures.set(
                                            gt,
                                            crate::protocol::commands::EarbudSide::Right,
                                            act,
                                        );
                                    }
                                }
                            }
                        }
                        x if x == ConfigCode::LongPressCycle as u16 && val.len() >= 2 => {
                            if val[0] != 0xFF {
                                if let Some(c) = NoiseCycle::from_byte(val[0]) {
                                    st.noise_cycle_left = c;
                                }
                            }
                            if val[1] != 0xFF {
                                if let Some(c) = NoiseCycle::from_byte(val[1]) {
                                    st.noise_cycle_right = c;
                                }
                            }
                        }
                        x if x == ConfigCode::FindDevice as u16 && val.len() >= 2 => {
                            if val[0] == 0x01 {
                                st.find_ringing = match val[1] {
                                    0x01 => Some(FindTarget::Left),
                                    0x02 => Some(FindTarget::Right),
                                    _ => Some(FindTarget::Both),
                                };
                            } else {
                                st.find_ringing = None;
                            }
                        }
                        _ => {}
                    }
                }
                let ack = Frame::response(opcode::SET_CONFIG, 0x00, frame.seq, vec![]);
                let _ = self.tx.send(TransportEvent::FrameReceived(ack));
            }
            _ => {
                let ack = Frame::response(frame.opcode, 0x00, frame.seq, vec![]);
                let _ = self.tx.send(TransportEvent::FrameReceived(ack));
            }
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
