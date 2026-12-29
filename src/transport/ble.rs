//! Transporte BLE GATT nativo mediante `btleplug` (Windows WinRT / BlueZ).
//!
//! Descubre el servicio `0xAF00` y las características:
//! - Escritura: `0xAF07`
//! - Notificación: `0xAF08`

use std::str::FromStr;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

use async_trait::async_trait;
use btleplug::api::{
    Central, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Manager, Peripheral};
use tokio::sync::{broadcast, Mutex};
use uuid::Uuid;

use crate::protocol::frame::{Frame, StreamDecoder};
use crate::protocol::profile::{
    DeviceProfile, BLE_NOTIFY_CHAR_UUID, BLE_SERVICE_UUID, BLE_WRITE_CHAR_UUID,
};

use super::{EarbudTransport, TransportError, TransportEvent};

pub struct BleTransport {
    profile: DeviceProfile,
    connected: Arc<AtomicBool>,
    peripheral: Arc<Mutex<Option<Peripheral>>>,
    write_char: Arc<Mutex<Option<Characteristic>>>,
    tx: broadcast::Sender<TransportEvent>,
}

impl BleTransport {
    pub fn new(profile: DeviceProfile) -> Self {
        let (tx, _) = broadcast::channel(64);
        Self {
            profile,
            connected: Arc::new(AtomicBool::new(false)),
            peripheral: Arc::new(Mutex::new(None)),
            write_char: Arc::new(Mutex::new(None)),
            tx,
        }
    }
}

#[async_trait]
impl EarbudTransport for BleTransport {
    fn transport_name(&self) -> &'static str {
        "BLE GATT (0xAF00)"
    }

    async fn connect(&mut self) -> Result<String, TransportError> {
        let manager = Manager::new()
            .await
            .map_err(|e| TransportError::AdapterUnavailable(e.to_string()))?;
        let adapters = manager
            .adapters()
            .await
            .map_err(|e| TransportError::AdapterUnavailable(e.to_string()))?;
        let adapter = adapters
            .into_iter()
            .next()
            .ok_or_else(|| TransportError::AdapterUnavailable("sin adaptador Bluetooth".into()))?;

        adapter
            .start_scan(ScanFilter::default())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        tokio::time::sleep(Duration::from_secs(3)).await;
        let _ = adapter.stop_scan().await;

        let peripherals = adapter
            .peripherals()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let service_uuid = Uuid::from_str(BLE_SERVICE_UUID).expect("UUID válido");
        let write_uuid = Uuid::from_str(BLE_WRITE_CHAR_UUID).expect("UUID válido");
        let notify_uuid = Uuid::from_str(BLE_NOTIFY_CHAR_UUID).expect("UUID válido");

        let mut target: Option<(Peripheral, String)> = None;
        for p in peripherals {
            let props = p.properties().await.ok().flatten();
            let name = props
                .as_ref()
                .and_then(|pr| pr.local_name.clone())
                .unwrap_or_default();
            let has_service = props
                .as_ref()
                .map(|pr| pr.services.contains(&service_uuid))
                .unwrap_or(false);

            if has_service || (!name.is_empty() && self.profile.matches_name(&name)) {
                target = Some((
                    p,
                    if name.is_empty() {
                        self.profile.model_name.to_string()
                    } else {
                        name
                    },
                ));
                break;
            }
        }

        let (peripheral, device_name) = target.ok_or(TransportError::DeviceNotFound)?;
        peripheral
            .connect()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        peripheral
            .discover_services()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let chars = peripheral.characteristics();
        let write_char = chars
            .iter()
            .find(|c| c.uuid == write_uuid)
            .cloned()
            .ok_or(TransportError::ServiceNotFound)?;
        let notify_char = chars
            .iter()
            .find(|c| c.uuid == notify_uuid)
            .cloned()
            .ok_or(TransportError::ServiceNotFound)?;

        peripheral
            .subscribe(&notify_char)
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let mut notifications = peripheral
            .notifications()
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let tx_clone = self.tx.clone();
        let connected_clone = self.connected.clone();
        tokio::spawn(async move {
            use futures::StreamExt;
            let mut decoder = StreamDecoder::new();
            let mut stream = notifications;
            while let Some(data) = stream.next().await {
                for frame in decoder.push(&data.value) {
                    let _ = tx_clone.send(TransportEvent::FrameReceived(frame));
                }
            }
            if connected_clone.swap(false, Ordering::SeqCst) {
                let _ = tx_clone.send(TransportEvent::Disconnected {
                    reason: "Notificaciones BLE cerradas".into(),
                });
            }
        });

        *self.peripheral.lock().await = Some(peripheral);
        *self.write_char.lock().await = Some(write_char);
        self.connected.store(true, Ordering::SeqCst);

        let _ = self.tx.send(TransportEvent::Connected {
            device_name: device_name.clone(),
        });
        Ok(device_name)
    }

    async fn disconnect(&mut self) -> Result<(), TransportError> {
        self.connected.store(false, Ordering::SeqCst);
        if let Some(p) = self.peripheral.lock().await.take() {
            let _ = p.disconnect().await;
        }
        *self.write_char.lock().await = None;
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
        let p_guard = self.peripheral.lock().await;
        let c_guard = self.write_char.lock().await;
        let (Some(p), Some(c)) = (p_guard.as_ref(), c_guard.as_ref()) else {
            return Err(TransportError::NotConnected);
        };

        p.write(c, &bytes, WriteType::WithoutResponse)
            .await
            .map_err(|e| TransportError::Io(e.to_string()))
    }

    fn subscribe(&self) -> broadcast::Receiver<TransportEvent> {
        self.tx.subscribe()
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
}
