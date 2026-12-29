//! Interfaz responsiva de alto contraste estilo Xiaomi Earbuds en `eframe` / `egui`.
//! - Vista compacta (< 680 px): minimalista para uso diario.
//! - Vista expandida / pantalla completa (>= 680 px): 2 o 3 columnas con todas las funciones
//!   reales de Redmi Buds 6 Pro (`o76gl`), gestos, audio espacial, buscar audífonos y diagnóstico.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, FontFamily, FontId, Frame as EguiFrame, Grid, Layout, Margin, RichText,
    Rounding, ScrollArea, Stroke, TextStyle, Vec2,
};
use tokio::sync::mpsc;

use crate::app::config::{apply_start_with_windows, AppConfig};
use crate::app::hotkeys::platform::HotkeyManager;
use crate::app::hotkeys::HotkeyAction;
use crate::app::icon::{APP_ICON_RGBA, APP_ICON_SIZE};
use crate::app::state::{AppCommand, AppState, SharedState};
use crate::app::tray::platform::SystemTray;
use crate::app::tray::{notify_mode_change, TrayAction};
use crate::protocol::commands::{
    AncLevel, BatteryReading, BatteryStatus, EarbudSide, EqPreset, FindTarget, GestureAction,
    GestureType, NoiseCycle, NoiseMode, SoundScene, TransparencyLevel,
};

// Paleta de alto contraste inspirada en Xiaomi Earbuds (modo oscuro nítido)
const COLOR_BG: Color32 = Color32::from_rgb(13, 16, 22);
const COLOR_CARD: Color32 = Color32::from_rgb(24, 29, 38);
const COLOR_SUBCARD: Color32 = Color32::from_rgb(33, 40, 52);
const COLOR_BORDER: Color32 = Color32::from_rgb(60, 70, 90);
const COLOR_TEXT: Color32 = Color32::from_rgb(248, 250, 252);
const COLOR_MUTED: Color32 = Color32::from_rgb(212, 220, 232);
const COLOR_DIM: Color32 = Color32::from_rgb(172, 184, 202);
const COLOR_ANC: Color32 = Color32::from_rgb(22, 119, 255); // Azul Xiaomi
const COLOR_TRANSP: Color32 = Color32::from_rgb(34, 197, 142); // Verde menta brillante
const COLOR_OFF: Color32 = Color32::from_rgb(100, 116, 139); // Gris pizarra
const COLOR_DANGER: Color32 = Color32::from_rgb(239, 68, 68);
const COLOR_WARN_BG: Color32 = Color32::from_rgb(44, 36, 28);
const COLOR_WARN_BORDER: Color32 = Color32::from_rgb(148, 102, 42);
const COLOR_WARN_TEXT: Color32 = Color32::from_rgb(254, 226, 118);

pub struct MiBudsApp {
    state: SharedState,
    config: AppConfig,
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
    low_battery_alerts: Arc<AtomicBool>,
    shared_multipoint_mode: Arc<AtomicBool>,
    tray: Option<SystemTray>,
    hotkeys: Option<HotkeyManager>,
    app_icon_tex: egui::TextureHandle,
    show_settings: bool,
    quitting: bool,
    is_expanded: bool,
    last_styled_expanded: Option<bool>,
    anc_slider_draft: Option<u8>,
    settings_feedback: Option<(String, bool, Instant)>,
    diag_copied_at: Option<Instant>,
    last_tray_signature: (NoiseMode, bool, bool, bool, bool, BatteryStatus),
}

impl MiBudsApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: SharedState,
        config: AppConfig,
        cmd_tx: mpsc::UnboundedSender<AppCommand>,
        low_battery_alerts: Arc<AtomicBool>,
        shared_multipoint_mode: Arc<AtomicBool>,
    ) -> Self {
        Self::apply_minimal_style(&cc.egui_ctx);

        let icon_image = egui::ColorImage::from_rgba_unmultiplied(
            [APP_ICON_SIZE as usize, APP_ICON_SIZE as usize],
            APP_ICON_RGBA,
        );
        let app_icon_tex =
            cc.egui_ctx
                .load_texture("mibuds-app-icon", icon_image, egui::TextureOptions::LINEAR);

        let (
            initial_mode,
            initial_known,
            initial_connected,
            initial_busy,
            initial_released,
            initial_battery,
        ) = {
            let st = state.lock().unwrap();
            (
                st.noise_mode,
                st.noise_mode_known,
                st.connected,
                st.channel_busy,
                st.channel_released,
                st.battery,
            )
        };

        let tray = SystemTray::new(initial_mode, initial_connected && initial_known).ok();
        let hotkeys = HotkeyManager::new(&config.hotkeys).ok();

        Self {
            state,
            config,
            cmd_tx,
            low_battery_alerts,
            shared_multipoint_mode,
            tray,
            hotkeys,
            app_icon_tex,
            show_settings: false,
            quitting: false,
            is_expanded: false,
            last_styled_expanded: None,
            anc_slider_draft: None,
            settings_feedback: None,
            diag_copied_at: None,
            last_tray_signature: (
                initial_mode,
                initial_known,
                initial_connected,
                initial_busy,
                initial_released,
                initial_battery,
            ),
        }
    }

    fn apply_minimal_style(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = COLOR_BG;
        visuals.window_fill = COLOR_CARD;
        visuals.extreme_bg_color = Color32::from_rgb(16, 20, 28);
        visuals.override_text_color = Some(COLOR_TEXT);

        visuals.selection.bg_fill = COLOR_ANC;
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

        visuals.widgets.noninteractive.rounding = Rounding::same(12.0);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, COLOR_TEXT);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, COLOR_BORDER);

        visuals.widgets.inactive.rounding = Rounding::same(10.0);
        visuals.widgets.inactive.bg_fill = Color32::from_rgb(42, 50, 66);
        visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(38, 46, 60);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(76, 89, 112));
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, COLOR_TEXT);

        visuals.widgets.hovered.rounding = Rounding::same(10.0);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(56, 67, 88);
        visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(50, 60, 80);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(120, 138, 168));
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

        visuals.widgets.active.rounding = Rounding::same(10.0);
        visuals.widgets.active.bg_fill = Color32::from_rgb(66, 78, 102);
        visuals.widgets.active.weak_bg_fill = Color32::from_rgb(60, 72, 94);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

        ctx.set_visuals(visuals);
    }

    fn apply_responsive_text_styles(&mut self, ctx: &egui::Context, expanded: bool) {
        if self.last_styled_expanded == Some(expanded) {
            return;
        }
        let (body, button, small, mono, heading) = if expanded {
            (14.5, 14.0, 12.5, 12.5, 24.0)
        } else {
            (13.5, 13.0, 11.5, 11.5, 19.0)
        };
        ctx.style_mut(|style| {
            style
                .text_styles
                .insert(TextStyle::Body, FontId::new(body, FontFamily::Proportional));
            style.text_styles.insert(
                TextStyle::Button,
                FontId::new(button, FontFamily::Proportional),
            );
            style
                .text_styles
                .insert(TextStyle::Small, FontId::new(small, FontFamily::Proportional));
            style
                .text_styles
                .insert(TextStyle::Monospace, FontId::new(mono, FontFamily::Monospace));
            style.text_styles.insert(
                TextStyle::Heading,
                FontId::new(heading, FontFamily::Proportional),
            );
        });
        self.last_styled_expanded = Some(expanded);
    }

    fn card_title(&self, ui: &mut egui::Ui, text: &str) {
        let size = if self.is_expanded { 15.5 } else { 14.5 };
        ui.label(
            RichText::new(text)
                .size(size)
                .strong()
                .color(Color32::WHITE),
        );
    }

    fn card_frame() -> EguiFrame {
        EguiFrame::default()
            .fill(COLOR_CARD)
            .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
            .rounding(Rounding::same(16.0))
            .inner_margin(Margin::same(14.0))
    }

    fn send(&self, cmd: AppCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    fn save_preferences(&mut self) {
        self.low_battery_alerts
            .store(self.config.low_battery_alerts, Ordering::Relaxed);
        let prev_shared = self
            .shared_multipoint_mode
            .swap(self.config.shared_multipoint_mode, Ordering::Relaxed);
        if prev_shared && !self.config.shared_multipoint_mode {
            let released = self.state.lock().unwrap().channel_released;
            if released {
                self.send(AppCommand::Connect);
            }
        }
        self.hotkeys = HotkeyManager::new(&self.config.hotkeys).ok();
        let save_res = self.config.save();
        let startup_res = apply_start_with_windows(self.config.start_with_windows);
        match (save_res, startup_res) {
            (Ok(()), Ok(())) => {
                self.settings_feedback = Some((
                    "Configuración guardada".to_string(),
                    false,
                    Instant::now(),
                ));
            }
            (Err(e), _) => {
                self.settings_feedback = Some((
                    format!("Error guardando config: {e}"),
                    true,
                    Instant::now(),
                ));
            }
            (Ok(()), Err(e)) => {
                self.settings_feedback = Some((
                    format!("Guardado (inicio Windows: {e})"),
                    true,
                    Instant::now(),
                ));
            }
        }
    }

    fn handle_close_to_tray(&mut self, ctx: &egui::Context) {
        if self.config.minimize_to_tray && !self.quitting && self.tray.is_some() {
            let close_requested = ctx.input(|i| i.viewport().close_requested());
            if close_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
    }

    fn can_send_mode_command(&self) -> bool {
        let st = self.state.lock().unwrap();
        st.connected || st.channel_released || self.config.shared_multipoint_mode
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        if let Some(ref hk) = self.hotkeys {
            if let Some(action) = hk.poll_action() {
                if self.can_send_mode_command() {
                    let notify_mode = match action {
                        HotkeyAction::RotateMode => {
                            self.send(AppCommand::RotateNoiseMode);
                            let st = self.state.lock().unwrap();
                            let base = if st.noise_mode_known {
                                Some(st.noise_mode)
                            } else {
                                st.last_known_noise_mode
                            };
                            Some(
                                base.map(|m| m.next_in_rotation())
                                    .unwrap_or(NoiseMode::Anc),
                            )
                        }
                        HotkeyAction::SetAnc => {
                            self.send(AppCommand::SetNoiseMode(NoiseMode::Anc));
                            Some(NoiseMode::Anc)
                        }
                        HotkeyAction::SetTransparency => {
                            self.send(AppCommand::SetNoiseMode(NoiseMode::Transparency));
                            Some(NoiseMode::Transparency)
                        }
                        HotkeyAction::SetOff => {
                            self.send(AppCommand::SetNoiseMode(NoiseMode::Off));
                            Some(NoiseMode::Off)
                        }
                    };
                    if self.config.show_notifications {
                        if let Some(m) = notify_mode {
                            notify_mode_change(m);
                        }
                    }
                }
            }
        }

        if let Some(ref tray) = self.tray {
            if let Some(action) = tray.poll_action() {
                match action {
                    TrayAction::RotateMode => {
                        if self.can_send_mode_command() {
                            self.send(AppCommand::RotateNoiseMode);
                        }
                    }
                    TrayAction::SetAnc => {
                        if self.can_send_mode_command() {
                            self.send(AppCommand::SetNoiseMode(NoiseMode::Anc));
                        }
                    }
                    TrayAction::SetTransparency => {
                        if self.can_send_mode_command() {
                            self.send(AppCommand::SetNoiseMode(NoiseMode::Transparency));
                        }
                    }
                    TrayAction::SetOff => {
                        if self.can_send_mode_command() {
                            self.send(AppCommand::SetNoiseMode(NoiseMode::Off));
                        }
                    }
                    TrayAction::Connect => {
                        self.send(AppCommand::Connect);
                    }
                    TrayAction::ReleaseChannel => {
                        self.send(AppCommand::ReleaseChannel { auto: false });
                    }
                    TrayAction::ShowWindow => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    TrayAction::TrayLeftClick => {
                        if self.config.rotate_on_tray_click && self.can_send_mode_command() {
                            self.send(AppCommand::RotateNoiseMode);
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        }
                    }
                    TrayAction::Quit => {
                        self.quitting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }

            let st = self.state.lock().unwrap();
            let sig = (
                st.noise_mode,
                st.noise_mode_known,
                st.connected,
                st.channel_busy,
                st.channel_released,
                st.battery,
            );
            if sig != self.last_tray_signature {
                let tooltip = if !st.connected {
                    if st.channel_busy {
                        format!("{} · Canal ocupado por teléfono", st.device_name)
                    } else if st.channel_released {
                        format!("{} · Canal libre (multipunto)", st.device_name)
                    } else {
                        format!("{} · Desconectado", st.device_name)
                    }
                } else {
                    let mode_label = if st.noise_mode_known {
                        st.noise_mode.label_es()
                    } else {
                        "Sincronizando"
                    };
                    format!(
                        "{} · {} (I: {} D: {})",
                        st.device_name,
                        mode_label,
                        st.battery.left.display(),
                        st.battery.right.display()
                    )
                };
                let icon_connected = st.connected && st.noise_mode_known;
                tray.update_status(st.noise_mode, icon_connected, &tooltip);
                self.last_tray_signature = sig;
            }
        }
    }

    fn meta_chip(ui: &mut egui::Ui, text: &str, color: Color32) {
        EguiFrame::default()
            .fill(COLOR_SUBCARD)
            .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
            .rounding(Rounding::same(8.0))
            .inner_margin(Margin::symmetric(9.0, 4.0))
            .show(ui, |ui| {
                ui.label(RichText::new(text).size(12.0).color(color));
            });
    }

    fn render_status_banner(ui: &mut egui::Ui, snapshot: &AppState) {
        if snapshot.channel_busy {
            EguiFrame::default()
                .fill(COLOR_WARN_BG)
                .stroke(Stroke::new(1.0_f32, COLOR_WARN_BORDER))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::symmetric(12.0, 9.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "Canal de control ocupado por otro dispositivo (ej. app Xiaomi Earbuds o sistema del teléfono). El audio multipunto sigue funcionando normal.",
                        )
                        .size(12.5)
                        .strong()
                        .color(COLOR_WARN_TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Cierra la app Xiaomi Earbuds en el teléfono (o desconecta 1 s el BT del teléfono) y pulsa Conectar.",
                        )
                        .size(11.5)
                        .color(COLOR_MUTED),
                    );
                });
        } else if snapshot.channel_released {
            EguiFrame::default()
                .fill(Color32::from_rgb(24, 34, 52))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(59, 130, 246)))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::symmetric(12.0, 9.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("Canal liberado para el teléfono · Audio multipunto activo")
                            .size(12.5)
                            .strong()
                            .color(Color32::from_rgb(191, 219, 254)),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(
                            "Pulsa cualquier modo, Ctrl+Alt+N o Conectar para retomar el control.",
                        )
                        .size(11.5)
                        .color(COLOR_MUTED),
                    );
                });
        } else {
            EguiFrame::default()
                .fill(COLOR_WARN_BG)
                .stroke(Stroke::new(1.0_f32, COLOR_WARN_BORDER))
                .rounding(Rounding::same(12.0))
                .inner_margin(Margin::symmetric(12.0, 9.0))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "Audífonos desconectados · Se reconectará automáticamente al conectarlos en Windows",
                        )
                        .size(12.5)
                        .color(COLOR_WARN_TEXT),
                    );
                });
        }
    }

    fn battery_sublabel(
        snapshot: &AppState,
        side: Option<EarbudSide>,
        verbose: bool,
    ) -> Option<&'static str> {
        if !snapshot.connected {
            return if verbose { Some("Sin señal") } else { None };
        }
        let reading = match side {
            Some(EarbudSide::Left) => snapshot.battery.left,
            Some(EarbudSide::Right) => snapshot.battery.right,
            None => snapshot.battery.case,
        };
        if reading.charging {
            return Some(if verbose && side.is_some() {
                "Cargando en estuche"
            } else {
                "Cargando"
            });
        }
        match (side, snapshot.wear_state) {
            (Some(EarbudSide::Left), Some(w)) => Some(if w.left_in_ear {
                if verbose {
                    "En el oído"
                } else {
                    "En oído"
                }
            } else if verbose {
                "Fuera del oído"
            } else {
                "Fuera"
            }),
            (Some(EarbudSide::Right), Some(w)) => Some(if w.right_in_ear {
                if verbose {
                    "En el oído"
                } else {
                    "En oído"
                }
            } else if verbose {
                "Fuera del oído"
            } else {
                "Fuera"
            }),
            _ => {
                if verbose && reading.percent.is_none() {
                    Some("Sin señal")
                } else {
                    None
                }
            }
        }
    }

    fn render_battery_pill(
        ui: &mut egui::Ui,
        label: &str,
        reading: BatteryReading,
        connected: bool,
        expanded: bool,
        sublabel: Option<&str>,
    ) {
        let display_reading = if connected {
            reading
        } else {
            BatteryReading::default()
        };
        let frame = EguiFrame::default()
            .fill(COLOR_SUBCARD)
            .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::symmetric(8.0, 9.0));
        frame.show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(label)
                        .size(if expanded { 12.5 } else { 11.5 })
                        .strong()
                        .color(COLOR_MUTED),
                );
                ui.add_space(3.0);
                let pct_color = if !connected {
                    COLOR_DIM
                } else {
                    match display_reading.percent {
                        Some(p) if p <= 20 => Color32::from_rgb(252, 129, 129),
                        Some(_) => COLOR_TEXT,
                        None => COLOR_DIM,
                    }
                };
                ui.label(
                    RichText::new(display_reading.display())
                        .size(if expanded { 17.5 } else { 16.0 })
                        .strong()
                        .color(pct_color),
                );
                if connected {
                    if let Some(p) = display_reading.percent {
                        ui.add_space(4.0);
                        let frac = (p as f32 / 100.0).clamp(0.0, 1.0);
                        let bar_color = if p <= 20 {
                            Color32::from_rgb(248, 113, 113)
                        } else if display_reading.charging {
                            COLOR_TRANSP
                        } else {
                            COLOR_ANC
                        };
                        let bar_w = (ui.available_width() - 8.0).max(40.0);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(bar_w, 5.0), egui::Sense::hover());
                        ui.painter().rect_filled(
                            rect,
                            Rounding::same(2.5),
                            Color32::from_rgb(64, 76, 96),
                        );
                        let mut filled = rect;
                        filled.set_width(rect.width() * frac);
                        ui.painter()
                            .rect_filled(filled, Rounding::same(2.5), bar_color);
                    }
                }
                if let Some(sub) = sublabel {
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(sub)
                            .size(11.5)
                            .color(if connected && display_reading.charging {
                                COLOR_TRANSP
                            } else if !connected {
                                COLOR_DIM
                            } else {
                                COLOR_MUTED
                            }),
                    );
                }
            });
        });
    }

    fn mode_button(ui: &mut egui::Ui, label: &str, selected: bool, accent: Color32) -> bool {
        let fill = if selected {
            accent
        } else {
            Color32::from_rgb(44, 52, 68)
        };
        let stroke = if selected {
            Stroke::new(1.0_f32, Color32::from_rgb(226, 232, 240))
        } else {
            Stroke::new(1.0_f32, COLOR_BORDER)
        };
        let text_color = if selected { Color32::WHITE } else { COLOR_TEXT };

        let btn = egui::Button::new(RichText::new(label).size(13.5).strong().color(text_color))
            .fill(fill)
            .stroke(stroke)
            .rounding(Rounding::same(12.0))
            .min_size(Vec2::new(ui.available_width().max(64.0), 42.0));
        ui.add(btn).clicked()
    }

    fn render_battery_card(&self, ui: &mut egui::Ui, snapshot: &AppState, verbose: bool) {
        if verbose {
            Self::card_frame().show(ui, |ui| {
                self.card_title(ui, "Batería y colocación");
                ui.add_space(10.0);
                let l_sub = Self::battery_sublabel(snapshot, Some(EarbudSide::Left), true);
                let r_sub = Self::battery_sublabel(snapshot, Some(EarbudSide::Right), true);
                let c_sub = Self::battery_sublabel(snapshot, None, true);
                ui.columns(3, |cols| {
                    Self::render_battery_pill(
                        &mut cols[0],
                        "Izquierdo",
                        snapshot.battery.left,
                        snapshot.connected,
                        true,
                        l_sub,
                    );
                    Self::render_battery_pill(
                        &mut cols[1],
                        "Derecho",
                        snapshot.battery.right,
                        snapshot.connected,
                        true,
                        r_sub,
                    );
                    Self::render_battery_pill(
                        &mut cols[2],
                        "Estuche",
                        snapshot.battery.case,
                        snapshot.connected,
                        true,
                        c_sub,
                    );
                });
            });
        } else {
            let l_sub = Self::battery_sublabel(snapshot, Some(EarbudSide::Left), false);
            let r_sub = Self::battery_sublabel(snapshot, Some(EarbudSide::Right), false);
            let c_sub = Self::battery_sublabel(snapshot, None, false);
            ui.columns(3, |cols| {
                Self::render_battery_pill(
                    &mut cols[0],
                    "Izq.",
                    snapshot.battery.left,
                    snapshot.connected,
                    false,
                    l_sub,
                );
                Self::render_battery_pill(
                    &mut cols[1],
                    "Der.",
                    snapshot.battery.right,
                    snapshot.connected,
                    false,
                    r_sub,
                );
                Self::render_battery_pill(
                    &mut cols[2],
                    "Estuche",
                    snapshot.battery.case,
                    snapshot.connected,
                    false,
                    c_sub,
                );
            });
        }
    }

    fn render_noise_card(&mut self, ui: &mut egui::Ui, snapshot: &AppState, advanced: bool) {
        Self::card_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                self.card_title(
                    ui,
                    if advanced {
                        "Control de ruido avanzado"
                    } else {
                        "Control de ruido"
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(&self.config.hotkeys.rotate_mode)
                            .size(12.0)
                            .color(COLOR_MUTED),
                    );
                });
            });

            ui.add_space(10.0);

            let can_switch_mode =
                snapshot.connected || snapshot.channel_released || self.config.shared_multipoint_mode;
            let active_mode = if snapshot.connected && snapshot.noise_mode_known {
                Some(snapshot.noise_mode)
            } else if snapshot.channel_released {
                snapshot.last_known_noise_mode
            } else {
                None
            };

            ui.add_enabled_ui(can_switch_mode, |ui| {
                ui.columns(3, |cols| {
                    if Self::mode_button(
                        &mut cols[0],
                        "ANC",
                        active_mode == Some(NoiseMode::Anc),
                        COLOR_ANC,
                    ) {
                        self.send(AppCommand::SetNoiseMode(NoiseMode::Anc));
                    }
                    if Self::mode_button(
                        &mut cols[1],
                        "Off",
                        active_mode == Some(NoiseMode::Off),
                        COLOR_OFF,
                    ) {
                        self.send(AppCommand::SetNoiseMode(NoiseMode::Off));
                    }
                    if Self::mode_button(
                        &mut cols[2],
                        "Transp.",
                        active_mode == Some(NoiseMode::Transparency),
                        COLOR_TRANSP,
                    ) {
                        self.send(AppCommand::SetNoiseMode(NoiseMode::Transparency));
                    }
                });

                ui.add_space(10.0);

                let rotate_btn = egui::Button::new(
                    RichText::new("Rotar modo (ANC > Transp. > Off)")
                        .size(13.0)
                        .strong()
                        .color(COLOR_TEXT),
                )
                .fill(Color32::from_rgb(48, 57, 74))
                .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
                .rounding(Rounding::same(10.0))
                .min_size(Vec2::new(ui.available_width(), 36.0));
                if ui.add(rotate_btn).clicked() {
                    self.send(AppCommand::RotateNoiseMode);
                }
            });

            ui.add_enabled_ui(snapshot.connected, |ui| {
                // Contextual: ANC o Transparencia (solo cuando el canal está activo)
                match if snapshot.connected && snapshot.noise_mode_known {
                    Some(snapshot.noise_mode)
                } else {
                    None
                } {
                    Some(NoiseMode::Anc) => {
                        ui.add_space(10.0);
                        let mut adaptive = snapshot.adaptive_anc.unwrap_or(false);
                        if ui
                            .checkbox(&mut adaptive, "ANC adaptativo automático")
                            .changed()
                        {
                            self.send(AppCommand::SetAdaptiveAnc(adaptive));
                        }

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Intensidad de cancelación")
                                .size(12.5)
                                .color(COLOR_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for lvl in AncLevel::ALL {
                                if ui
                                    .selectable_label(snapshot.anc_level == lvl, lvl.label_es())
                                    .clicked()
                                {
                                    self.anc_slider_draft = None;
                                    self.send(AppCommand::SetAncLevel(lvl));
                                }
                            }
                        });

                        if advanced {
                            ui.add_space(8.0);
                            let mut draft = self.anc_slider_draft.unwrap_or(snapshot.anc_level_raw);
                            let slider_resp = ui.add(
                                egui::Slider::new(&mut draft, 0..=19)
                                    .text("Nivel (0-19)")
                                    .clamping(egui::SliderClamping::Always),
                            );
                            if slider_resp.dragged() {
                                self.anc_slider_draft = Some(draft);
                            }
                            if slider_resp.drag_stopped()
                                || (slider_resp.changed() && !slider_resp.dragged())
                            {
                                self.anc_slider_draft = None;
                                self.send(AppCommand::SetAncRawLevel(draft));
                            }
                            ui.label(
                                RichText::new("0 = más suave · 19 = máxima cancelación")
                                    .size(11.5)
                                    .color(COLOR_DIM),
                            );
                        }
                    }
                    Some(NoiseMode::Transparency) => {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Modo transparencia")
                                .size(12.5)
                                .color(COLOR_MUTED),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for lvl in TransparencyLevel::ALL {
                                if ui
                                    .selectable_label(
                                        snapshot.transparency_level == lvl,
                                        lvl.label_es(),
                                    )
                                    .clicked()
                                {
                                    self.send(AppCommand::SetTransparencyLevel(lvl));
                                }
                            }
                        });
                    }
                    Some(NoiseMode::Off) | None => {
                        if advanced && snapshot.connected && !snapshot.noise_mode_known {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Sincronizando modo actual con los audífonos...")
                                    .size(12.0)
                                    .color(COLOR_MUTED),
                            );
                        }
                    }
                }
            });
        });
    }

    fn render_find_earbuds_card(&self, ui: &mut egui::Ui, snapshot: &AppState) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Buscar audífonos");
            ui.add_space(4.0);
            ui.label(
                RichText::new("Quítate los audífonos antes de reproducir el tono.")
                    .size(12.0)
                    .color(COLOR_WARN_TEXT),
            );
            ui.add_space(10.0);

            ui.add_enabled_ui(snapshot.connected, |ui| {
                ui.columns(3, |cols| {
                    let l_active = snapshot.find_ringing == Some(FindTarget::Left);
                    if cols[0]
                        .add(
                            egui::Button::new(
                                RichText::new("Sonar Izq.")
                                    .color(Color32::WHITE)
                                    .size(13.0),
                            )
                            .fill(if l_active {
                                COLOR_ANC
                            } else {
                                Color32::from_rgb(44, 52, 68)
                            })
                            .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
                            .min_size(Vec2::new(cols[0].available_width(), 36.0)),
                        )
                        .clicked()
                    {
                        self.send(AppCommand::StartFindEarbuds(FindTarget::Left));
                    }

                    let r_active = snapshot.find_ringing == Some(FindTarget::Right);
                    if cols[1]
                        .add(
                            egui::Button::new(
                                RichText::new("Sonar Der.")
                                    .color(Color32::WHITE)
                                    .size(13.0),
                            )
                            .fill(if r_active {
                                COLOR_ANC
                            } else {
                                Color32::from_rgb(44, 52, 68)
                            })
                            .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
                            .min_size(Vec2::new(cols[1].available_width(), 36.0)),
                        )
                        .clicked()
                    {
                        self.send(AppCommand::StartFindEarbuds(FindTarget::Right));
                    }

                    let b_active = snapshot.find_ringing == Some(FindTarget::Both);
                    if cols[2]
                        .add(
                            egui::Button::new(
                                RichText::new("Ambos").color(Color32::WHITE).size(13.0),
                            )
                            .fill(if b_active {
                                COLOR_ANC
                            } else {
                                Color32::from_rgb(44, 52, 68)
                            })
                            .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
                            .min_size(Vec2::new(cols[2].available_width(), 36.0)),
                        )
                        .clicked()
                    {
                        self.send(AppCommand::StartFindEarbuds(FindTarget::Both));
                    }
                });

                ui.add_space(8.0);
                let stop_btn = egui::Button::new(
                    RichText::new("Detener tono")
                        .size(13.0)
                        .color(if snapshot.find_ringing.is_some() {
                            Color32::WHITE
                        } else {
                            COLOR_MUTED
                        }),
                )
                .fill(if snapshot.find_ringing.is_some() {
                    COLOR_DANGER
                } else {
                    Color32::from_rgb(44, 52, 68)
                })
                .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
                .min_size(Vec2::new(ui.available_width(), 34.0));
                if ui.add(stop_btn).clicked() {
                    self.send(AppCommand::StopFindEarbuds);
                }
            });
        });
    }

    fn render_eq_card(&self, ui: &mut egui::Ui, snapshot: &AppState) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Ecualizador y sonido");
            ui.add_space(8.0);

            ui.add_enabled_ui(snapshot.connected, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for preset in EqPreset::ALL {
                        let selected = snapshot.eq_preset == Some(preset);
                        let btn = egui::Button::new(
                            RichText::new(preset.label_es())
                                .size(13.0)
                                .color(if selected { Color32::WHITE } else { COLOR_TEXT }),
                        )
                        .fill(if selected {
                            COLOR_ANC
                        } else {
                            Color32::from_rgb(44, 52, 68)
                        })
                        .stroke(Stroke::new(1.0_f32, COLOR_BORDER))
                        .rounding(Rounding::same(10.0));
                        if ui.add(btn).clicked() {
                            self.send(AppCommand::SetEqPreset(preset));
                        }
                    }
                });

                ui.add_space(10.0);
                let mut adaptive_audio = snapshot.adaptive_audio.unwrap_or(false);
                if ui
                    .checkbox(&mut adaptive_audio, "Sonido adaptativo (0x0029)")
                    .changed()
                {
                    self.send(AppCommand::SetAdaptiveAudio(adaptive_audio));
                }
            });
        });
    }

    fn render_spatial_card(&self, ui: &mut egui::Ui, snapshot: &AppState) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Audio espacial y escenas");
            ui.add_space(8.0);

            ui.add_enabled_ui(snapshot.connected, |ui| {
                let mut spatial_on = snapshot.spatial.spatial_enabled.unwrap_or(false);
                let mut head_on = snapshot.spatial.head_tracking.unwrap_or(false);
                if ui.checkbox(&mut spatial_on, "Audio espacial").changed() {
                    self.send(AppCommand::SetSpatialAudio {
                        enabled: spatial_on,
                        head_tracking: spatial_on && head_on,
                    });
                }

                ui.add_enabled_ui(spatial_on, |ui| {
                    if ui
                        .checkbox(&mut head_on, "Seguimiento de cabeza")
                        .changed()
                    {
                        self.send(AppCommand::SetSpatialAudio {
                            enabled: spatial_on,
                            head_tracking: head_on,
                        });
                    }
                });

                ui.add_space(8.0);
                let mut scene_on = snapshot.spatial.scene_enabled.unwrap_or(false);
                let active_scene = snapshot.spatial.scene.unwrap_or(SoundScene::Music);
                if ui
                    .checkbox(&mut scene_on, "Renderizado por escena")
                    .changed()
                {
                    self.send(AppCommand::SetSoundScene {
                        enabled: scene_on,
                        scene: active_scene,
                    });
                }

                ui.add_space(4.0);
                ui.add_enabled_ui(scene_on, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for sc in SoundScene::ALL {
                            let selected = snapshot.spatial.scene == Some(sc);
                            if ui.selectable_label(selected, sc.label_es()).clicked() {
                                self.send(AppCommand::SetSoundScene {
                                    enabled: true,
                                    scene: sc,
                                });
                            }
                        }
                    });
                });
            });
        });
    }

    fn render_connectivity_card(&self, ui: &mut egui::Ui, snapshot: &AppState) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Conectividad y llamadas");
            ui.add_space(8.0);

            ui.add_enabled_ui(snapshot.connected, |ui| {
                let mut wear = snapshot.wear_detection.unwrap_or(false);
                if ui.checkbox(&mut wear, "Detección de uso (in-ear)").changed() {
                    self.send(AppCommand::SetWearDetection(wear));
                }
                let mut dual = snapshot.dual_connection.unwrap_or(false);
                if ui.checkbox(&mut dual, "Conexión dual").changed() {
                    self.send(AppCommand::SetDualConnection(dual));
                }
                let mut auto_ans = snapshot.auto_answer.unwrap_or(false);
                if ui
                    .checkbox(&mut auto_ans, "Responder llamadas automáticamente")
                    .changed()
                {
                    self.send(AppCommand::SetAutoAnswer(auto_ans));
                }
                let mut low_lat = snapshot.low_latency.unwrap_or(false);
                if ui
                    .checkbox(&mut low_lat, "Baja latencia (modo juego)")
                    .changed()
                {
                    self.send(AppCommand::SetLowLatency(low_lat));
                }
            });
        });
    }

    fn render_gestures_card(&self, ui: &mut egui::Ui, snapshot: &AppState) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Gestos táctiles");
            ui.add_space(8.0);

            ui.add_enabled_ui(snapshot.connected, |ui| {
                Grid::new("gestures_grid")
                    .num_columns(3)
                    .spacing([8.0, 7.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Gesto").size(12.5).strong().color(COLOR_MUTED));
                        ui.label(
                            RichText::new("Izquierdo")
                                .size(12.5)
                                .strong()
                                .color(COLOR_MUTED),
                        );
                        ui.label(
                            RichText::new("Derecho")
                                .size(12.5)
                                .strong()
                                .color(COLOR_MUTED),
                        );
                        ui.end_row();

                        for gt in GestureType::ALL {
                            ui.label(RichText::new(gt.label_es()).size(13.0).color(COLOR_TEXT));
                            let allowed = GestureAction::allowed_for(gt);

                            let left_cur = snapshot.gestures.get(gt, EarbudSide::Left);
                            let left_text = left_cur.map(|a| a.label_es()).unwrap_or("Sin leer");
                            egui::ComboBox::from_id_salt(("gesture_l", gt as u8))
                                .width(126.0)
                                .selected_text(left_text)
                                .show_ui(ui, |ui| {
                                    for &act in allowed {
                                        if ui
                                            .selectable_label(left_cur == Some(act), act.label_es())
                                            .clicked()
                                        {
                                            self.send(AppCommand::SetGesture {
                                                gesture: gt,
                                                side: EarbudSide::Left,
                                                action: act,
                                            });
                                        }
                                    }
                                });

                            let right_cur = snapshot.gestures.get(gt, EarbudSide::Right);
                            let right_text = right_cur.map(|a| a.label_es()).unwrap_or("Sin leer");
                            egui::ComboBox::from_id_salt(("gesture_r", gt as u8))
                                .width(126.0)
                                .selected_text(right_text)
                                .show_ui(ui, |ui| {
                                    for &act in allowed {
                                        if ui
                                            .selectable_label(right_cur == Some(act), act.label_es())
                                            .clicked()
                                        {
                                            self.send(AppCommand::SetGesture {
                                                gesture: gt,
                                                side: EarbudSide::Right,
                                                action: act,
                                            });
                                        }
                                    }
                                });
                            ui.end_row();
                        }
                    });

                ui.add_space(10.0);
                ui.label(
                    RichText::new("Ciclo al mantener pulsado")
                        .size(12.5)
                        .strong()
                        .color(COLOR_MUTED),
                );
                ui.add_space(4.0);
                Grid::new("cycle_grid")
                    .num_columns(2)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Izquierdo:").size(13.0).color(COLOR_TEXT));
                        let cl_text = snapshot
                            .noise_cycle_left
                            .map(|c| c.label_es())
                            .unwrap_or("Sin leer");
                        egui::ComboBox::from_id_salt("cycle_left")
                            .width(195.0)
                            .selected_text(cl_text)
                            .show_ui(ui, |ui| {
                                for c in NoiseCycle::ALL {
                                    if ui
                                        .selectable_label(
                                            snapshot.noise_cycle_left == Some(c),
                                            c.label_es(),
                                        )
                                        .clicked()
                                    {
                                        self.send(AppCommand::SetNoiseCycle {
                                            side: EarbudSide::Left,
                                            cycle: c,
                                        });
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label(RichText::new("Derecho:").size(13.0).color(COLOR_TEXT));
                        let cr_text = snapshot
                            .noise_cycle_right
                            .map(|c| c.label_es())
                            .unwrap_or("Sin leer");
                        egui::ComboBox::from_id_salt("cycle_right")
                            .width(195.0)
                            .selected_text(cr_text)
                            .show_ui(ui, |ui| {
                                for c in NoiseCycle::ALL {
                                    if ui
                                        .selectable_label(
                                            snapshot.noise_cycle_right == Some(c),
                                            c.label_es(),
                                        )
                                        .clicked()
                                    {
                                        self.send(AppCommand::SetNoiseCycle {
                                            side: EarbudSide::Right,
                                            cycle: c,
                                        });
                                    }
                                }
                            });
                        ui.end_row();
                    });
            });
        });
    }

    fn render_preferences_card(&mut self, ui: &mut egui::Ui) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Atajos globales y preferencias");
            ui.add_space(8.0);

            Grid::new("hotkeys_grid")
                .num_columns(2)
                .spacing([8.0, 7.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Rotar modo:").color(COLOR_TEXT));
                    ui.text_edit_singleline(&mut self.config.hotkeys.rotate_mode);
                    ui.end_row();

                    ui.label(RichText::new("Solo ANC:").color(COLOR_TEXT));
                    ui.text_edit_singleline(&mut self.config.hotkeys.set_anc);
                    ui.end_row();

                    ui.label(RichText::new("Solo Transp.:").color(COLOR_TEXT));
                    ui.text_edit_singleline(&mut self.config.hotkeys.set_transparency);
                    ui.end_row();

                    ui.label(RichText::new("Solo Off:").color(COLOR_TEXT));
                    ui.text_edit_singleline(&mut self.config.hotkeys.set_off);
                    ui.end_row();
                });

            ui.add_space(8.0);
            ui.checkbox(
                &mut self.config.show_notifications,
                "Notificaciones al cambiar modo",
            );
            ui.checkbox(
                &mut self.config.low_battery_alerts,
                "Alertas de batería baja (<= 20%)",
            );
            ui.checkbox(
                &mut self.config.start_with_windows,
                "Iniciar con Windows",
            );
            ui.checkbox(
                &mut self.config.start_minimized,
                "Iniciar minimizado en la bandeja",
            );
            ui.checkbox(
                &mut self.config.rotate_on_tray_click,
                "Clic izquierdo en bandeja rota el modo",
            );
            ui.checkbox(
                &mut self.config.minimize_to_tray,
                "Minimizar a la bandeja al cerrar",
            );
            ui.checkbox(
                &mut self.config.shared_multipoint_mode,
                "Modo compartido multipunto (liberar canal tras 20 s sin uso)",
            );
            ui.label(
                RichText::new(
                    "Evita bloquear la app Xiaomi Earbuds en el teléfono; se reconecta al pulsar un control o atajo.",
                )
                .size(11.5)
                .color(COLOR_DIM),
            );

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Guardar configuración").clicked() {
                    self.save_preferences();
                }
                if let Some((ref msg, is_err, when)) = self.settings_feedback {
                    if when.elapsed() < Duration::from_secs(4) {
                        ui.label(
                            RichText::new(msg).size(12.5).color(if is_err {
                                Color32::from_rgb(252, 129, 129)
                            } else {
                                COLOR_TRANSP
                            }),
                        );
                    }
                }
            });
        });
    }

    fn render_diagnostics_card(&mut self, ui: &mut egui::Ui, snapshot: &AppState) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Detalles técnicos y diagnóstico");
            ui.add_space(8.0);

            let fw = snapshot.firmware.as_deref().unwrap_or("--");
            let hw = snapshot.hardware_id.as_deref().unwrap_or("--");
            let tx = snapshot.last_tx_hex.as_deref().unwrap_or("--");
            let rx = snapshot.last_rx_hex.as_deref().unwrap_or("--");

            Grid::new("diag_grid")
                .num_columns(2)
                .spacing([10.0, 5.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Modelo:").color(COLOR_MUTED).size(12.5));
                    ui.label(
                        RichText::new(format!("{} · M2430E1", snapshot.device_name))
                            .color(COLOR_TEXT)
                            .size(12.5),
                    );
                    ui.end_row();

                    ui.label(RichText::new("Firmware:").color(COLOR_MUTED).size(12.5));
                    ui.label(RichText::new(fw).color(COLOR_TEXT).size(12.5));
                    ui.end_row();

                    ui.label(RichText::new("Hardware:").color(COLOR_MUTED).size(12.5));
                    ui.label(RichText::new(hw).color(COLOR_TEXT).size(12.5));
                    ui.end_row();

                    ui.label(RichText::new("Transporte:").color(COLOR_MUTED).size(12.5));
                    ui.label(
                        RichText::new(&snapshot.transport_label)
                            .color(COLOR_TEXT)
                            .size(12.5),
                    );
                    ui.end_row();

                    if snapshot.channel_busy {
                        ui.label(RichText::new("Canal:").color(COLOR_MUTED).size(12.5));
                        ui.label(
                            RichText::new(
                                snapshot
                                    .channel_busy_detail
                                    .as_deref()
                                    .unwrap_or("Ocupado por otro dispositivo"),
                            )
                            .color(COLOR_WARN_TEXT)
                            .size(12.5),
                        );
                        ui.end_row();
                    }
                });

            ui.add_space(8.0);
            ui.label(
                RichText::new("Última trama TX:")
                    .color(COLOR_MUTED)
                    .size(12.0),
            );
            ui.label(
                RichText::new(tx)
                    .monospace()
                    .size(11.5)
                    .color(Color32::from_rgb(226, 232, 240)),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Última trama RX:")
                    .color(COLOR_MUTED)
                    .size(12.0),
            );
            ui.label(
                RichText::new(rx)
                    .monospace()
                    .size(11.5)
                    .color(Color32::from_rgb(226, 232, 240)),
            );

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Copiar diagnóstico").clicked() {
                    let report = format!(
                        "MiBuds Control v0.3.3\nDispositivo: {} (M2430E1)\nConectado: {}\nCanal ocupado: {} ({})\nCanal liberado: {}\nEstado: {}\nFirmware: {}\nHardware: {}\nTransporte: {}\nBatería: I={} D={} E={}\nModo: {:?} (known={})\nANC raw: {}\nTX: {}\nRX: {}\n",
                        snapshot.device_name,
                        snapshot.connected,
                        snapshot.channel_busy,
                        snapshot.channel_busy_detail.as_deref().unwrap_or("--"),
                        snapshot.channel_released,
                        snapshot.status_message,
                        fw,
                        hw,
                        snapshot.transport_label,
                        snapshot.battery.left.display(),
                        snapshot.battery.right.display(),
                        snapshot.battery.case.display(),
                        snapshot.noise_mode,
                        snapshot.noise_mode_known,
                        snapshot.anc_level_raw,
                        tx,
                        rx
                    );
                    ui.output_mut(|o| o.copied_text = report);
                    self.diag_copied_at = Some(Instant::now());
                }
                if let Some(t) = self.diag_copied_at {
                    if t.elapsed() < Duration::from_secs(3) {
                        ui.label(RichText::new("Copiado").size(12.5).color(COLOR_TRANSP));
                    }
                }
            });
        });
    }

    fn render_compact_quick_card(&self, ui: &mut egui::Ui, snapshot: &AppState) {
        Self::card_frame().show(ui, |ui| {
            self.card_title(ui, "Ajustes rápidos");
            ui.add_space(8.0);

            ui.add_enabled_ui(snapshot.connected, |ui| {
                let mut wear = snapshot.wear_detection.unwrap_or(false);
                if ui.checkbox(&mut wear, "Detección de uso (in-ear)").changed() {
                    self.send(AppCommand::SetWearDetection(wear));
                }

                let mut low_lat = snapshot.low_latency.unwrap_or(false);
                if ui
                    .checkbox(&mut low_lat, "Baja latencia (modo juego)")
                    .changed()
                {
                    self.send(AppCommand::SetLowLatency(low_lat));
                }

                let mut dual = snapshot.dual_connection.unwrap_or(false);
                if ui.checkbox(&mut dual, "Conexión dual").changed() {
                    self.send(AppCommand::SetDualConnection(dual));
                }

                let mut spatial_on = snapshot.spatial.spatial_enabled.unwrap_or(false);
                let head_on = snapshot.spatial.head_tracking.unwrap_or(false);
                if ui.checkbox(&mut spatial_on, "Audio espacial").changed() {
                    self.send(AppCommand::SetSpatialAudio {
                        enabled: spatial_on,
                        head_tracking: spatial_on && head_on,
                    });
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Ecualizador:").color(COLOR_TEXT));
                    let current_eq = snapshot.eq_preset.unwrap_or(EqPreset::Standard);
                    let label = if snapshot.connected && snapshot.eq_preset.is_some() {
                        current_eq.label_es()
                    } else if snapshot.connected {
                        "Sin leer"
                    } else {
                        "--"
                    };
                    egui::ComboBox::from_id_salt("eq_preset_compact")
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            for p in EqPreset::ALL {
                                if ui
                                    .selectable_label(snapshot.eq_preset == Some(p), p.label_es())
                                    .clicked()
                                {
                                    self.send(AppCommand::SetEqPreset(p));
                                }
                            }
                        });
                });
            });
        });
    }

    fn render_compact(&mut self, ui: &mut egui::Ui, snapshot: &AppState) {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Cabecera minimalista
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::new(&self.app_icon_tex)
                            .fit_to_exact_size(Vec2::splat(24.0)),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(&snapshot.device_name)
                            .font(FontId::proportional(19.0))
                            .strong()
                            .color(Color32::WHITE),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                        if ui
                            .button(if self.show_settings { "Listo" } else { "Ajustes" })
                            .clicked()
                        {
                            self.show_settings = !self.show_settings;
                        }
                        if snapshot.connected {
                            if ui
                                .button("Liberar")
                                .on_hover_text(
                                    "Libera el canal de control para usarlo en el teléfono sin desconectar el audio",
                                )
                                .clicked()
                            {
                                self.send(AppCommand::ReleaseChannel { auto: false });
                            }
                            if ui.button("Act.").on_hover_text("Actualizar todo").clicked() {
                                self.send(AppCommand::RefreshAll);
                            }
                        } else if ui.button("Conectar").clicked() {
                            self.send(AppCommand::Connect);
                        }
                    });
                });

                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    let dot_color = if snapshot.connected {
                        COLOR_TRANSP
                    } else if snapshot.channel_released {
                        Color32::from_rgb(96, 165, 250)
                    } else if snapshot.channel_busy {
                        COLOR_WARN_TEXT
                    } else {
                        COLOR_DIM
                    };
                    let (dot, _) =
                        ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, dot_color);
                    ui.label(
                        RichText::new(&snapshot.status_message)
                            .size(12.5)
                            .color(COLOR_MUTED),
                    );
                });

                if !snapshot.connected {
                    ui.add_space(8.0);
                    Self::render_status_banner(ui, snapshot);
                }

                ui.add_space(12.0);
                self.render_battery_card(ui, snapshot, false);

                ui.add_space(14.0);
                self.render_noise_card(ui, snapshot, false);

                ui.add_space(12.0);
                if !self.show_settings {
                    self.render_compact_quick_card(ui, snapshot);
                } else {
                    self.render_preferences_card(ui);
                }

                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(format!("Transporte: {}", snapshot.transport_label))
                            .size(11.5)
                            .color(COLOR_MUTED),
                    );
                    ui.label(
                        RichText::new(
                            "Maximiza la ventana para ver gestos, audio espacial, buscar audífonos y diagnóstico",
                        )
                        .size(11.5)
                        .color(COLOR_DIM),
                    );
                });
            });
    }

    fn render_expanded(&mut self, ui: &mut egui::Ui, snapshot: &AppState, width: f32) {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Cabecera expandida con chips de metadatos
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Image::new(&self.app_icon_tex)
                            .fit_to_exact_size(Vec2::splat(30.0)),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&snapshot.device_name)
                            .font(FontId::proportional(24.0))
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if snapshot.connected {
                            if ui.button("Desconectar").clicked() {
                                self.send(AppCommand::Disconnect);
                            }
                            if ui
                                .button("Liberar canal")
                                .on_hover_text(
                                    "Libera el canal de control para el teléfono sin desconectar el audio multipunto",
                                )
                                .clicked()
                            {
                                self.send(AppCommand::ReleaseChannel { auto: false });
                            }
                            if ui.button("Actualizar").clicked() {
                                self.send(AppCommand::RefreshAll);
                            }
                        } else if ui.button("Conectar").clicked() {
                            self.send(AppCommand::Connect);
                        }
                    });
                });

                ui.add_space(5.0);
                ui.horizontal_wrapped(|ui| {
                    let dot_color = if snapshot.connected {
                        COLOR_TRANSP
                    } else if snapshot.channel_released {
                        Color32::from_rgb(96, 165, 250)
                    } else if snapshot.channel_busy {
                        COLOR_WARN_TEXT
                    } else {
                        COLOR_DIM
                    };
                    let (dot, _) =
                        ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, dot_color);
                    ui.label(
                        RichText::new(&snapshot.status_message)
                            .size(13.5)
                            .color(COLOR_TEXT),
                    );
                    Self::meta_chip(ui, "M2430E1", COLOR_MUTED);
                    if let Some(ref fw) = snapshot.firmware {
                        Self::meta_chip(ui, &format!("FW {fw}"), COLOR_TRANSP);
                    }
                    if let Some(ref hw) = snapshot.hardware_id {
                        Self::meta_chip(ui, hw, COLOR_MUTED);
                    }
                    Self::meta_chip(ui, &snapshot.transport_label, COLOR_MUTED);
                });

                if !snapshot.connected {
                    ui.add_space(10.0);
                    Self::render_status_banner(ui, snapshot);
                }

                ui.add_space(14.0);

                if width >= 1040.0 {
                    ui.columns(3, |cols| {
                        cols[0].set_min_width(280.0);
                        self.render_battery_card(&mut cols[0], snapshot, true);
                        cols[0].add_space(12.0);
                        self.render_noise_card(&mut cols[0], snapshot, true);
                        cols[0].add_space(12.0);
                        self.render_find_earbuds_card(&mut cols[0], snapshot);

                        self.render_eq_card(&mut cols[1], snapshot);
                        cols[1].add_space(12.0);
                        self.render_spatial_card(&mut cols[1], snapshot);
                        cols[1].add_space(12.0);
                        self.render_connectivity_card(&mut cols[1], snapshot);

                        self.render_gestures_card(&mut cols[2], snapshot);
                        cols[2].add_space(12.0);
                        self.render_preferences_card(&mut cols[2]);
                        cols[2].add_space(12.0);
                        self.render_diagnostics_card(&mut cols[2], snapshot);
                    });
                } else {
                    ui.columns(2, |cols| {
                        self.render_battery_card(&mut cols[0], snapshot, true);
                        cols[0].add_space(12.0);
                        self.render_noise_card(&mut cols[0], snapshot, true);
                        cols[0].add_space(12.0);
                        self.render_find_earbuds_card(&mut cols[0], snapshot);
                        cols[0].add_space(12.0);
                        self.render_diagnostics_card(&mut cols[0], snapshot);

                        self.render_eq_card(&mut cols[1], snapshot);
                        cols[1].add_space(12.0);
                        self.render_spatial_card(&mut cols[1], snapshot);
                        cols[1].add_space(12.0);
                        self.render_connectivity_card(&mut cols[1], snapshot);
                        cols[1].add_space(12.0);
                        self.render_gestures_card(&mut cols[1], snapshot);
                        cols[1].add_space(12.0);
                        self.render_preferences_card(&mut cols[1]);
                    });
                }
            });
    }
}

impl eframe::App for MiBudsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_close_to_tray(ctx);
        self.poll_background_events(ctx);
        ctx.request_repaint_after(Duration::from_millis(120));

        let snapshot = self.state.lock().unwrap().clone();
        let width = ctx.available_rect().width();
        let expanded = width >= 680.0;
        self.is_expanded = expanded;
        self.apply_responsive_text_styles(ctx, expanded);

        egui::CentralPanel::default()
            .frame(
                EguiFrame::default()
                    .fill(COLOR_BG)
                    .inner_margin(Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                if expanded {
                    self.render_expanded(ui, &snapshot, width);
                } else {
                    self.render_compact(ui, &snapshot);
                }
            });
    }
}
