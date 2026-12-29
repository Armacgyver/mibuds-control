//! Respaldo RFCOMM clásico (`AF_BTH` / canal 28 / UUID `0xFD2D`) para Windows.
//!
//! La mayoría de modelos recientes como Redmi Buds 6 Pro priorizan BLE GATT (`0xAF00`).
//! Este módulo expone las constantes y el punto de extensión para sockets RFCOMM en Windows.

use crate::protocol::profile::{RFCOMM_FALLBACK_CHANNEL, RFCOMM_SERVICE_UUID};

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
