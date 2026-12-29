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

    /// Actualiza únicamente los componentes presentes en una trama parcial (1..=3 bytes).
    /// Un byte `0xFF` explícito sí marca el componente como desconocido.
    pub fn apply_raw_slice(&mut self, bytes: &[u8]) {
        if let Some(&l) = bytes.first() {
            self.left = BatteryReading::from_byte(l);
        }
        if let Some(&r) = bytes.get(1) {
            self.right = BatteryReading::from_byte(r);
        }
        if let Some(&c) = bytes.get(2) {
            self.case = BatteryReading::from_byte(c);
        }
    }
}

/// Estado de colocación física de cada auricular (configuración `0x000C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WearState {
    pub left_in_ear: bool,
    pub right_in_ear: bool,
}

impl WearState {
    /// En el protocolo Xiaomi RCSP (`0x000C`), bit 3 (`0x08`) = izq. puesto, bit 2 (`0x04`) = der. puesto.
    pub fn from_byte(b: u8) -> Self {
        Self {
            left_in_ear: (b & 0x08) != 0,
            right_in_ear: (b & 0x04) != 0,
        }
    }
}

/// Resumen de registros decodificados desde una respuesta `0xF3` o notificación `0xF4`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConfigSnapshot {
    pub noise: Option<(NoiseMode, u8)>,
    pub wear: Option<WearState>,
    pub adaptive_anc: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceInfo {
    /// Bytes crudos de batería (`1..=3`: izq., der., estuche) tal como los reportó el auricular.
    pub battery_raw: Option<Vec<u8>>,
    pub battery: Option<BatteryStatus>,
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
    Frame::request(opcode::GET_CONFIG, seq, vec![0x00, ConfigCode::EffectIntensity as u8])
}

/// Lee el estado de detección de colocación / oído (`GET_CONFIG` 0xF3, config `0x000C`).
pub fn build_get_wear_state(seq: u8) -> Frame {
    Frame::request(opcode::GET_CONFIG, seq, vec![0x00, ConfigCode::EarbudPosition as u8])
}

/// Lee el estado del interruptor ANC adaptativo (`GET_CONFIG` 0xF3, config `0x0025`).
pub fn build_get_adaptive_anc(seq: u8) -> Frame {
    Frame::request(opcode::GET_CONFIG, seq, vec![0x00, ConfigCode::AdaptiveAnc as u8])
}

/// Construye ACK RCSP (`0x04`, status `0x00`) para notificaciones `0x0E`/`0xF4` con flags `0xC0`.
pub fn build_notification_ack(frame: &Frame) -> Option<Frame> {
    let raw_type = frame.frame_type.to_byte();
    let requests_ack = (raw_type & 0x80) != 0 && (raw_type & 0x40) != 0;
    if requests_ack && matches!(frame.opcode, opcode::NOTIFY_CONFIG | opcode::REPORT_STATUS) {
        Some(Frame::response(frame.opcode, 0x00, frame.seq, vec![]))
    } else {
        None
    }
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
    parse_config_snapshot(data).noise
}

/// Extrae control de ruido (`0x000B`), colocación (`0x000C`) y ANC adaptativo (`0x0025`).
pub fn parse_config_snapshot(data: &[u8]) -> ConfigSnapshot {
    let mut snap = ConfigSnapshot::default();
    for (config_id, val) in parse_config_records(data) {
        match config_id {
            0x000B if val.len() >= 2 => {
                if let Some(mode) = NoiseMode::from_byte(val[0]) {
                    snap.noise = Some((mode, val[1]));
                }
            }
            0x000C if val.len() == 1 => {
                snap.wear = Some(WearState::from_byte(val[0]));
            }
            0x0025 if val.len() == 1 && (val[0] == 0x00 || val[0] == 0x01) => {
                snap.adaptive_anc = Some(val[0] == 0x01);
            }
            _ => {}
        }
    }
    snap
}

fn decode_bcd_version(data: &[u8]) -> String {
    data.iter()
        .flat_map(|b| [b >> 4, b & 0x0F])
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(".")
}

/// Parsea campos TLV `(len, attr_type, value...)` para `GET_DEVICE_INFO` (`0x02`)
/// o reportes espontáneos `REPORT_STATUS` (`0x0E`).
///
/// Importante según la especificación real de Xiaomi RCSP:
/// - En `0x02` (respuesta `GET_DEVICE_INFO`), la batería viene en el atributo `0x07`.
/// - En `0x0E` (notificación espontánea `REPORT_STATUS`), la batería viene en el atributo `0x00`.
/// - El atributo `0x04` de `0x02`/`0x0E` NO representa el modo ANC (el modo real viene
///   exclusivamente de `GET_CONFIG` `0xF3` / `NOTIFY_CONFIG` `0xF4`, registro `0x000B`).
pub fn parse_device_info_tlv(op: u8, payload: &[u8]) -> DeviceInfo {
    let mut info = DeviceInfo::default();
    let battery_attr = match op {
        opcode::REPORT_STATUS => 0x00,
        _ => attr::MULTI_BATTERY,
    };
    let mut i = 0;

    while i + 1 < payload.len() {
        let len = payload[i] as usize;
        if len == 0 || i + 1 + len > payload.len() {
            break;
        }
        let attr_type = payload[i + 1];
        let val = &payload[i + 2..i + 1 + len];

        if attr_type == battery_attr && (1..=3).contains(&val.len()) {
            let valid = val
                .iter()
                .all(|&b| b == 0xFF || (b & 0x7F) <= 100);
            if valid {
                info.battery_raw = Some(val.to_vec());
                let mut status = BatteryStatus::from_bytes(0xFF, 0xFF, 0xFF);
                status.apply_raw_slice(val);
                info.battery = Some(status);
            }
        } else if op == opcode::GET_DEVICE_INFO && attr_type == 0x01 && !val.is_empty() {
            let fw = if val.len() == 2 {
                decode_bcd_version(val)
            } else {
                String::from_utf8_lossy(val).trim_matches('\0').to_string()
            };
            if !fw.is_empty() {
                info.firmware = Some(fw);
            }
        }

        i += 1 + len;
    }

    info
}

/// Wrapper compatible para decodificar TLVs de `GET_DEVICE_INFO` (`0x02`).
pub fn parse_tlv_info(payload: &[u8]) -> DeviceInfo {
    parse_device_info_tlv(opcode::GET_DEVICE_INFO, payload)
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
        let info = parse_device_info_tlv(frame.opcode, &frame.payload);
        let b = info.battery.unwrap();
        assert_eq!(b.left.percent, Some(5));
        assert_eq!(b.right.percent, Some(6));
        assert_eq!(b.case.percent, None);
    }

    #[test]
    fn parse_report_status_0e_battery_uses_attr_00() {
        // Trama 0x0E espontánea con atributo 0x00: Izq 90%, Der 90%+, Estuche 70%+
        let raw = Frame::notify(opcode::REPORT_STATUS, 0x12, vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70]);
        let info = parse_device_info_tlv(raw.opcode, &raw.payload);
        let b = info.battery.unwrap();
        assert_eq!(b.left.percent, Some(90));
        assert!(!b.left.charging);
        assert_eq!(b.right.percent, Some(90));
        assert!(b.right.charging);
        assert_eq!(b.case.percent, Some(70));
        assert!(b.case.charging);
    }

    #[test]
    fn parse_get_info_ignores_attr_04_and_decodes_bcd_fw() {
        // GET_DEVICE_INFO con fw=2.0.6.2, attr 0x04=0x01 (NO es ANC) y batería
        let frame = Frame::response(
            opcode::GET_DEVICE_INFO,
            0x00,
            0x01,
            vec![
                0x03, 0x01, 0x20, 0x62,
                0x02, 0x04, 0x01,
                0x04, 0x07, 90, 0x80 | 90, 0x80 | 70,
            ],
        );
        let info = parse_device_info_tlv(frame.opcode, &frame.payload);
        assert_eq!(info.firmware.as_deref(), Some("2.0.6.2"));
        assert!(info.battery.is_some());
    }

    #[test]
    fn parse_real_noise_notify_fixture() {
        let raw = hex::decode("fedcbac7f400067104000b0000ef").unwrap();
        let frame = Frame::decode(&raw).unwrap();
        assert_eq!(parse_noise_config(&frame.payload), Some((NoiseMode::Off, 0)));
    }

    #[test]
    fn parse_config_snapshot_reads_noise_wear_and_adaptive() {
        let data = hex::decode("04000b020103000c0803002501").unwrap();
        let snap = parse_config_snapshot(&data);
        assert_eq!(snap.noise, Some((NoiseMode::Transparency, 1)));
        assert_eq!(
            snap.wear,
            Some(WearState {
                left_in_ear: true,
                right_in_ear: false
            })
        );
        assert_eq!(snap.adaptive_anc, Some(true));
    }

    #[test]
    fn notification_ack_matches_rcsp_spec() {
        let notify = Frame::decode(&hex::decode("fedcbac7f400067104000b0000ef").unwrap()).unwrap();
        let ack = build_notification_ack(&notify).unwrap();
        assert_eq!(ack.to_hex(), "FEDCBA04F400020071EF");

        let resp = Frame::response(opcode::GET_CONFIG, 0x00, 0x05, vec![]);
        assert!(build_notification_ack(&resp).is_none());
    }

    #[test]
    fn build_noise_config_frames_match_spec() {
        assert_eq!(
            build_get_noise_state(0x05).to_hex(),
            "FEDCBAC4F3000305000BEF"
        );
        assert_eq!(
            build_get_wear_state(0x08).to_hex(),
            "FEDCBAC4F3000308000CEF"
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
