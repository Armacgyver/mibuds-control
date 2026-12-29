//! Transporte simulado (`--demo`) para probar la interfaz, la rotación de modos
//! y los atajos globales sin audífonos físicos conectados.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use async_trait::async_trait;
use tokio::sync::{broadcast, Mutex};

use crate::protocol::commands::{attr, opcode, ConfigCode, NoiseMode};
use crate::protocol::frame::Frame;

use super::{EarbudTransport, TransportError, TransportEvent};

#[derive(Debug, Clone)]
struct MockDeviceState {
    noise_mode: NoiseMode,
    left_bat: u8,
    right_bat: u8,
    case_bat: u8,
}

impl Default for MockDeviceState {
    fn default() -> Self {
        Self {
            noise_mode: NoiseMode::Anc,
            left_bat: 92,
            right_bat: 88,
            case_bat: 0x80 | 65, // 65% cargando
        }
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
        let (tx, _) = broadcast::channel(64);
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
        // Emitir lectura inicial de batería (con attr 0x04=0x01 engañoso para probar regresión)
        let st = self.state.lock().await.clone();
        let battery_frame = Frame::response(
            opcode::GET_DEVICE_INFO,
            0x00,
            0x00,
            vec![
                0x04,
                attr::MULTI_BATTERY,
                st.left_bat,
                st.right_bat,
                st.case_bat,
                0x02,
                0x04,
                0x01,
            ],
        );
        let _ = self.tx.send(TransportEvent::FrameReceived(battery_frame));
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
                    vec![
                        0x04,
                        attr::MULTI_BATTERY,
                        st.left_bat,
                        st.right_bat,
                        st.case_bat,
                        0x02,
                        0x04,
                        0x01,
                    ],
                );
                let _ = self.tx.send(TransportEvent::FrameReceived(resp));
            }
            opcode::GET_CONFIG => {
                let cfg_id = if frame.payload.len() >= 2 {
                    u16::from_be_bytes([frame.payload[0], frame.payload[1]])
                } else {
                    0
                };
                let payload = match cfg_id {
                    0x000B => vec![0x04, 0x00, 0x0B, st.noise_mode.to_byte(), 0x00],
                    0x000C => vec![0x03, 0x00, 0x0C, 0x0C], // ambos en el oído
                    0x0025 => vec![0x03, 0x00, 0x25, 0x00],
                    _ => vec![],
                };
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
                            vec![0x04, 0x00, 0x0B, mode.to_byte(), 0x00],
                        );
                        let _ = self.tx.send(TransportEvent::FrameReceived(notify));
                    }
                } else {
                    let ack = Frame::response(opcode::SET_DEVICE_INFO, 0x00, frame.seq, vec![]);
                    let _ = self.tx.send(TransportEvent::FrameReceived(ack));
                }
            }
            opcode::SET_CONFIG => {
                let _ = ConfigCode::EffectIntensity;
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
