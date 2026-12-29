//! Constructores y decodificadores de comandos Xiaomi MMA / RCSP para Redmi Buds 6 Pro (`o76gl`).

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

/// Atributos para `GET_DEVICE_INFO` (0x02), `SET_DEVICE_INFO` (0x08) y `GET_DEVICE_RUN_INFO` (0x09).
pub mod attr {
    pub const DEVICE_NAME: u8 = 0x00;
    pub const FIRMWARE_VERSION: u8 = 0x01;
    pub const HARDWARE_ID: u8 = 0x03;
    pub const ANC_MODE: u8 = 0x04;
    pub const WEAR_DETECTION: u8 = 0x06;
    pub const MULTI_BATTERY: u8 = 0x07;
    pub const RUN_INFO_ANC: u8 = 0x09;
    pub const RUN_INFO_WEAR_DETECTION: u8 = 0x0A;
}

/// Códigos de configuración (`SET_CONFIG` 0xF2 / `GET_CONFIG` 0xF3 / `NOTIFY_CONFIG` 0xF4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum ConfigCode {
    Gestures = 0x0002,
    AutoAnswer = 0x0003,
    DualConnection = 0x0004,
    WearDetection = 0x0006,
    EqPreset = 0x0007,
    FindDevice = 0x0009,
    LongPressCycle = 0x000A,
    EffectIntensity = 0x000B,
    EarbudPosition = 0x000C,
    SpatialWrite = 0x001D,
    SpatialRead = 0x001E,
    AdaptiveAnc = 0x0025,
    AdaptiveAudio = 0x0029,
    LowLatency = 0x002F,
    SceneRendering = 0x0036,
    EqCurve = 0x0037,
    CustomAnc = 0x003B,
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

    /// Orden de rotación principal: Cancelación > Transparencia > Desactivado.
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

/// Nivel discreto rápido de cancelación activa de ruido.
/// En Redmi Buds 6 Pro (`o76gl`) el firmware usa 20 niveles (`0..=19`) y ANC adaptativo va en `0x0025`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AncLevel {
    #[default]
    Balanced = 0x00,
    Light = 0x01,
    Deep = 0x02,
}

impl AncLevel {
    pub const ALL: [AncLevel; 3] = [AncLevel::Light, AncLevel::Balanced, AncLevel::Deep];

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x00 => Some(Self::Balanced),
            0x01 => Some(Self::Light),
            0x02 => Some(Self::Deep),
            _ => None,
        }
    }

    /// Agrupa un nivel continuo de 20 pasos (`0..=19`) en un preset rápido.
    pub fn from_raw_level(level: u8) -> Self {
        match level {
            0..=6 => Self::Light,
            7..=14 => Self::Balanced,
            _ => Self::Deep,
        }
    }

    /// Convierte el preset rápido al valor de la escala de 20 pasos (`0..=19`) de `o76gl`.
    pub fn to_o76gl_level(self) -> u8 {
        match self {
            Self::Light => 4,
            Self::Balanced => 10,
            Self::Deep => 19,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Light => "Ligero",
            Self::Balanced => "Equilibrado",
            Self::Deep => "Profundo",
        }
    }
}

/// Submodo de transparencia (`tws_gear: [0, 1, 2]` en Redmi Buds 6 Pro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TransparencyLevel {
    #[default]
    Normal = 0x00,
    EnhancedVoices = 0x01,
    AmbientSound = 0x02,
}

impl TransparencyLevel {
    pub const ALL: [TransparencyLevel; 3] = [
        TransparencyLevel::Normal,
        TransparencyLevel::EnhancedVoices,
        TransparencyLevel::AmbientSound,
    ];

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x00 => Some(Self::Normal),
            0x01 => Some(Self::EnhancedVoices),
            0x02 => Some(Self::AmbientSound),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::EnhancedVoices => "Mejorar voces",
            Self::AmbientSound => "Sonido ambiental",
        }
    }
}

/// Presets de ecualizador reales de Redmi Buds 6 Pro (`effects: [0, 5, 6, 1, 10]`, config `0x0007`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EqPreset {
    #[default]
    Standard = 0x00,
    EnhancedVocals = 0x01,
    EnhancedBass = 0x05,
    EnhancedTreble = 0x06,
    Custom = 0x0A,
}

impl EqPreset {
    pub const ALL: [EqPreset; 5] = [
        EqPreset::Standard,
        EqPreset::EnhancedVocals,
        EqPreset::EnhancedBass,
        EqPreset::EnhancedTreble,
        EqPreset::Custom,
    ];

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x00 => Some(Self::Standard),
            0x01 => Some(Self::EnhancedVocals),
            0x05 => Some(Self::EnhancedBass),
            0x06 => Some(Self::EnhancedTreble),
            0x0A => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Standard => "Estándar",
            Self::EnhancedVocals => "Mejorar voces",
            Self::EnhancedBass => "Mejorar graves",
            Self::EnhancedTreble => "Mejorar agudos",
            Self::Custom => "Personalizado",
        }
    }
}

/// Escenas de renderizado de sonido (config `0x0036`, `scenes: [1, 2, 3, 4, 5]` en `o76gl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SoundScene {
    #[default]
    Standard = 0x01,
    Music = 0x02,
    Video = 0x03,
    Game = 0x04,
    Audiobook = 0x05,
}

impl SoundScene {
    pub const ALL: [SoundScene; 5] = [
        SoundScene::Standard,
        SoundScene::Music,
        SoundScene::Video,
        SoundScene::Game,
        SoundScene::Audiobook,
    ];

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x01 => Some(Self::Standard),
            0x02 => Some(Self::Music),
            0x03 => Some(Self::Video),
            0x04 => Some(Self::Game),
            0x05 => Some(Self::Audiobook),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::Standard => "Estándar",
            Self::Music => "Música",
            Self::Video => "Video",
            Self::Game => "Juego",
            Self::Audiobook => "Audiolibro",
        }
    }
}

/// Estado de audio espacial (`0x001D`/`0x001E`) y escena de sonido (`0x0036`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpatialAudioState {
    pub spatial_enabled: Option<bool>,
    pub head_tracking: Option<bool>,
    pub scene_enabled: Option<bool>,
    pub scene: Option<SoundScene>,
    pub raw_spatial_byte: Option<u8>,
}

/// Decodifica el byte de campo de bits de audio espacial (`0x001E`):
/// `(spatial_enabled, preference, head_tracking, virtual_surround)`.
pub fn decode_spatial_byte(raw: u8) -> (bool, u8, bool, bool) {
    let spatial = (raw & 0x01) != 0;
    let preference = (raw >> 1) & 0x03;
    let head_tracking = (raw & 0x08) != 0;
    let virtual_surround = (raw & 0x10) != 0;
    (spatial, preference, head_tracking, virtual_surround)
}

/// Codifica el byte de campo de bits para escribir `0x001D`, preservando `preference` y
/// `virtual_surround` si se dispone del último byte leído.
pub fn encode_spatial_byte(spatial_enabled: bool, head_tracking: bool, base_raw: Option<u8>) -> u8 {
    let (preference, surround) = match base_raw {
        Some(raw) => ((raw >> 1) & 0x03, (raw & 0x10) != 0),
        None => (1, false), // preferencia por defecto: baja latencia
    };
    let surround_bit = if surround { 1 } else { 0 };
    let head_bit = if head_tracking { 1 } else { 0 };
    let spatial_bit = if spatial_enabled { 1 } else { 0 };
    (surround_bit << 4) | (head_bit << 3) | ((preference & 0x03) << 1) | spatial_bit
}

/// Objetivo para la función "Buscar audífonos" (`0x0009`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum FindTarget {
    Left = 0x01,
    Right = 0x02,
    Both = 0x03,
}

impl FindTarget {
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Left => "Izquierdo",
            Self::Right => "Derecho",
            Self::Both => "Ambos",
        }
    }
}

/// Lado físico del auricular para gestos y ciclo de pulsación larga.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EarbudSide {
    Left,
    Right,
}

/// Tipos de gesto soportados por Redmi Buds 6 Pro (`0x0002`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum GestureType {
    SingleTap = 0x04,
    DoubleTap = 0x01,
    TripleTap = 0x02,
    LongPress = 0x03,
    Swipe = 0x05,
}

impl GestureType {
    pub const ALL: [GestureType; 5] = [
        GestureType::SingleTap,
        GestureType::DoubleTap,
        GestureType::TripleTap,
        GestureType::LongPress,
        GestureType::Swipe,
    ];

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x04 => Some(Self::SingleTap),
            0x01 => Some(Self::DoubleTap),
            0x02 => Some(Self::TripleTap),
            0x03 => Some(Self::LongPress),
            0x05 => Some(Self::Swipe),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::SingleTap => "1 toque",
            Self::DoubleTap => "2 toques",
            Self::TripleTap => "3 toques",
            Self::LongPress => "Mantener pulsado",
            Self::Swipe => "Deslizar",
        }
    }
}

/// Acciones asignables a gestos táctiles (`0x0002`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GestureAction {
    None,
    VoiceAssistant,
    PlayPause,
    PrevTrack,
    NextTrack,
    VolumeUp,
    VolumeDown,
    NoiseControl,
    VolumeControl,
}

impl GestureAction {
    const TAP_ACTIONS: [GestureAction; 6] = [
        GestureAction::None,
        GestureAction::PlayPause,
        GestureAction::PrevTrack,
        GestureAction::NextTrack,
        GestureAction::VolumeUp,
        GestureAction::VolumeDown,
    ];
    const LONG_PRESS_ACTIONS: [GestureAction; 3] = [
        GestureAction::NoiseControl,
        GestureAction::VoiceAssistant,
        GestureAction::None,
    ];
    const SWIPE_ACTIONS: [GestureAction; 2] = [GestureAction::VolumeControl, GestureAction::None];

    pub fn allowed_for(gesture: GestureType) -> &'static [GestureAction] {
        match gesture {
            GestureType::LongPress => &Self::LONG_PRESS_ACTIONS,
            GestureType::Swipe => &Self::SWIPE_ACTIONS,
            GestureType::SingleTap | GestureType::DoubleTap | GestureType::TripleTap => {
                &Self::TAP_ACTIONS
            }
        }
    }

    pub fn wire_byte(self, _gesture: GestureType) -> u8 {
        match self {
            Self::None => 0x08,
            Self::VoiceAssistant => 0x00,
            Self::PlayPause => 0x01,
            Self::PrevTrack => 0x02,
            Self::NextTrack => 0x03,
            Self::VolumeUp => 0x04,
            Self::VolumeDown => 0x05,
            Self::NoiseControl => 0x06,
            Self::VolumeControl => 0x0B,
        }
    }

    pub fn from_wire_byte(byte: u8, gesture: GestureType) -> Option<Self> {
        match (byte, gesture) {
            (0x08, _) => Some(Self::None),
            (0x00, GestureType::Swipe) => Some(Self::None),
            (0x00, _) => Some(Self::VoiceAssistant),
            (0x01, _) => Some(Self::PlayPause),
            (0x02, _) => Some(Self::PrevTrack),
            (0x03, _) => Some(Self::NextTrack),
            (0x04, _) => Some(Self::VolumeUp),
            (0x05, _) => Some(Self::VolumeDown),
            (0x06, _) => Some(Self::NoiseControl),
            (0x0B, _) => Some(Self::VolumeControl),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::None => "Sin acción",
            Self::VoiceAssistant => "Asistente de voz",
            Self::PlayPause => "Reproducir / pausar",
            Self::PrevTrack => "Pista anterior",
            Self::NextTrack => "Pista siguiente",
            Self::VolumeUp => "Subir volumen",
            Self::VolumeDown => "Bajar volumen",
            Self::NoiseControl => "Control de ruido",
            Self::VolumeControl => "Ajustar volumen",
        }
    }
}

/// Ciclo de modos de ruido asignable a mantener pulsado (`0x000A`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum NoiseCycle {
    AncOff = 0x03,
    TranspOff = 0x05,
    AncTransp = 0x06,
    All = 0x07,
}

impl NoiseCycle {
    pub const ALL: [NoiseCycle; 4] = [
        NoiseCycle::AncOff,
        NoiseCycle::TranspOff,
        NoiseCycle::AncTransp,
        NoiseCycle::All,
    ];

    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x03 => Some(Self::AncOff),
            0x05 => Some(Self::TranspOff),
            0x06 => Some(Self::AncTransp),
            0x07 => Some(Self::All),
            _ => None,
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::AncOff => "ANC / Off",
            Self::TranspOff => "Transp. / Off",
            Self::AncTransp => "ANC / Transp.",
            Self::All => "Todos (ANC / Transp. / Off)",
        }
    }
}

/// Asignaciones actuales de gestos para ambos auriculares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GestureBindings {
    pub single_tap: (Option<GestureAction>, Option<GestureAction>),
    pub double_tap: (Option<GestureAction>, Option<GestureAction>),
    pub triple_tap: (Option<GestureAction>, Option<GestureAction>),
    pub long_press: (Option<GestureAction>, Option<GestureAction>),
    pub swipe: (Option<GestureAction>, Option<GestureAction>),
}

impl GestureBindings {
    fn slot_mut(
        &mut self,
        gesture: GestureType,
    ) -> &mut (Option<GestureAction>, Option<GestureAction>) {
        match gesture {
            GestureType::SingleTap => &mut self.single_tap,
            GestureType::DoubleTap => &mut self.double_tap,
            GestureType::TripleTap => &mut self.triple_tap,
            GestureType::LongPress => &mut self.long_press,
            GestureType::Swipe => &mut self.swipe,
        }
    }

    pub fn get(&self, gesture: GestureType, side: EarbudSide) -> Option<GestureAction> {
        let pair = match gesture {
            GestureType::SingleTap => self.single_tap,
            GestureType::DoubleTap => self.double_tap,
            GestureType::TripleTap => self.triple_tap,
            GestureType::LongPress => self.long_press,
            GestureType::Swipe => self.swipe,
        };
        match side {
            EarbudSide::Left => pair.0,
            EarbudSide::Right => pair.1,
        }
    }

    pub fn set(&mut self, gesture: GestureType, side: EarbudSide, action: GestureAction) {
        let slot = self.slot_mut(gesture);
        match side {
            EarbudSide::Left => slot.0 = Some(action),
            EarbudSide::Right => slot.1 = Some(action),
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

/// Resumen completo de registros decodificados desde una respuesta `0xF3` o notificación `0xF4`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConfigSnapshot {
    pub gestures: Option<Vec<(GestureType, u8, u8)>>,
    pub auto_answer: Option<bool>,
    pub dual_connection: Option<bool>,
    pub wear_detection: Option<bool>,
    pub eq_preset: Option<EqPreset>,
    pub noise_cycle: Option<(Option<NoiseCycle>, Option<NoiseCycle>)>,
    pub noise: Option<(NoiseMode, u8)>,
    pub wear: Option<WearState>,
    pub spatial: Option<(bool, bool, u8)>,
    pub adaptive_anc: Option<bool>,
    pub adaptive_audio: Option<bool>,
    pub low_latency: Option<bool>,
    pub sound_scene: Option<(bool, Option<SoundScene>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceInfo {
    pub name: Option<String>,
    /// Bytes crudos de batería (`1..=3`: izq., der., estuche) tal como los reportó el auricular.
    pub battery_raw: Option<Vec<u8>>,
    pub battery: Option<BatteryStatus>,
    pub firmware: Option<String>,
    pub hardware: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunInfo {
    pub noise_mode: Option<NoiseMode>,
    pub wear_detection: Option<bool>,
}

/// Construye `GET_DEVICE_INFO` solicitando todos los campos (`0xFFFFFFFF`).
pub fn build_get_device_info(seq: u8) -> Frame {
    Frame::request(opcode::GET_DEVICE_INFO, seq, vec![0xFF, 0xFF, 0xFF, 0xFF])
}

/// Construye `GET_DEVICE_RUN_INFO` (`0x09`) solicitando todos los atributos en ejecución.
pub fn build_get_run_info(seq: u8) -> Frame {
    Frame::request(
        opcode::GET_DEVICE_RUN_INFO,
        seq,
        vec![0xFF, 0xFF, 0xFF, 0xFF],
    )
}

/// Construye un comando `GET_CONFIG` (`0xF3`) para un ID de 16 bits big-endian.
pub fn build_get_config_id(seq: u8, config_id: u16) -> Frame {
    let bytes = config_id.to_be_bytes();
    Frame::request(opcode::GET_CONFIG, seq, vec![bytes[0], bytes[1]])
}

pub fn build_get_config(seq: u8, code: ConfigCode) -> Frame {
    build_get_config_id(seq, code as u16)
}

/// Construye un comando `SET_CONFIG` (`0xF2`): `[len = 2 + value.len()][id_hi][id_lo][value...]`.
pub fn build_set_config_raw(seq: u8, config_id: u16, value: &[u8]) -> Frame {
    let id = config_id.to_be_bytes();
    let mut payload = Vec::with_capacity(3 + value.len());
    payload.push((2 + value.len()) as u8);
    payload.push(id[0]);
    payload.push(id[1]);
    payload.extend_from_slice(value);
    Frame::request(opcode::SET_CONFIG, seq, payload)
}

/// Construye comando para cambiar el modo de ruido (`ANC` / `Transparencia` / `Off`).
pub fn build_set_noise_mode(seq: u8, mode: NoiseMode) -> Frame {
    Frame::request(
        opcode::SET_DEVICE_INFO,
        seq,
        vec![0x02, attr::ANC_MODE, mode.to_byte()],
    )
}

/// Lee el estado actual de control de ruido (`GET_CONFIG` 0xF3, config `0x000B`).
pub fn build_get_noise_state(seq: u8) -> Frame {
    build_get_config_id(seq, ConfigCode::EffectIntensity as u16)
}

/// Lee el estado de detección de colocación / oído (`GET_CONFIG` 0xF3, config `0x000C`).
pub fn build_get_wear_state(seq: u8) -> Frame {
    build_get_config_id(seq, ConfigCode::EarbudPosition as u16)
}

/// Lee el estado del interruptor ANC adaptativo (`GET_CONFIG` 0xF3, config `0x0025`).
pub fn build_get_adaptive_anc(seq: u8) -> Frame {
    build_get_config_id(seq, ConfigCode::AdaptiveAnc as u16)
}

/// Lee el estado de audio espacial (`GET_CONFIG` 0xF3, config `0x001E`).
pub fn build_get_spatial_state(seq: u8) -> Frame {
    build_get_config_id(seq, ConfigCode::SpatialRead as u16)
}

/// Lee el estado de escena de sonido (`GET_CONFIG` 0xF3, config `0x0036`).
pub fn build_get_sound_scene(seq: u8) -> Frame {
    build_get_config_id(seq, ConfigCode::SceneRendering as u16)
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

/// Construye comando `SET_CONFIG` (0xF2) para intensidad discreta de ANC (`0..=2`).
pub fn build_set_anc_level(seq: u8, level: AncLevel) -> Frame {
    build_set_config_raw(
        seq,
        ConfigCode::EffectIntensity as u16,
        &[NoiseMode::Anc.to_byte(), level as u8],
    )
}

/// Construye comando `SET_CONFIG` (0xF2) para intensidad precisa de ANC de 20 niveles (`0..=19`).
pub fn build_set_anc_raw_level(seq: u8, level: u8) -> Frame {
    let clamped = level.min(19);
    build_set_config_raw(
        seq,
        ConfigCode::EffectIntensity as u16,
        &[NoiseMode::Anc.to_byte(), clamped],
    )
}

pub fn build_set_transparency_level(seq: u8, level: TransparencyLevel) -> Frame {
    build_set_config_raw(
        seq,
        ConfigCode::EffectIntensity as u16,
        &[NoiseMode::Transparency.to_byte(), level as u8],
    )
}

/// Detección de oído (en el protocolo MMA `0x00` = activado, `0x01` = desactivado).
pub fn build_set_wear_detection(seq: u8, enabled: bool) -> Frame {
    let value = if enabled { 0x00 } else { 0x01 };
    Frame::request(
        opcode::SET_DEVICE_INFO,
        seq,
        vec![0x02, attr::WEAR_DETECTION, value],
    )
}

pub fn build_set_eq_preset(seq: u8, preset: EqPreset) -> Frame {
    build_set_config_raw(seq, ConfigCode::EqPreset as u16, &[preset as u8])
}

pub fn build_set_adaptive_anc(seq: u8, enabled: bool) -> Frame {
    build_set_config_raw(
        seq,
        ConfigCode::AdaptiveAnc as u16,
        &[if enabled { 0x01 } else { 0x00 }],
    )
}

pub fn build_set_adaptive_audio(seq: u8, enabled: bool) -> Frame {
    build_set_config_raw(
        seq,
        ConfigCode::AdaptiveAudio as u16,
        &[if enabled { 0x01 } else { 0x00 }],
    )
}

pub fn build_set_auto_answer(seq: u8, enabled: bool) -> Frame {
    build_set_config_raw(
        seq,
        ConfigCode::AutoAnswer as u16,
        &[if enabled { 0x01 } else { 0x00 }],
    )
}

pub fn build_set_low_latency(seq: u8, enabled: bool) -> Frame {
    build_set_config_raw(
        seq,
        ConfigCode::LowLatency as u16,
        &[if enabled { 0x01 } else { 0x00 }],
    )
}

pub fn build_set_dual_connection(seq: u8, enabled: bool) -> Frame {
    build_set_config_raw(
        seq,
        ConfigCode::DualConnection as u16,
        &[if enabled { 0x01 } else { 0x00 }],
    )
}

/// Escribe audio espacial y seguimiento de cabeza en `0x001D`.
pub fn build_set_spatial_audio(
    seq: u8,
    spatial_enabled: bool,
    head_tracking: bool,
    base_raw: Option<u8>,
) -> Frame {
    let raw = encode_spatial_byte(spatial_enabled, head_tracking, base_raw);
    build_set_config_raw(seq, ConfigCode::SpatialWrite as u16, &[raw])
}

/// Activa/desactiva renderizado de escena (`0x0036`): `[1, scene]` o `[0]`.
pub fn build_set_sound_scene(seq: u8, enabled: bool, scene: SoundScene) -> Frame {
    if enabled {
        build_set_config_raw(seq, ConfigCode::SceneRendering as u16, &[0x01, scene as u8])
    } else {
        build_set_config_raw(seq, ConfigCode::SceneRendering as u16, &[0x00])
    }
}

/// Reproduce o detiene el tono para localizar los audífonos (`0x0009`).
pub fn build_find_device(seq: u8, ring: bool, target: FindTarget) -> Frame {
    let state = if ring { 0x01 } else { 0x00 };
    build_set_config_raw(seq, ConfigCode::FindDevice as u16, &[state, target as u8])
}

/// Reasigna un gesto táctil en un lado específico (`0xFF` deja el otro lado intacto).
pub fn build_set_gesture(
    seq: u8,
    gesture: GestureType,
    side: EarbudSide,
    action: GestureAction,
) -> Frame {
    let byte = action.wire_byte(gesture);
    let (left, right) = match side {
        EarbudSide::Left => (byte, 0xFF),
        EarbudSide::Right => (0xFF, byte),
    };
    build_set_config_raw(
        seq,
        ConfigCode::Gestures as u16,
        &[gesture as u8, left, right],
    )
}

/// Configura el ciclo de control de ruido al mantener pulsado (`0x000A`).
pub fn build_set_noise_cycle(seq: u8, side: EarbudSide, cycle: NoiseCycle) -> Frame {
    let (left, right) = match side {
        EarbudSide::Left => (cycle as u8, 0xFF),
        EarbudSide::Right => (0xFF, cycle as u8),
    };
    build_set_config_raw(seq, ConfigCode::LongPressCycle as u16, &[left, right])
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

/// Extrae todos los registros soportados desde `0xF3`/`0xF4`.
pub fn parse_config_snapshot(data: &[u8]) -> ConfigSnapshot {
    let mut snap = ConfigSnapshot::default();
    for (config_id, val) in parse_config_records(data) {
        match config_id {
            0x0002 if !val.is_empty() && val.len() % 3 == 0 => {
                let mut items = Vec::new();
                for chunk in val.chunks_exact(3) {
                    if let Some(gt) = GestureType::from_byte(chunk[0]) {
                        items.push((gt, chunk[1], chunk[2]));
                    }
                }
                if !items.is_empty() {
                    snap.gestures = Some(items);
                }
            }
            0x0003 if val.len() == 1 && (val[0] == 0x00 || val[0] == 0x01) => {
                snap.auto_answer = Some(val[0] == 0x01);
            }
            0x0004 if val.len() == 1 && (val[0] == 0x00 || val[0] == 0x01) => {
                snap.dual_connection = Some(val[0] == 0x01);
            }
            // ¡Invertido en el protocolo MMA/RCSP!: 0x00 = detección activada.
            0x0006 if val.len() == 1 && (val[0] == 0x00 || val[0] == 0x01) => {
                snap.wear_detection = Some(val[0] == 0x00);
            }
            0x0007 if val.len() == 1 => {
                snap.eq_preset = EqPreset::from_byte(val[0]);
            }
            0x000A if val.len() >= 2 => {
                snap.noise_cycle = Some((NoiseCycle::from_byte(val[0]), NoiseCycle::from_byte(val[1])));
            }
            0x000B if val.len() >= 2 => {
                if let Some(mode) = NoiseMode::from_byte(val[0]) {
                    snap.noise = Some((mode, val[1]));
                }
            }
            0x000C if val.len() == 1 => {
                snap.wear = Some(WearState::from_byte(val[0]));
            }
            0x001E if !val.is_empty() => {
                let raw = val[0];
                let (spatial, _pref, head, _surround) = decode_spatial_byte(raw);
                snap.spatial = Some((spatial, head, raw));
            }
            0x0025 if val.len() == 1 && (val[0] == 0x00 || val[0] == 0x01) => {
                snap.adaptive_anc = Some(val[0] == 0x01);
            }
            0x0029 if val.len() == 1 && (val[0] == 0x00 || val[0] == 0x01) => {
                snap.adaptive_audio = Some(val[0] == 0x01);
            }
            0x002F if val.len() == 1 && (val[0] == 0x00 || val[0] == 0x01) => {
                snap.low_latency = Some(val[0] == 0x01);
            }
            0x0036 if !val.is_empty() => {
                let enabled = val[0] == 0x01;
                let scene = val.get(1).and_then(|&b| SoundScene::from_byte(b));
                snap.sound_scene = Some((enabled, scene));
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
/// - El atributo `0x04` de `0x02`/`0x0E` NO se usa para sobrescribir el modo ANC (el modo real
///   viene exclusivamente de `GET_CONFIG` `0xF3` / `NOTIFY_CONFIG` `0xF4`, registro `0x000B`).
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
            let valid = val.iter().all(|&b| b == 0xFF || (b & 0x7F) <= 100);
            if valid {
                info.battery_raw = Some(val.to_vec());
                let mut status = BatteryStatus::from_bytes(0xFF, 0xFF, 0xFF);
                status.apply_raw_slice(val);
                info.battery = Some(status);
            }
        } else if op == opcode::GET_DEVICE_INFO {
            match attr_type {
                attr::DEVICE_NAME if !val.is_empty() => {
                    let s = String::from_utf8_lossy(val).trim_matches('\0').trim().to_string();
                    if !s.is_empty() {
                        info.name = Some(s);
                    }
                }
                attr::FIRMWARE_VERSION if !val.is_empty() => {
                    let fw = if val.len() == 2 {
                        decode_bcd_version(val)
                    } else if val.len() == 4 {
                        let primary = decode_bcd_version(&val[..2]);
                        let secondary = decode_bcd_version(&val[2..4]);
                        if primary == secondary {
                            primary
                        } else {
                            format!("{primary} / {secondary}")
                        }
                    } else {
                        String::from_utf8_lossy(val).trim_matches('\0').to_string()
                    };
                    if !fw.is_empty() {
                        info.firmware = Some(fw);
                    }
                }
                attr::HARDWARE_ID if val.len() >= 4 => {
                    let vid = u16::from_be_bytes([val[0], val[1]]);
                    let pid = u16::from_be_bytes([val[2], val[3]]);
                    info.hardware = Some(format!("VID: 0x{vid:04X} · PID: 0x{pid:04X}"));
                }
                _ => {}
            }
        }

        i += 1 + len;
    }

    info
}

/// Parsea atributos de `GET_DEVICE_RUN_INFO` (`0x09`).
pub fn parse_run_info_tlv(payload: &[u8]) -> RunInfo {
    let mut info = RunInfo::default();
    let mut i = 0;

    while i + 1 < payload.len() {
        let len = payload[i] as usize;
        if len == 0 || i + 1 + len > payload.len() {
            break;
        }
        let attr_type = payload[i + 1];
        let val = &payload[i + 2..i + 1 + len];

        if let Some(&first) = val.first() {
            match attr_type {
                attr::RUN_INFO_ANC => {
                    info.noise_mode = NoiseMode::from_byte(first);
                }
                attr::RUN_INFO_WEAR_DETECTION if first == 0x00 || first == 0x01 => {
                    info.wear_detection = Some(first == 0x00);
                }
                _ => {}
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
        let raw = Frame::notify(
            opcode::REPORT_STATUS,
            0x12,
            vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70],
        );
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
    fn parse_get_info_decodes_name_fw_hw_and_ignores_attr_04() {
        let name = b"Redmi Buds 6 Pro";
        let mut payload = vec![(name.len() + 1) as u8, 0x00];
        payload.extend_from_slice(name);
        payload.extend_from_slice(&[
            0x05, 0x01, 0x20, 0x62, 0x20, 0x62, // fw 2.0.6.2 (ambos iguales)
            0x05, 0x03, 0x27, 0x17, 0x50, 0x9E, // VID/PID Redmi Buds 6 Pro
            0x02, 0x04, 0x01, // NO es ANC
            0x04, 0x07, 90, 0x80 | 90, 0x80 | 70,
        ]);
        let frame = Frame::response(opcode::GET_DEVICE_INFO, 0x00, 0x01, payload);
        let info = parse_device_info_tlv(frame.opcode, &frame.payload);
        assert_eq!(info.name.as_deref(), Some("Redmi Buds 6 Pro"));
        assert_eq!(info.firmware.as_deref(), Some("2.0.6.2"));
        assert_eq!(info.hardware.as_deref(), Some("VID: 0x2717 · PID: 0x509E"));
        assert!(info.battery.is_some());
    }

    #[test]
    fn parse_run_info_decodes_noise_and_inverted_wear_flag() {
        let payload = vec![0x02, 0x09, 0x02, 0x02, 0x0A, 0x00];
        let run = parse_run_info_tlv(&payload);
        assert_eq!(run.noise_mode, Some(NoiseMode::Transparency));
        assert_eq!(run.wear_detection, Some(true));
    }

    #[test]
    fn parse_real_noise_notify_fixture() {
        let raw = hex::decode("fedcbac7f400067104000b0000ef").unwrap();
        let frame = Frame::decode(&raw).unwrap();
        assert_eq!(parse_noise_config(&frame.payload), Some((NoiseMode::Off, 0)));
    }

    #[test]
    fn parse_config_snapshot_reads_all_extended_configs() {
        // 0x0002 gestos (double tap: L=play(1), R=next(3))
        // 0x0003 auto_answer = 1
        // 0x0004 dual_connection = 1
        // 0x0006 wear_detection = 0 (invertido -> true)
        // 0x0007 eq = 5 (EnhancedBass)
        // 0x000A cycle = (0x07 All, 0x06 AncTransp)
        // 0x000B noise = (Transparency=2, 1)
        // 0x000C wear = 0x08 (izq puesto)
        // 0x001E spatial = 0x0B (spatial=1, pref=1, head=1, surround=0)
        // 0x0025 adaptive_anc = 1
        // 0x0029 adaptive_audio = 1
        // 0x002F low_latency = 1
        // 0x0036 scene = (1, 3=Video)
        let data = hex::decode(
            "050002010103\
             03000301\
             03000401\
             03000600\
             03000705\
             04000a0706\
             04000b0201\
             03000c08\
             03001e0b\
             03002501\
             03002901\
             03002f01\
             0400360103",
        )
        .unwrap();
        let snap = parse_config_snapshot(&data);
        assert_eq!(snap.gestures, Some(vec![(GestureType::DoubleTap, 0x01, 0x03)]));
        assert_eq!(snap.auto_answer, Some(true));
        assert_eq!(snap.dual_connection, Some(true));
        assert_eq!(snap.wear_detection, Some(true));
        assert_eq!(snap.eq_preset, Some(EqPreset::EnhancedBass));
        assert_eq!(
            snap.noise_cycle,
            Some((Some(NoiseCycle::All), Some(NoiseCycle::AncTransp)))
        );
        assert_eq!(snap.noise, Some((NoiseMode::Transparency, 1)));
        assert_eq!(
            snap.wear,
            Some(WearState {
                left_in_ear: true,
                right_in_ear: false
            })
        );
        assert_eq!(snap.spatial, Some((true, true, 0x0B)));
        assert_eq!(snap.adaptive_anc, Some(true));
        assert_eq!(snap.adaptive_audio, Some(true));
        assert_eq!(snap.low_latency, Some(true));
        assert_eq!(snap.sound_scene, Some((true, Some(SoundScene::Video))));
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
    fn build_noise_and_extended_config_frames_match_spec() {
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
            build_set_anc_raw_level(0x06, 19).to_hex(),
            "FEDCBAC4F200060604000B0113EF"
        );
        assert_eq!(
            build_set_transparency_level(0x07, TransparencyLevel::AmbientSound).to_hex(),
            "FEDCBAC4F200060704000B0202EF"
        );
        assert_eq!(
            build_set_low_latency(0x09, true).to_hex(),
            "FEDCBAC4F200050903002F01EF"
        );
        assert_eq!(
            build_set_dual_connection(0x0A, true).to_hex(),
            "FEDCBAC4F200050A03000401EF"
        );
        assert_eq!(
            build_set_eq_preset(0x0B, EqPreset::EnhancedBass).to_hex(),
            "FEDCBAC4F200050B03000705EF"
        );
        assert_eq!(
            build_set_adaptive_anc(0x0C, true).to_hex(),
            "FEDCBAC4F200050C03002501EF"
        );
        assert_eq!(
            build_set_adaptive_audio(0x0D, true).to_hex(),
            "FEDCBAC4F200050D03002901EF"
        );
        assert_eq!(
            build_set_auto_answer(0x0E, false).to_hex(),
            "FEDCBAC4F200050E03000300EF"
        );
        assert_eq!(
            build_set_spatial_audio(0x0F, true, true, None).to_hex(),
            "FEDCBAC4F200050F03001D0BEF"
        );
        assert_eq!(
            build_set_sound_scene(0x10, true, SoundScene::Music).to_hex(),
            "FEDCBAC4F20006100400360102EF"
        );
        assert_eq!(
            build_set_sound_scene(0x11, false, SoundScene::Music).to_hex(),
            "FEDCBAC4F200051103003600EF"
        );
        assert_eq!(
            build_find_device(0x12, true, FindTarget::Both).to_hex(),
            "FEDCBAC4F20006120400090103EF"
        );
        assert_eq!(
            build_set_gesture(0x13, GestureType::DoubleTap, EarbudSide::Left, GestureAction::PlayPause)
                .to_hex(),
            "FEDCBAC4F20007130500020101FFEF"
        );
        assert_eq!(
            build_set_noise_cycle(0x14, EarbudSide::Right, NoiseCycle::All).to_hex(),
            "FEDCBAC4F200061404000AFF07EF"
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
