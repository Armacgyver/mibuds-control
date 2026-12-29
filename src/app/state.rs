//! Estado reactivo de la aplicación y controlador de comandos para los audífonos.

use std::sync::{
    atomic::{AtomicU64, AtomicU8, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use tracing::{info, warn};

use crate::protocol::commands::{
    build_find_device, build_get_config, build_get_device_info, build_get_noise_state,
    build_get_sound_scene, build_get_spatial_state, build_get_wear_state, build_set_adaptive_anc,
    build_set_adaptive_audio, build_set_anc_raw_level, build_set_auto_answer,
    build_set_dual_connection, build_set_eq_preset, build_set_gesture, build_set_low_latency,
    build_set_noise_cycle, build_set_noise_mode, build_set_sound_scene, build_set_spatial_audio,
    build_set_transparency_level, build_set_wear_detection, opcode, parse_config_snapshot,
    parse_device_info_tlv, parse_run_info_tlv, AncLevel, BatteryStatus, ConfigCode, EarbudSide,
    EqPreset, FindTarget, GestureAction, GestureBindings, GestureType, NoiseCycle, NoiseMode,
    SoundScene, SpatialAudioState, TransparencyLevel, WearState,
};
use crate::protocol::frame::Frame;
use crate::transport::{EarbudTransport, TransportError, TransportEvent};

/// Ventana de asentamiento para que los Redmi Buds 6 Pro completen el cambio de modo
/// (tono/transición de firmware) antes de aceptar una lectura divergente.
pub const NOISE_SETTLE_WINDOW: Duration = Duration::from_millis(1800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollDecision {
    Skip,
    AttemptNow,
    DeviceWentOffline,
}

/// Política de reintento progresivo para no bombardear el canal RFCOMM cuando el teléfono
/// lo mantiene ocupado en modo multipunto.
#[derive(Debug, Clone, Default)]
pub struct ReconnectPolicy {
    pub consecutive_failures: u32,
    pub next_attempt_at: Option<Instant>,
    pub last_windows_present: bool,
}

impl ReconnectPolicy {
    pub fn backoff_duration(consecutive_failures: u32, channel_busy: bool) -> Duration {
        let secs = if channel_busy {
            match consecutive_failures {
                0 | 1 => 15,
                2 => 30,
                _ => 60,
            }
        } else {
            match consecutive_failures {
                0 | 1 => 10,
                2 => 20,
                _ => 60,
            }
        };
        Duration::from_secs(secs)
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.next_attempt_at = None;
        self.last_windows_present = true;
    }

    pub fn record_failure(&mut self, now: Instant, channel_busy: bool) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        let delay = Self::backoff_duration(self.consecutive_failures, channel_busy);
        self.next_attempt_at = Some(now + delay);
        self.last_windows_present = true;
    }

    pub fn reset(&mut self) {
        self.consecutive_failures = 0;
        self.next_attempt_at = None;
    }

    pub fn evaluate_poll(&mut self, now: Instant, windows_present: bool) -> PollDecision {
        let was_present = self.last_windows_present;
        self.last_windows_present = windows_present;

        if !windows_present {
            self.reset();
            return if was_present {
                PollDecision::DeviceWentOffline
            } else {
                PollDecision::Skip
            };
        }

        // Si los audífonos acaban de aparecer en Windows (false -> true), intentar de inmediato.
        if !was_present {
            self.reset();
            return PollDecision::AttemptNow;
        }

        match self.next_attempt_at {
            None => PollDecision::AttemptNow,
            Some(deadline) if now >= deadline => PollDecision::AttemptNow,
            Some(_) => PollDecision::Skip,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IncomingOutcome {
    /// Cambió el estado de carga o colocación de algún auricular -> reconsultar `0x000B`.
    pub physical_state_changed: bool,
    /// Los audífonos rechazaron un comando `SET_DEVICE_INFO` -> reconsultar modo real de inmediato.
    pub noise_write_rejected: bool,
    /// Mensaje opcional si un auricular cruzó el umbral de batería baja (<= 20%).
    pub low_battery_alert: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub connected: bool,
    pub device_name: String,
    pub transport_label: String,
    pub is_demo: bool,
    pub status_message: String,
    pub channel_busy: bool,
    pub channel_busy_detail: Option<String>,
    pub channel_released: bool,
    pub last_known_noise_mode: Option<NoiseMode>,
    pub noise_mode: NoiseMode,
    /// `true` solo después de recibir el modo real vía `0xF3`/`0xF4` (`0x000B`) o fijarlo el usuario.
    pub noise_mode_known: bool,
    /// Escritura manual en curso esperando confirmación real: `(modo_objetivo, deadline, epoch)`.
    pub pending_noise: Option<(NoiseMode, Instant, u64)>,
    pub wear_state: Option<WearState>,
    pub anc_level: AncLevel,
    /// Escala continua de 20 pasos (`0..=19`) soportada por Redmi Buds 6 Pro (`o76gl`).
    pub anc_level_raw: u8,
    pub transparency_level: TransparencyLevel,
    pub adaptive_anc: Option<bool>,
    pub adaptive_audio: Option<bool>,
    pub battery: BatteryStatus,
    pub wear_detection: Option<bool>,
    pub low_latency: Option<bool>,
    pub dual_connection: Option<bool>,
    pub auto_answer: Option<bool>,
    pub eq_preset: Option<EqPreset>,
    pub spatial: SpatialAudioState,
    pub gestures: GestureBindings,
    pub noise_cycle_left: Option<NoiseCycle>,
    pub noise_cycle_right: Option<NoiseCycle>,
    pub find_ringing: Option<FindTarget>,
    pub firmware: Option<String>,
    pub hardware_id: Option<String>,
    pub last_tx_hex: Option<String>,
    pub last_rx_hex: Option<String>,
    pub last_rx_at: Option<Instant>,
    pub connected_at: Option<Instant>,
    /// `(izq_notificado, der_notificado)` para evitar spam de alertas <= 20%.
    pub low_battery_notified: (bool, bool),
}

impl AppState {
    pub fn is_pending_epoch(&self, epoch: u64) -> bool {
        self.pending_noise.is_some_and(|(_, _, e)| e == epoch)
    }

    pub fn has_active_pending_noise(&self) -> bool {
        self.pending_noise
            .is_some_and(|(_, deadline, _)| Instant::now() < deadline)
    }

    /// Limpia todo el estado dinámico al desconectarse para que la interfaz nunca muestre datos viejos.
    /// Los indicadores multipunto (`channel_busy`, `channel_released`, `last_known_noise_mode`)
    /// los controla explícitamente cada transición.
    pub fn clear_device_session(&mut self) {
        self.connected = false;
        self.transport_label = "Sin conexión".to_string();
        self.battery = BatteryStatus::default();
        self.noise_mode_known = false;
        self.pending_noise = None;
        self.wear_state = None;
        self.adaptive_anc = None;
        self.adaptive_audio = None;
        self.auto_answer = None;
        self.low_latency = None;
        self.dual_connection = None;
        self.wear_detection = None;
        self.eq_preset = None;
        self.spatial = SpatialAudioState::default();
        self.gestures = GestureBindings::default();
        self.noise_cycle_left = None;
        self.noise_cycle_right = None;
        self.find_ringing = None;
        self.firmware = None;
        self.hardware_id = None;
        self.last_rx_at = None;
        self.connected_at = None;
        self.low_battery_notified = (false, false);
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            connected: false,
            device_name: "Redmi Buds 6 Pro".to_string(),
            transport_label: "Sin conexión".to_string(),
            is_demo: false,
            status_message: "Listo para conectar".to_string(),
            channel_busy: false,
            channel_busy_detail: None,
            channel_released: false,
            last_known_noise_mode: None,
            noise_mode: NoiseMode::Off,
            noise_mode_known: false,
            pending_noise: None,
            wear_state: None,
            anc_level: AncLevel::Balanced,
            anc_level_raw: 10,
            transparency_level: TransparencyLevel::Normal,
            adaptive_anc: None,
            adaptive_audio: None,
            battery: BatteryStatus::default(),
            wear_detection: None,
            low_latency: None,
            dual_connection: None,
            auto_answer: None,
            eq_preset: None,
            spatial: SpatialAudioState::default(),
            gestures: GestureBindings::default(),
            noise_cycle_left: None,
            noise_cycle_right: None,
            find_ringing: None,
            firmware: None,
            hardware_id: None,
            last_tx_hex: None,
            last_rx_hex: None,
            last_rx_at: None,
            connected_at: None,
            low_battery_notified: (false, false),
        }
    }
}

pub type SharedState = Arc<Mutex<AppState>>;

#[derive(Debug, Clone)]
pub enum AppCommand {
    Connect,
    Disconnect,
    ReleaseChannel { auto: bool },
    RefreshInfo,
    RefreshAll,
    RefreshNoise,
    VerifyNoise(u64),
    RotateNoiseMode,
    SetNoiseMode(NoiseMode),
    SetAncLevel(AncLevel),
    SetAncRawLevel(u8),
    SetTransparencyLevel(TransparencyLevel),
    SetAdaptiveAnc(bool),
    SetAdaptiveAudio(bool),
    SetWearDetection(bool),
    SetLowLatency(bool),
    SetDualConnection(bool),
    SetAutoAnswer(bool),
    SetEqPreset(EqPreset),
    SetSpatialAudio {
        enabled: bool,
        head_tracking: bool,
    },
    SetSoundScene {
        enabled: bool,
        scene: SoundScene,
    },
    SetGesture {
        gesture: GestureType,
        side: EarbudSide,
        action: GestureAction,
    },
    SetNoiseCycle {
        side: EarbudSide,
        cycle: NoiseCycle,
    },
    StartFindEarbuds(FindTarget),
    StopFindEarbuds,
}

pub struct Controller {
    seq: AtomicU8,
    noise_epoch: AtomicU64,
    state: SharedState,
}

impl Controller {
    pub fn new(state: SharedState) -> Self {
        Self {
            seq: AtomicU8::new(1),
            noise_epoch: AtomicU64::new(1),
            state,
        }
    }

    fn next_seq(&self) -> u8 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    fn next_noise_epoch(&self) -> u64 {
        self.noise_epoch.fetch_add(1, Ordering::Relaxed)
    }

    fn build_extended_read_frames(&self) -> Vec<Frame> {
        vec![
            build_get_config(self.next_seq(), ConfigCode::WearDetection),
            build_get_config(self.next_seq(), ConfigCode::DualConnection),
            build_get_config(self.next_seq(), ConfigCode::AutoAnswer),
            build_get_config(self.next_seq(), ConfigCode::EqPreset),
            build_get_config(self.next_seq(), ConfigCode::AdaptiveAudio),
            build_get_config(self.next_seq(), ConfigCode::LowLatency),
            build_get_spatial_state(self.next_seq()),
            build_get_sound_scene(self.next_seq()),
            build_get_config(self.next_seq(), ConfigCode::Gestures),
            build_get_config(self.next_seq(), ConfigCode::LongPressCycle),
        ]
    }

    /// Aplica un evento entrante e indica si conviene disparar consultas o alertas.
    pub fn apply_incoming_event(&self, event: TransportEvent) -> IncomingOutcome {
        let mut st = self.state.lock().unwrap();
        match event {
            TransportEvent::Connected { device_name } => {
                st.clear_device_session();
                st.connected = true;
                st.channel_busy = false;
                st.channel_busy_detail = None;
                st.channel_released = false;
                st.device_name = device_name;
                st.connected_at = Some(Instant::now());
                st.status_message = "Conectado · sincronizando...".to_string();
                IncomingOutcome::default()
            }
            TransportEvent::Disconnected { reason } => {
                // `transport.disconnect()` emite un evento broadcast asíncrono después de
                // `ReleaseChannel`; no sobrescribir el estado "canal liberado".
                if st.channel_released && !st.connected {
                    return IncomingOutcome::default();
                }
                st.clear_device_session();
                st.channel_busy = false;
                st.channel_busy_detail = None;
                st.channel_released = false;
                st.last_known_noise_mode = None;
                st.status_message = format!("Desconectado: {reason}");
                IncomingOutcome::default()
            }
            TransportEvent::FrameReceived(frame) => {
                st.last_rx_hex = Some(frame.to_hex());
                st.last_rx_at = Some(Instant::now());
                self.apply_frame_locked(&mut st, &frame)
            }
        }
    }

    fn check_low_battery(st: &mut AppState) -> Option<String> {
        let mut low_sides = Vec::new();
        match st.battery.left.percent {
            Some(p) if !st.battery.left.charging && p <= 20 => {
                if !st.low_battery_notified.0 {
                    st.low_battery_notified.0 = true;
                    low_sides.push(format!("Izq. {p}%"));
                }
            }
            Some(p) if st.battery.left.charging || p >= 25 => {
                st.low_battery_notified.0 = false;
            }
            _ => {}
        }
        match st.battery.right.percent {
            Some(p) if !st.battery.right.charging && p <= 20 => {
                if !st.low_battery_notified.1 {
                    st.low_battery_notified.1 = true;
                    low_sides.push(format!("Der. {p}%"));
                }
            }
            Some(p) if st.battery.right.charging || p >= 25 => {
                st.low_battery_notified.1 = false;
            }
            _ => {}
        }
        if low_sides.is_empty() {
            None
        } else {
            Some(format!("Batería baja: {}", low_sides.join(" · ")))
        }
    }

    fn apply_noise_reading(st: &mut AppState, mode: NoiseMode, level: u8) {
        let accept = match st.pending_noise {
            Some((target, deadline, _)) => {
                if mode == target {
                    st.pending_noise = None;
                    true
                } else if Instant::now() < deadline {
                    false
                } else {
                    st.pending_noise = None;
                    true
                }
            }
            None => true,
        };

        if accept {
            st.noise_mode = mode;
            st.noise_mode_known = true;
            st.last_known_noise_mode = Some(mode);
            match mode {
                NoiseMode::Anc => {
                    let clamped = level.min(19);
                    st.anc_level_raw = clamped;
                    st.anc_level = AncLevel::from_raw_level(clamped);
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

    fn apply_frame_locked(&self, st: &mut AppState, frame: &Frame) -> IncomingOutcome {
        let mut outcome = IncomingOutcome::default();

        // Si el auricular rechazó el cambio de modo (STATUS != 0), limpiar pendiente y leer estado real.
        if frame.status.unwrap_or(0) != 0 {
            if frame.opcode == opcode::SET_DEVICE_INFO && st.pending_noise.is_some() {
                st.pending_noise = None;
                outcome.noise_write_rejected = true;
            }
            return outcome;
        }

        match frame.opcode {
            opcode::GET_DEVICE_INFO | opcode::REPORT_STATUS => {
                let info = parse_device_info_tlv(frame.opcode, &frame.payload);
                if let Some(raw_bat) = info.battery_raw {
                    let prev_left_ch = st.battery.left.charging;
                    let prev_right_ch = st.battery.right.charging;
                    let prev_left_ok = st.battery.left.percent.is_some();
                    let prev_right_ok = st.battery.right.percent.is_some();

                    st.battery.apply_raw_slice(&raw_bat);

                    let left_flipped = prev_left_ok
                        && st.battery.left.percent.is_some()
                        && prev_left_ch != st.battery.left.charging;
                    let right_flipped = prev_right_ok
                        && st.battery.right.percent.is_some()
                        && prev_right_ch != st.battery.right.charging;
                    if left_flipped || right_flipped {
                        outcome.physical_state_changed = true;
                    }
                    outcome.low_battery_alert = Self::check_low_battery(st);
                }
                if let Some(name) = info.name {
                    if !name.is_empty() {
                        st.device_name = name;
                    }
                }
                if let Some(fw) = info.firmware {
                    st.firmware = Some(fw);
                }
                if let Some(hw) = info.hardware {
                    st.hardware_id = Some(hw);
                }
            }
            opcode::GET_DEVICE_RUN_INFO => {
                let run = parse_run_info_tlv(&frame.payload);
                if let Some(mode) = run.noise_mode {
                    Self::apply_noise_reading(st, mode, st.anc_level_raw);
                }
                if let Some(wear_det) = run.wear_detection {
                    st.wear_detection = Some(wear_det);
                }
            }
            opcode::GET_CONFIG | opcode::NOTIFY_CONFIG => {
                let snap = parse_config_snapshot(&frame.payload);
                if let Some((mode, level)) = snap.noise {
                    Self::apply_noise_reading(st, mode, level);
                }
                if let Some(wear) = snap.wear {
                    if let Some(prev) = st.wear_state {
                        if prev != wear {
                            outcome.physical_state_changed = true;
                        }
                    }
                    st.wear_state = Some(wear);
                }
                if let Some(adaptive) = snap.adaptive_anc {
                    st.adaptive_anc = Some(adaptive);
                }
                if let Some(adaptive_audio) = snap.adaptive_audio {
                    st.adaptive_audio = Some(adaptive_audio);
                }
                if let Some(auto_answer) = snap.auto_answer {
                    st.auto_answer = Some(auto_answer);
                }
                if let Some(dual) = snap.dual_connection {
                    st.dual_connection = Some(dual);
                }
                if let Some(wear_det) = snap.wear_detection {
                    st.wear_detection = Some(wear_det);
                }
                if let Some(low_lat) = snap.low_latency {
                    st.low_latency = Some(low_lat);
                }
                if let Some(eq) = snap.eq_preset {
                    st.eq_preset = Some(eq);
                }
                if let Some((spatial_on, head_on, raw)) = snap.spatial {
                    st.spatial.spatial_enabled = Some(spatial_on);
                    st.spatial.head_tracking = Some(head_on);
                    st.spatial.raw_spatial_byte = Some(raw);
                }
                if let Some((scene_on, scene)) = snap.sound_scene {
                    st.spatial.scene_enabled = Some(scene_on);
                    if scene.is_some() {
                        st.spatial.scene = scene;
                    }
                }
                if let Some(gestures) = snap.gestures {
                    for (gt, left_b, right_b) in gestures {
                        if let Some(act) = GestureAction::from_wire_byte(left_b, gt) {
                            st.gestures.set(gt, EarbudSide::Left, act);
                        }
                        if let Some(act) = GestureAction::from_wire_byte(right_b, gt) {
                            st.gestures.set(gt, EarbudSide::Right, act);
                        }
                    }
                }
                if let Some((left_c, right_c)) = snap.noise_cycle {
                    if left_c.is_some() {
                        st.noise_cycle_left = left_c;
                    }
                    if right_c.is_some() {
                        st.noise_cycle_right = right_c;
                    }
                }
            }
            _ => {}
        }

        outcome
    }

    /// Ejecuta un comando sobre el transporte. Si se inició un cambio manual de modo de ruido,
    /// devuelve `Some(epoch)` para programar la verificación sin bloquear el canal de comandos.
    pub async fn execute(
        &self,
        transport: &mut dyn EarbudTransport,
        cmd: AppCommand,
    ) -> Option<u64> {
        let mut frames: Vec<Frame> = Vec::new();
        let mut initiated_epoch: Option<u64> = None;

        match cmd {
            AppCommand::Connect => {
                let label = transport.transport_name().to_string();
                match transport.connect().await {
                    Ok(name) => {
                        let mut st = self.state.lock().unwrap();
                        st.clear_device_session();
                        st.connected = true;
                        st.channel_busy = false;
                        st.channel_busy_detail = None;
                        st.channel_released = false;
                        st.device_name = name;
                        st.transport_label = label;
                        st.connected_at = Some(Instant::now());
                        st.status_message = "Conectado · sincronizando...".to_string();
                        drop(st);
                        // Primero lo crítico
                        frames.push(build_get_device_info(self.next_seq()));
                        frames.push(build_get_noise_state(self.next_seq()));
                        frames.push(build_get_wear_state(self.next_seq()));
                        frames.push(build_get_config(self.next_seq(), ConfigCode::AdaptiveAnc));
                        // Luego el resto de características de Redmi Buds 6 Pro
                        frames.extend(self.build_extended_read_frames());
                    }
                    Err(TransportError::ChannelBusy(detail)) => {
                        let mut st = self.state.lock().unwrap();
                        st.clear_device_session();
                        st.channel_busy = true;
                        st.channel_busy_detail = Some(detail.clone());
                        st.channel_released = false;
                        st.status_message =
                            "Canal de control ocupado por otro dispositivo (ej. teléfono)"
                                .to_string();
                        warn!("Canal MIWEAR ocupado por otro dispositivo: {detail}");
                    }
                    Err(e) => {
                        let mut st = self.state.lock().unwrap();
                        st.clear_device_session();
                        st.channel_busy = false;
                        st.channel_busy_detail = None;
                        st.channel_released = false;
                        st.status_message = format!("Error: {e}");
                        warn!("Error al conectar: {e}");
                    }
                }
            }
            AppCommand::Disconnect => {
                let _ = transport.disconnect().await;
                let mut st = self.state.lock().unwrap();
                st.clear_device_session();
                st.channel_busy = false;
                st.channel_busy_detail = None;
                st.channel_released = false;
                st.last_known_noise_mode = None;
                st.status_message = "Desconectado".to_string();
            }
            AppCommand::ReleaseChannel { auto } => {
                let prev_mode = {
                    let st = self.state.lock().unwrap();
                    if st.noise_mode_known {
                        Some(st.noise_mode)
                    } else {
                        st.last_known_noise_mode
                    }
                };
                // Fijar `channel_released = true` antes del broadcast asíncrono de `disconnect()`.
                {
                    let mut st = self.state.lock().unwrap();
                    st.clear_device_session();
                    st.channel_busy = false;
                    st.channel_busy_detail = None;
                    st.channel_released = true;
                    st.last_known_noise_mode = prev_mode;
                    st.status_message = if auto {
                        "Modo compartido · canal libre para el teléfono".to_string()
                    } else {
                        "Canal liberado para otro dispositivo (ej. teléfono)".to_string()
                    };
                }
                let _ = transport.disconnect().await;
            }
            AppCommand::RefreshInfo => {
                let skip_noise = self.state.lock().unwrap().has_active_pending_noise();
                frames.push(build_get_device_info(self.next_seq()));
                if !skip_noise {
                    frames.push(build_get_noise_state(self.next_seq()));
                }
                frames.push(build_get_wear_state(self.next_seq()));
                frames.push(build_get_config(self.next_seq(), ConfigCode::AdaptiveAnc));
            }
            AppCommand::RefreshAll => {
                let skip_noise = self.state.lock().unwrap().has_active_pending_noise();
                frames.push(build_get_device_info(self.next_seq()));
                if !skip_noise {
                    frames.push(build_get_noise_state(self.next_seq()));
                }
                frames.push(build_get_wear_state(self.next_seq()));
                frames.push(build_get_config(self.next_seq(), ConfigCode::AdaptiveAnc));
                frames.extend(self.build_extended_read_frames());
            }
            AppCommand::RefreshNoise => {
                let skip_noise = self.state.lock().unwrap().has_active_pending_noise();
                if !skip_noise {
                    frames.push(build_get_noise_state(self.next_seq()));
                }
                frames.push(build_get_wear_state(self.next_seq()));
            }
            AppCommand::VerifyNoise(epoch) => {
                let still_pending = self.state.lock().unwrap().is_pending_epoch(epoch);
                if still_pending {
                    frames.push(build_get_noise_state(self.next_seq()));
                }
            }
            AppCommand::RotateNoiseMode => {
                let epoch = self.next_noise_epoch();
                let next = {
                    let mut st = self.state.lock().unwrap();
                    let base = if st.noise_mode_known {
                        Some(st.noise_mode)
                    } else {
                        st.last_known_noise_mode
                    };
                    let next = base
                        .map(|m| m.next_in_rotation())
                        .unwrap_or(NoiseMode::Anc);
                    st.noise_mode = next;
                    st.noise_mode_known = true;
                    st.last_known_noise_mode = Some(next);
                    st.pending_noise = Some((next, Instant::now() + NOISE_SETTLE_WINDOW, epoch));
                    st.status_message = format!("Rotado a {}", next.label_es());
                    next
                };
                info!("Rotando modo de ruido a {:?}", next);
                frames.push(build_set_noise_mode(self.next_seq(), next));
                initiated_epoch = Some(epoch);
            }
            AppCommand::SetNoiseMode(mode) => {
                let epoch = self.next_noise_epoch();
                {
                    let mut st = self.state.lock().unwrap();
                    st.noise_mode = mode;
                    st.noise_mode_known = true;
                    st.last_known_noise_mode = Some(mode);
                    st.pending_noise = Some((mode, Instant::now() + NOISE_SETTLE_WINDOW, epoch));
                    st.status_message = format!("Modo: {}", mode.label_es());
                }
                frames.push(build_set_noise_mode(self.next_seq(), mode));
                initiated_epoch = Some(epoch);
            }
            AppCommand::SetAncLevel(level) => {
                let raw = level.to_o76gl_level();
                {
                    let mut st = self.state.lock().unwrap();
                    st.anc_level = level;
                    st.anc_level_raw = raw;
                    st.status_message = format!("Intensidad ANC: {}", level.label_es());
                }
                frames.push(build_set_anc_raw_level(self.next_seq(), raw));
            }
            AppCommand::SetAncRawLevel(level) => {
                let clamped = level.min(19);
                {
                    let mut st = self.state.lock().unwrap();
                    st.anc_level_raw = clamped;
                    st.anc_level = AncLevel::from_raw_level(clamped);
                    st.status_message = format!("Intensidad ANC: nivel {}/19", clamped);
                }
                frames.push(build_set_anc_raw_level(self.next_seq(), clamped));
            }
            AppCommand::SetTransparencyLevel(level) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.transparency_level = level;
                    st.status_message = format!("Transparencia: {}", level.label_es());
                }
                frames.push(build_set_transparency_level(self.next_seq(), level));
            }
            AppCommand::SetAdaptiveAnc(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.adaptive_anc = Some(enabled);
                    st.status_message = if enabled {
                        "ANC adaptativo activado".to_string()
                    } else {
                        "ANC adaptativo desactivado".to_string()
                    };
                }
                frames.push(build_set_adaptive_anc(self.next_seq(), enabled));
            }
            AppCommand::SetAdaptiveAudio(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.adaptive_audio = Some(enabled);
                    st.status_message = if enabled {
                        "Sonido adaptativo activado".to_string()
                    } else {
                        "Sonido adaptativo desactivado".to_string()
                    };
                }
                frames.push(build_set_adaptive_audio(self.next_seq(), enabled));
            }
            AppCommand::SetWearDetection(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.wear_detection = Some(enabled);
                    st.status_message = if enabled {
                        "Detección de oído activada".to_string()
                    } else {
                        "Detección de oído desactivada".to_string()
                    };
                }
                frames.push(build_set_wear_detection(self.next_seq(), enabled));
            }
            AppCommand::SetLowLatency(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.low_latency = Some(enabled);
                    st.status_message = if enabled {
                        "Baja latencia activada".to_string()
                    } else {
                        "Baja latencia desactivada".to_string()
                    };
                }
                frames.push(build_set_low_latency(self.next_seq(), enabled));
            }
            AppCommand::SetDualConnection(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.dual_connection = Some(enabled);
                    st.status_message = if enabled {
                        "Conexión dual activada".to_string()
                    } else {
                        "Conexión dual desactivada".to_string()
                    };
                }
                frames.push(build_set_dual_connection(self.next_seq(), enabled));
            }
            AppCommand::SetAutoAnswer(enabled) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.auto_answer = Some(enabled);
                    st.status_message = if enabled {
                        "Respuesta automática activada".to_string()
                    } else {
                        "Respuesta automática desactivada".to_string()
                    };
                }
                frames.push(build_set_auto_answer(self.next_seq(), enabled));
            }
            AppCommand::SetEqPreset(preset) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.eq_preset = Some(preset);
                    st.status_message = format!("Ecualizador: {}", preset.label_es());
                }
                frames.push(build_set_eq_preset(self.next_seq(), preset));
            }
            AppCommand::SetSpatialAudio {
                enabled,
                head_tracking,
            } => {
                let effective_head = enabled && head_tracking;
                let base_raw = {
                    let mut st = self.state.lock().unwrap();
                    st.spatial.spatial_enabled = Some(enabled);
                    st.spatial.head_tracking = Some(effective_head);
                    st.status_message = if enabled {
                        if effective_head {
                            "Audio espacial con seguimiento activado".to_string()
                        } else {
                            "Audio espacial activado".to_string()
                        }
                    } else {
                        "Audio espacial desactivado".to_string()
                    };
                    st.spatial.raw_spatial_byte
                };
                frames.push(build_set_spatial_audio(
                    self.next_seq(),
                    enabled,
                    effective_head,
                    base_raw,
                ));
            }
            AppCommand::SetSoundScene { enabled, scene } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.spatial.scene_enabled = Some(enabled);
                    st.spatial.scene = Some(scene);
                    st.status_message = if enabled {
                        format!("Escena de sonido: {}", scene.label_es())
                    } else {
                        "Escena de sonido desactivada".to_string()
                    };
                }
                frames.push(build_set_sound_scene(self.next_seq(), enabled, scene));
            }
            AppCommand::SetGesture {
                gesture,
                side,
                action,
            } => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.gestures.set(gesture, side, action);
                    st.status_message = format!(
                        "Gesto {}: {}",
                        gesture.label_es(),
                        action.label_es()
                    );
                }
                frames.push(build_set_gesture(self.next_seq(), gesture, side, action));
            }
            AppCommand::SetNoiseCycle { side, cycle } => {
                {
                    let mut st = self.state.lock().unwrap();
                    match side {
                        EarbudSide::Left => st.noise_cycle_left = Some(cycle),
                        EarbudSide::Right => st.noise_cycle_right = Some(cycle),
                    }
                    st.status_message = format!("Ciclo pulsación larga: {}", cycle.label_es());
                }
                frames.push(build_set_noise_cycle(self.next_seq(), side, cycle));
            }
            AppCommand::StartFindEarbuds(target) => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.find_ringing = Some(target);
                    st.status_message = format!("Buscando audífono: {}", target.label_es());
                }
                // Igual que Gadgetbridge: enviar stop antes de start para reiniciar el tono limpiamente.
                frames.push(build_find_device(self.next_seq(), false, FindTarget::Both));
                frames.push(build_find_device(self.next_seq(), true, target));
            }
            AppCommand::StopFindEarbuds => {
                {
                    let mut st = self.state.lock().unwrap();
                    st.find_ringing = None;
                    st.status_message = "Tono de búsqueda detenido".to_string();
                }
                frames.push(build_find_device(self.next_seq(), false, FindTarget::Both));
            }
        }

        for (idx, frame) in frames.into_iter().enumerate() {
            if idx > 0 {
                tokio::time::sleep(Duration::from_millis(55)).await;
            }
            {
                let mut st = self.state.lock().unwrap();
                st.last_tx_hex = Some(frame.to_hex());
            }
            if let Err(e) = transport.send_frame(&frame).await {
                warn!("Error enviando trama {}: {e}", frame.to_hex());
                let _ = transport.disconnect().await;
                let mut st = self.state.lock().unwrap();
                st.clear_device_session();
                st.channel_busy = false;
                st.channel_busy_detail = None;
                st.channel_released = false;
                st.last_known_noise_mode = None;
                st.status_message = "Desconectado: enlace perdido".to_string();
                return None;
            }
        }

        initiated_epoch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::mock::MockTransport;

    #[tokio::test]
    async fn connect_syncs_real_noise_mode_and_extended_configs() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::with_mode(NoiseMode::Transparency);
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }

        let st = state.lock().unwrap();
        assert!(st.connected);
        assert!(st.noise_mode_known);
        assert_eq!(st.noise_mode, NoiseMode::Transparency);
        assert_eq!(st.firmware.as_deref(), Some("2.0.6.2"));
        assert_eq!(st.hardware_id.as_deref(), Some("VID: 0x2717 · PID: 0x509E"));
        assert_eq!(st.wear_detection, Some(true));
        assert_eq!(st.dual_connection, Some(true));
        assert_eq!(st.auto_answer, Some(false));
        assert_eq!(st.low_latency, Some(false));
        assert_eq!(st.adaptive_anc, Some(false));
        assert_eq!(st.adaptive_audio, Some(false));
        assert_eq!(st.eq_preset, Some(EqPreset::Standard));
        assert_eq!(st.spatial.spatial_enabled, Some(false));
        assert_eq!(st.spatial.scene, Some(SoundScene::Music));
        assert_eq!(
            st.gestures.get(GestureType::DoubleTap, EarbudSide::Left),
            Some(GestureAction::PlayPause)
        );
        assert_eq!(st.noise_cycle_left, Some(NoiseCycle::All));
        assert_eq!(
            st.wear_state,
            Some(WearState {
                left_in_ear: true,
                right_in_ear: true
            })
        );
    }

    #[tokio::test]
    async fn disconnect_clears_battery_and_extended_state() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::new();
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert!(state.lock().unwrap().connected);
        assert!(state.lock().unwrap().battery.left.percent.is_some());

        controller
            .execute(&mut transport, AppCommand::Disconnect)
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }

        let st = state.lock().unwrap();
        assert!(!st.connected);
        assert_eq!(st.battery.left.percent, None);
        assert_eq!(st.battery.right.percent, None);
        assert_eq!(st.battery.case.percent, None);
        assert!(!st.noise_mode_known);
        assert_eq!(st.wear_state, None);
        assert_eq!(st.firmware, None);
        assert_eq!(st.hardware_id, None);
        assert_eq!(st.eq_preset, None);
        assert_eq!(st.dual_connection, None);
        assert_eq!(st.transport_label, "Sin conexión");
    }

    #[tokio::test]
    async fn spatial_gestures_and_find_commands_update_state() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::new();
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        controller
            .execute(
                &mut transport,
                AppCommand::SetSpatialAudio {
                    enabled: true,
                    head_tracking: true,
                },
            )
            .await;
        controller
            .execute(
                &mut transport,
                AppCommand::SetSoundScene {
                    enabled: true,
                    scene: SoundScene::Game,
                },
            )
            .await;
        controller
            .execute(
                &mut transport,
                AppCommand::SetGesture {
                    gesture: GestureType::TripleTap,
                    side: EarbudSide::Right,
                    action: GestureAction::VolumeUp,
                },
            )
            .await;
        controller
            .execute(
                &mut transport,
                AppCommand::StartFindEarbuds(FindTarget::Left),
            )
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }

        let st = state.lock().unwrap();
        assert_eq!(st.spatial.spatial_enabled, Some(true));
        assert_eq!(st.spatial.head_tracking, Some(true));
        assert_eq!(st.spatial.scene_enabled, Some(true));
        assert_eq!(st.spatial.scene, Some(SoundScene::Game));
        assert_eq!(
            st.gestures.get(GestureType::TripleTap, EarbudSide::Right),
            Some(GestureAction::VolumeUp)
        );
        assert_eq!(st.find_ringing, Some(FindTarget::Left));
        drop(st);

        controller
            .execute(&mut transport, AppCommand::StopFindEarbuds)
            .await;
        assert_eq!(state.lock().unwrap().find_ringing, None);
    }

    #[tokio::test]
    async fn rotate_noise_mode_updates_mock_and_state() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::new();
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Anc);

        controller
            .execute(&mut transport, AppCommand::RotateNoiseMode)
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Transparency);

        controller
            .execute(&mut transport, AppCommand::RotateNoiseMode)
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Off);

        controller
            .execute(&mut transport, AppCommand::RotateNoiseMode)
            .await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Anc);
    }

    #[tokio::test]
    async fn stale_readback_during_settle_window_does_not_flicker_ui() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut transport = MockTransport::with_mode(NoiseMode::Anc);
        let mut rx = transport.subscribe();

        controller.execute(&mut transport, AppCommand::Connect).await;
        while let Ok(ev) = rx.try_recv() {
            controller.apply_incoming_event(ev);
        }
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Anc);

        let epoch = controller
            .execute(
                &mut transport,
                AppCommand::SetNoiseMode(NoiseMode::Transparency),
            )
            .await
            .expect("debe devolver epoch pendiente");
        assert!(state.lock().unwrap().is_pending_epoch(epoch));

        let stale = Frame::response(
            opcode::GET_CONFIG,
            0x00,
            0x99,
            vec![0x04, 0x00, 0x0B, NoiseMode::Anc.to_byte(), 0x00],
        );
        controller.apply_incoming_event(TransportEvent::FrameReceived(stale));
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Transparency);
        assert!(state.lock().unwrap().is_pending_epoch(epoch));

        let confirm = Frame::notify(
            opcode::NOTIFY_CONFIG,
            0x9A,
            vec![0x04, 0x00, 0x0B, NoiseMode::Transparency.to_byte(), 0x00],
        );
        controller.apply_incoming_event(TransportEvent::FrameReceived(confirm));
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Transparency);
        assert!(!state.lock().unwrap().is_pending_epoch(epoch));
    }

    #[test]
    fn expired_pending_noise_or_rejection_reconciles_with_device() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());

        {
            let mut st = state.lock().unwrap();
            st.noise_mode = NoiseMode::Anc;
            st.noise_mode_known = true;
            st.pending_noise = Some((
                NoiseMode::Anc,
                Instant::now() - Duration::from_millis(10),
                42,
            ));
        }
        let real = Frame::response(
            opcode::GET_CONFIG,
            0x00,
            0x10,
            vec![0x04, 0x00, 0x0B, NoiseMode::Off.to_byte(), 0x00],
        );
        controller.apply_incoming_event(TransportEvent::FrameReceived(real));
        let st = state.lock().unwrap();
        assert_eq!(st.noise_mode, NoiseMode::Off);
        assert!(st.pending_noise.is_none());
        drop(st);

        {
            let mut st = state.lock().unwrap();
            st.pending_noise = Some((
                NoiseMode::Anc,
                Instant::now() + NOISE_SETTLE_WINDOW,
                43,
            ));
        }
        let err = Frame::response(opcode::SET_DEVICE_INFO, 0x01, 0x11, vec![]);
        let outcome = controller.apply_incoming_event(TransportEvent::FrameReceived(err));
        assert!(outcome.noise_write_rejected);
        assert!(state.lock().unwrap().pending_noise.is_none());
    }

    #[test]
    fn charging_and_wear_transitions_trigger_refresh_flag() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());

        let b1 = Frame::notify(opcode::REPORT_STATUS, 0x01, vec![0x04, 0x00, 90, 90, 70]);
        assert!(
            !controller
                .apply_incoming_event(TransportEvent::FrameReceived(b1))
                .physical_state_changed
        );

        let b2 = Frame::notify(
            opcode::REPORT_STATUS,
            0x02,
            vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70],
        );
        assert!(
            controller
                .apply_incoming_event(TransportEvent::FrameReceived(b2))
                .physical_state_changed
        );
        assert!(state.lock().unwrap().battery.right.charging);

        let b3 = Frame::notify(
            opcode::REPORT_STATUS,
            0x03,
            vec![0x04, 0x00, 90, 0x80 | 90, 0x80 | 70],
        );
        assert!(
            !controller
                .apply_incoming_event(TransportEvent::FrameReceived(b3))
                .physical_state_changed
        );

        let w1 = Frame::notify(opcode::NOTIFY_CONFIG, 0x04, vec![0x03, 0x00, 0x0C, 0x0C]);
        assert!(
            !controller
                .apply_incoming_event(TransportEvent::FrameReceived(w1))
                .physical_state_changed
        );
        let w2 = Frame::notify(opcode::NOTIFY_CONFIG, 0x05, vec![0x03, 0x00, 0x0C, 0x08]);
        assert!(
            controller
                .apply_incoming_event(TransportEvent::FrameReceived(w2))
                .physical_state_changed
        );
    }

    #[test]
    fn low_battery_alert_fires_once_until_recovery_or_charging() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state);

        let low1 = Frame::notify(opcode::REPORT_STATUS, 0x01, vec![0x04, 0x00, 18, 90, 70]);
        let o1 = controller.apply_incoming_event(TransportEvent::FrameReceived(low1));
        assert_eq!(o1.low_battery_alert.as_deref(), Some("Batería baja: Izq. 18%"));

        // Repetida -> no spam
        let low2 = Frame::notify(opcode::REPORT_STATUS, 0x02, vec![0x04, 0x00, 17, 90, 70]);
        let o2 = controller.apply_incoming_event(TransportEvent::FrameReceived(low2));
        assert!(o2.low_battery_alert.is_none());

        // Entra a cargar -> resetea bandera
        let ch = Frame::notify(
            opcode::REPORT_STATUS,
            0x03,
            vec![0x04, 0x00, 0x80 | 17, 90, 70],
        );
        assert!(
            controller
                .apply_incoming_event(TransportEvent::FrameReceived(ch))
                .low_battery_alert
                .is_none()
        );

        let low3 = Frame::notify(opcode::REPORT_STATUS, 0x04, vec![0x04, 0x00, 16, 90, 70]);
        assert_eq!(
            controller
                .apply_incoming_event(TransportEvent::FrameReceived(low3))
                .low_battery_alert
                .as_deref(),
            Some("Batería baja: Izq. 16%")
        );
    }

    struct BusyTransport {
        tx: tokio::sync::broadcast::Sender<TransportEvent>,
    }

    #[async_trait::async_trait]
    impl EarbudTransport for BusyTransport {
        fn transport_name(&self) -> &'static str {
            "RFCOMM (test)"
        }
        async fn connect(&mut self) -> Result<String, TransportError> {
            Err(TransportError::ChannelBusy("MIWEAR ocupado".into()))
        }
        async fn disconnect(&mut self) -> Result<(), TransportError> {
            Ok(())
        }
        async fn send_frame(&self, _frame: &Frame) -> Result<(), TransportError> {
            Err(TransportError::NotConnected)
        }
        fn subscribe(&self) -> tokio::sync::broadcast::Receiver<TransportEvent> {
            self.tx.subscribe()
        }
        fn is_connected(&self) -> bool {
            false
        }
    }

    #[test]
    fn reconnect_policy_backs_off_and_resets_on_presence_edge() {
        let mut policy = ReconnectPolicy::default();
        let t0 = Instant::now();

        assert_eq!(policy.evaluate_poll(t0, true), PollDecision::AttemptNow);

        policy.record_failure(t0, true);
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(14), true),
            PollDecision::Skip
        );
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(15), true),
            PollDecision::AttemptNow
        );

        policy.record_failure(t0 + Duration::from_secs(15), true);
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(44), true),
            PollDecision::Skip
        );
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(45), true),
            PollDecision::AttemptNow
        );

        policy.record_failure(t0 + Duration::from_secs(45), true);
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(104), true),
            PollDecision::Skip
        );
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(105), true),
            PollDecision::AttemptNow
        );

        // Desconectado de Windows -> avisa DeviceWentOffline y resetea backoff.
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(106), false),
            PollDecision::DeviceWentOffline
        );
        // Al reaparecer en Windows (false -> true) reintenta de inmediato.
        assert_eq!(
            policy.evaluate_poll(t0 + Duration::from_secs(107), true),
            PollDecision::AttemptNow
        );
    }

    #[tokio::test]
    async fn release_channel_preserves_last_mode_and_ignores_trailing_disconnect() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let mut mock = MockTransport::new();

        controller.execute(&mut mock, AppCommand::Connect).await;
        controller
            .execute(&mut mock, AppCommand::SetNoiseMode(NoiseMode::Anc))
            .await;

        controller
            .execute(&mut mock, AppCommand::ReleaseChannel { auto: false })
            .await;

        {
            let st = state.lock().unwrap();
            assert!(!st.connected);
            assert!(st.channel_released);
            assert!(!st.channel_busy);
            assert_eq!(st.last_known_noise_mode, Some(NoiseMode::Anc));
        }

        // Evento broadcast tardío emitido por `transport.disconnect()` no debe borrar `channel_released`.
        controller.apply_incoming_event(TransportEvent::Disconnected {
            reason: "Desconexión manual".into(),
        });
        {
            let st = state.lock().unwrap();
            assert!(st.channel_released);
            assert_eq!(st.last_known_noise_mode, Some(NoiseMode::Anc));
            assert!(st.status_message.contains("Canal liberado"));
        }

        // Al despertar y rotar, debe avanzar desde ANC hacia Transparency.
        controller.execute(&mut mock, AppCommand::Connect).await;
        controller
            .execute(&mut mock, AppCommand::RotateNoiseMode)
            .await;
        assert_eq!(state.lock().unwrap().noise_mode, NoiseMode::Transparency);
    }

    #[tokio::test]
    async fn channel_busy_error_sets_flag_and_clear_status() {
        let state = Arc::new(Mutex::new(AppState::default()));
        let controller = Controller::new(state.clone());
        let (tx, _) = tokio::sync::broadcast::channel(4);
        let mut busy = BusyTransport { tx };

        controller.execute(&mut busy, AppCommand::Connect).await;
        let st = state.lock().unwrap();
        assert!(!st.connected);
        assert!(st.channel_busy);
        assert!(!st.channel_released);
        assert_eq!(st.channel_busy_detail.as_deref(), Some("MIWEAR ocupado"));
        assert!(st.status_message.contains("ocupado"));
    }
}
