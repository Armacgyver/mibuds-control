pub mod mock;

#[cfg(any(target_os = "windows", feature = "ble"))]
pub mod ble;

pub mod rfcomm;

use async_trait::async_trait;
use thiserror::Error;
use tokio::sync::broadcast;

use crate::protocol::frame::Frame;

#[derive(Debug, Clone)]
pub enum TransportEvent {
    Connected { device_name: String },
    Disconnected { reason: String },
    FrameReceived(Frame),
}

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("no se encontraron audífonos Redmi / Xiaomi compatibles")]
    DeviceNotFound,
    #[error("el adaptador Bluetooth no está disponible: {0}")]
    AdapterUnavailable(String),
    #[error("servicio Xiaomi MMA (0xAF00) o características 0xAF07/0xAF08 no encontrados")]
    ServiceNotFound,
    #[error("transporte no conectado")]
    NotConnected,
    #[error("canal de control ocupado por otro dispositivo (ej. app Xiaomi Earbuds en el teléfono)")]
    ChannelBusy(String),
    #[error("error de comunicación: {0}")]
    Io(String),
    #[error("error de trama: {0}")]
    Frame(#[from] crate::protocol::frame::FrameError),
}

#[async_trait]
pub trait EarbudTransport: Send + Sync {
    fn transport_name(&self) -> &'static str;
    async fn connect(&mut self) -> Result<String, TransportError>;
    async fn disconnect(&mut self) -> Result<(), TransportError>;
    async fn send_frame(&self, frame: &Frame) -> Result<(), TransportError>;
    fn subscribe(&self) -> broadcast::Receiver<TransportEvent>;
    fn is_connected(&self) -> bool;
}
