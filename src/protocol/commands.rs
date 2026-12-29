//! Constructores y decodificadores de comandos Xiaomi MMA para Redmi Buds 6 Pro.

use serde::{Deserialize, Serialize};

use super::frame::Frame;

/// Opcodes principales del protocolo Xiaomi MMA / miwear.
pub mod opcode {
    pub const GET_DEVICE_INFO: u8 = 0x02;
    pub const SET_DEVICE_INFO: u8 = 0x08;
    pub const GET_DEVICE_RUN_INFO: u8 = 0x09;
    pub const SET_COMM_CHANNEL: u8 = 0x0A;
    pub const WAKE_CLASSIC_BT: u8 = 0x0B;
    pub const REPORT_STATUS: u8 = 0x0E;
    pub const AUTH: u8 = 0x50;
    pub const SET_CONFIG: u8 = 0xF2;
    pub const GET_CONFIG: u8 = 0xF3;
    pub const NOTIFY_CONFIG: u8 = 0xF4;
}

/// Atributos para `GET_DEVICE_INFO` (0x02) y `SET_DEVICE_INFO` (0x08).
pub mod attr {
    pub const ANC_MODE: u8 = 0x04;
    pub const WEAR_DETECTION: u8 = 0x06;
    pub const MULTI_BATTERY: u8 = 0x07;
}

/// Códigos de configuración (`SET_CONFIG` 0xF2 / `GET_CONFIG` 0xF3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ConfigCode {
    Gestures = 0x02,
    AutoAnswer = 0x03,
    DualConnection = 0x04,
    WearDetection = 0x06,
    EqPreset = 0x07,
    LongPressCycle = 0x0A,
    EffectIntensity = 0x0B,
    EarbudPosition = 0x0C,
    LowLatency = 0x0D,
    AdaptiveAnc = 0x25,
    AdaptiveAudio = 0x29,
    EqCurve = 0x37,
    CustomAnc = 0x3B,
}

/// Modo de control de ruido ambiental (característica principal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum NoiseMode {
    Off = 0x00,
    #[default]
    Anc = 0x01,
    Transparency = 0x02,
}

impl NoiseMode {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x00 => Some(Self::Off),
            0x01 => Some(Self::Anc),
            0x02 => Some(Self::Transparency),
            _ => None,
        }
    }

    pub fn to_byte(self) -> u8 {
        self as u8
    }

    /// Orden de rotación principal: Cancelación → Transparencia → Desactivado.
    pub fn next_in_rotation(self) -> Self {
        match self {
            Self::Anc => Self::Transparency,
            Self::Transparency => Self::Off,
            Self::Off => Self::Anc,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Anc => "Cancelación (ANC)",
            Self::Transparency => "Transparencia",
            Self::Off => "Desactivado",
        }
    }

    pub fn short_label_es(self) -> &'static str {
        match self {
            Self::Anc => "ANC",
            Self::Transparency => "Transp.",
            Self::Off => "Off",
        }
    }
}

/// Intensidad de cancelación activa de ruido (Redmi Buds 6 Pro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AncLevel {
    #[default]
    Balanced = 0x00,
    Light = 0x01,
    Deep = 0x02,
    Adaptive = 0x03,
}

impl AncLevel {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x00 => Some(Self::Balanced),
            0x01 => Some(Self::Light),
            0x02 => Some(Self::Deep),
            0x03 => Some(Self::Adaptive),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Adaptive => "Adaptativo",
            Self::Light => "Ligero",
            Self::Balanced => "Equilibrado",
            Self::Deep => "Profundo",
        }
    }
}

/// Submodo de transparencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TransparencyLevel {
    #[default]
    Normal = 0x00,
    EnhancedVoices = 0x01,
}

impl TransparencyLevel {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x00 => Some(Self::Normal),
            0x01 => Some(Self::EnhancedVoices),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::EnhancedVoices => "Mejorar voces",
        }
    }
}

/// Presets de ecualizador soportados por la app Xiaomi Earbuds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EqPreset {
    #[default]
    Standard = 0x00,
    EnhancedVocals = 0x01,
    EnhancedBass = 0x02,
    EnhancedTreble = 0x03,
    VolumeBoost = 0x04,
}

impl EqPreset {
    pub const ALL: [EqPreset; 5] = [
        EqPreset::Standard,
        EqPreset::EnhancedVocals,
        EqPreset::EnhancedBass,
        EqPreset::EnhancedTreble,
        EqPreset::VolumeBoost,
    ];

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Standard => "Estándar",
            Self::EnhancedVocals => "Mejorar voces",
            Self::EnhancedBass => "Mejorar graves",
            Self::EnhancedTreble => "Mejorar agudos",
            Self::VolumeBoost => "Aumento de volumen",
        }
    }
}

/// Lectura individual de batería (auricular izq., der. o estuche).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct BatteryReading {
    pub percent: Option<u8>,
    pub charging: bool,
}

impl BatteryReading {
    /// Decodifica un byte de batería Xiaomi MMA: `bit7` = cargando, `0xFF` = desconocido.
    pub fn from_byte(b: u8) -> Self {
        if b == 0xFF {
            return Self {
                percent: None,
                charging: false,
            };
        }
        let charging = (b & 0x80) != 0;
        let level = b & 0x7F;
        if level > 100 {
            Self {
                percent: None,
                charging: false,
            }
        } else {
            Self {
                percent: Some(level),
                charging,
            }
        }
    }

    pub fn display(&self) -> String {
        match (self.percent, self.charging) {
            (Some(p), true) => format!("{p}%+"),
            (Some(p), false) => format!("{p}%"),
            (None, _) => "--".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct BatteryStatus {
    pub left: BatteryReading,
    pub right: BatteryReading,
    pub case: BatteryReading,
}

impl BatteryStatus {
    pub fn from_bytes(left: u8, right: u8, case: u8) -> Self {
        Self {
            left: BatteryReading::from_byte(left),
            right: BatteryReading::from_byte(right),
            case: BatteryReading::from_byte(case),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceInfo {
    pub battery: Option<BatteryStatus>,
    pub noise_mode: Option<NoiseMode>,
    pub firmware: Option<String>,
}

/// Construye `GET_DEVICE_INFO` solicitando todos los campos (`0xFFFFFFFF`).
pub fn build_get_device_info(seq: u8) -> Frame {
    Frame::request(opcode::GET_DEVICE_INFO, seq, vec![0xFF, 0xFF, 0xFF, 0xFF])
}

/// Construye comando para cambiar el modo de ruido (`ANC` / `Transparencia` / `Off`).
pub fn build_set_noise_mode(seq: u8, mode: NoiseMode) -> Frame {
    Frame::request(opcode::SET_DEVICE_INFO, seq, vec![0x02, attr::ANC_MODE, mode.to_byte()])
}

/// Lee el estado actual de control de ruido (`GET_CONFIG` 0xF3, config `0x000B`).
pub fn build_get_noise_state(seq: u8) -> Frame {
    Frame::request(opcode::GET_CONFIG, seq, vec![0x00, 0x0B])
}

/// Construye comando `SET_CONFIG` (0xF2) para intensidad de ANC o transparencia.
pub fn build_set_anc_level(seq: u8, level: AncLevel) -> Frame {
    Frame::request(
        opcode::SET_CONFIG,
        seq,
        vec![0x04, 0x00, ConfigCode::EffectIntensity as u8, NoiseMode::Anc.to_byte(), level as u8],
    )
}

pub fn build_set_transparency_level(seq: u8, level: TransparencyLevel) -> Frame {
    Frame::request(
        opcode::SET_CONFIG,
        seq,
        vec![
            0x04,
            0x00,
            ConfigCode::EffectIntensity as u8,
            NoiseMode::Transparency.to_byte(),
            level as u8,
        ],
    )
}

/// Detección de oído (en el protocolo MMA `0x00` = activado, `0x01` = desactivado).
pub fn build_set_wear_detection(seq: u8, enabled: bool) -> Frame {
    let value = if enabled { 0x00 } else { 0x01 };
    Frame::request(opcode::SET_DEVICE_INFO, seq, vec![0x02, attr::WEAR_DETECTION, value])
}

pub fn build_set_eq_preset(seq: u8, preset: EqPreset) -> Frame {
    Frame::request(
        opcode::SET_CONFIG,
        seq,
        vec![0x02, ConfigCode::EqPreset as u8, preset as u8],
    )
}

pub fn build_set_low_latency(seq: u8, enabled: bool) -> Frame {
    Frame::request(
        opcode::SET_CONFIG,
        seq,
        vec![0x02, ConfigCode::LowLatency as u8, if enabled { 0x01 } else { 0x00 }],
    )
}

pub fn build_set_dual_connection(seq: u8, enabled: bool) -> Frame {
    Frame::request(
        opcode::SET_CONFIG,
        seq,
        vec![0x02, ConfigCode::DualConnection as u8, if enabled { 0x01 } else { 0x00 }],
    )
}

pub fn build_get_config(seq: u8, code: ConfigCode) -> Frame {
    Frame::request(opcode::GET_CONFIG, seq, vec![0x00, code as u8])
}

/// Parsea registros `[len: u8][config_id: u16 BE][val: len-2 bytes]` de `0xF3`/`0xF4`.
pub fn parse_config_records(data: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut records = Vec::new();
    let mut pos = 0;

    while pos + 3 <= data.len() {
        let len = data[pos] as usize;
        if len < 2 {
            break;
        }
        let config_id = u16::from_be_bytes([data[pos + 1], data[pos + 2]]);
        let end = if len == 255 {
            if config_id != 0x0034 || pos + 5 > data.len() {
                break;
            }
            let ext_len = u16::from_be_bytes([data[pos + 3], data[pos + 4]]) as usize;
            pos + 5 + ext_len
        } else {
            pos + 1 + len
        };
        if end > data.len() {
            break;
        }
        records.push((config_id, data[pos + 3..end].to_vec()));
        pos = end;
    }

    records
}

/// Extrae `(NoiseMode, level)` desde un registro de configuración `0x000B` (11).
pub fn parse_noise_config(data: &[u8]) -> Option<(NoiseMode, u8)> {
    for (config_id, val) in parse_config_records(data) {
        if config_id == 0x000B && val.len() >= 2 {
            let mode = NoiseMode::from_byte(val[0])?;
            return Some((mode, val[1]));
        }
    }
    None
}

/// Parsea campos TLV `(len, attr_type, value...)` presentes en respuestas `0x02` y reportes `0x0E`.
pub fn parse_tlv_info(payload: &[u8]) -> DeviceInfo {
    let mut info = DeviceInfo::default();
    let mut i = 0;

    while i + 1 < payload.len() {
        let len = payload[i] as usize;
        if len == 0 || i + 1 + len > payload.len() {
            break;
        }
        let attr_type = payload[i + 1];
        let val = &payload[i + 2..i + 1 + len];

        match attr_type {
            attr::MULTI_BATTERY if val.len() >= 3 => {
                info.battery = Some(BatteryStatus::from_bytes(val[0], val[1], val[2]));
            }
            attr::ANC_MODE if !val.is_empty() => {
                info.noise_mode = NoiseMode::from_byte(val[0]);
            }
            0x01 if !val.is_empty() => {
                let s = String::from_utf8_lossy(val).trim_matches('\0').to_string();
                if !s.is_empty() {
                    info.firmware = Some(s);
                }
            }
            _ => {}
        }

        i += 1 + len;
    }

    info
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::frame::Frame;

    #[test]
    fn noise_mode_rotation_cycle() {
        assert_eq!(NoiseMode::Anc.next_in_rotation(), NoiseMode::Transparency);
        assert_eq!(NoiseMode::Transparency.next_in_rotation(), NoiseMode::Off);
        assert_eq!(NoiseMode::Off.next_in_rotation(), NoiseMode::Anc);
    }

    #[test]
    fn battery_decoding_with_charging_and_unknown() {
        // Fixture real documentado: C5 C9 1E => Izq 69%+, Der 73%+, Estuche 30%
        let b = BatteryStatus::from_bytes(0xC5, 0xC9, 0x1E);
        assert_eq!(b.left.percent, Some(69));
        assert!(b.left.charging);
        assert_eq!(b.left.display(), "69%+");
        assert_eq!(b.right.percent, Some(73));
        assert!(b.right.charging);
        assert_eq!(b.case.percent, Some(30));
        assert!(!b.case.charging);

        let unknown = BatteryReading::from_byte(0xFF);
        assert_eq!(unknown.percent, None);
        assert_eq!(unknown.display(), "--");
    }

    #[test]
    fn parse_official_battery_tlv_frame() {
        let raw = hex::decode("fedcba00020007000004070506ffef").unwrap();
        let frame = Frame::decode(&raw).unwrap();
        let info = parse_tlv_info(&frame.payload);
        let b = info.battery.unwrap();
        assert_eq!(b.left.percent, Some(5));
        assert_eq!(b.right.percent, Some(6));
        assert_eq!(b.case.percent, None);
    }

    #[test]
    fn parse_real_noise_notify_fixture() {
        let raw = hex::decode("fedcbac7f400067104000b0000ef").unwrap();
        let frame = Frame::decode(&raw).unwrap();
        assert_eq!(parse_noise_config(&frame.payload), Some((NoiseMode::Off, 0)));
    }

    #[test]
    fn build_noise_config_frames_match_spec() {
        assert_eq!(
            build_get_noise_state(0x05).to_hex(),
            "FEDCBAC4F3000305000BEF"
        );
        assert_eq!(
            build_set_anc_level(0x06, AncLevel::Deep).to_hex(),
            "FEDCBAC4F200060604000B0102EF"
        );
        assert_eq!(
            build_set_transparency_level(0x07, TransparencyLevel::EnhancedVoices).to_hex(),
            "FEDCBAC4F200060704000B0201EF"
        );
    }

    #[test]
    fn wear_detection_bit_is_inverted() {
        let on = build_set_wear_detection(1, true);
        assert_eq!(on.payload, vec![0x02, 0x06, 0x00]);
        let off = build_set_wear_detection(1, false);
        assert_eq!(off.payload, vec![0x02, 0x06, 0x01]);
    }
}
