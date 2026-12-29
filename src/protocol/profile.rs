//! Perfil de capacidades y UUIDs Bluetooth para Redmi Buds 6 Pro.

/// Servicio BLE GATT principal del protocolo Xiaomi MMA.
pub const BLE_SERVICE_UUID: &str = "0000af00-0000-1000-8000-00805f9b34fb";
/// Característica BLE de escritura (host → audífonos).
pub const BLE_WRITE_CHAR_UUID: &str = "0000af07-0000-1000-8000-00805f9b34fb";
/// Característica BLE de notificación (audífonos → host).
pub const BLE_NOTIFY_CHAR_UUID: &str = "0000af08-0000-1000-8000-00805f9b34fb";

/// Servicio RFCOMM clásico (`MIWEAR`), normalmente canal 28.
pub const RFCOMM_SERVICE_UUID: &str = "0000fd2d-0000-1000-8000-00805f9b34fb";
pub const RFCOMM_FALLBACK_CHANNEL: u8 = 28;

/// UUID alternativo SPP XiaoAi (base no estándar).
pub const XIAOAI_SPP_UUID: &str = "00001101-0000-1000-8000-008584d01810";

/// UUID estándar Bluetooth Serial Port Profile (SPP).
pub const STANDARD_SPP_UUID: &str = "00001101-0000-1000-8000-00805f9b34fb";

#[derive(Debug, Clone)]
pub struct DeviceProfile {
    pub model_name: &'static str,
    pub match_keywords: &'static [&'static str],
    pub supports_anc: bool,
    pub supports_transparency: bool,
    pub supports_anc_levels: bool,
    pub supports_transparency_voice: bool,
    pub supports_wear_detection: bool,
    pub supports_eq: bool,
    pub supports_low_latency: bool,
    pub supports_dual_connection: bool,
}

impl DeviceProfile {
    pub fn redmi_buds_6_pro() -> Self {
        Self {
            model_name: "Redmi Buds 6 Pro",
            match_keywords: &["redmi buds 6 pro", "buds 6 pro", "redmi buds", "xiaomi"],
            supports_anc: true,
            supports_transparency: true,
            supports_anc_levels: true,
            supports_transparency_voice: true,
            supports_wear_detection: true,
            supports_eq: true,
            supports_low_latency: true,
            supports_dual_connection: true,
        }
    }

    pub fn matches_name(&self, name: &str) -> bool {
        let lower = name.to_lowercase();
        self.match_keywords.iter().any(|k| lower.contains(k))
    }
}
