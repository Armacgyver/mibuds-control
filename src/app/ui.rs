//! Interfaz minimalista estilo Xiaomi Earbuds en `eframe` / `egui`.

use std::time::Duration;

use eframe::egui::{
    self, Align, Color32, FontId, Frame as EguiFrame, Layout, Margin, RichText, Rounding, Stroke,
    Vec2,
};
use tokio::sync::mpsc;

use crate::app::config::AppConfig;
use crate::app::hotkeys::platform::HotkeyManager;
use crate::app::hotkeys::HotkeyAction;
use crate::app::state::{AppCommand, SharedState};
use crate::app::tray::platform::SystemTray;
use crate::app::tray::{notify_mode_change, TrayAction};
use crate::protocol::commands::{
    AncLevel, BatteryReading, BatteryStatus, EqPreset, NoiseMode, TransparencyLevel,
};

// Paleta inspirada en Xiaomi Earbuds (limpia, suave, alto contraste)
const COLOR_ANC: Color32 = Color32::from_rgb(22, 119, 255); // Azul Xiaomi
const COLOR_TRANSP: Color32 = Color32::from_rgb(16, 185, 129); // Verde menta
const COLOR_OFF: Color32 = Color32::from_rgb(100, 116, 139); // Gris pizarra

pub struct MiBudsApp {
    state: SharedState,
    config: AppConfig,
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
    tray: Option<SystemTray>,
    hotkeys: Option<HotkeyManager>,
    show_settings: bool,
    last_tray_signature: (NoiseMode, bool, bool, BatteryStatus),
}

impl MiBudsApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        state: SharedState,
        config: AppConfig,
        cmd_tx: mpsc::UnboundedSender<AppCommand>,
    ) -> Self {
        Self::apply_minimal_style(&cc.egui_ctx);

        let (initial_mode, initial_known, initial_connected, initial_battery) = {
            let st = state.lock().unwrap();
            (st.noise_mode, st.noise_mode_known, st.connected, st.battery)
        };

        let tray = SystemTray::new(initial_mode, initial_connected && initial_known).ok();
        let hotkeys = HotkeyManager::new(&config.hotkeys).ok();

        Self {
            state,
            config,
            cmd_tx,
            tray,
            hotkeys,
            show_settings: false,
            last_tray_signature: (
                initial_mode,
                initial_known,
                initial_connected,
                initial_battery,
            ),
        }
    }

    fn apply_minimal_style(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(18, 20, 25);
        visuals.window_fill = Color32::from_rgb(24, 27, 34);
        visuals.widgets.noninteractive.rounding = Rounding::same(12.0);
        visuals.widgets.inactive.rounding = Rounding::same(10.0);
        visuals.widgets.hovered.rounding = Rounding::same(10.0);
        visuals.widgets.active.rounding = Rounding::same(10.0);
        ctx.set_visuals(visuals);
    }

    fn card_frame() -> EguiFrame {
        EguiFrame::default()
            .fill(Color32::from_rgb(27, 31, 39))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 48, 60)))
            .rounding(Rounding::same(16.0))
            .inner_margin(Margin::same(14.0))
    }

    fn send(&self, cmd: AppCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        if let Some(ref hk) = self.hotkeys {
            if let Some(action) = hk.poll_action() {
                let notify_mode = match action {
                    HotkeyAction::RotateMode => {
                        self.send(AppCommand::RotateNoiseMode);
                        let st = self.state.lock().unwrap();
                        Some(if st.noise_mode_known {
                            st.noise_mode.next_in_rotation()
                        } else {
                            NoiseMode::Anc
                        })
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

        if let Some(ref tray) = self.tray {
            if let Some(action) = tray.poll_action() {
                match action {
                    TrayAction::RotateMode => self.send(AppCommand::RotateNoiseMode),
                    TrayAction::SetAnc => self.send(AppCommand::SetNoiseMode(NoiseMode::Anc)),
                    TrayAction::SetTransparency => {
                        self.send(AppCommand::SetNoiseMode(NoiseMode::Transparency))
                    }
                    TrayAction::SetOff => self.send(AppCommand::SetNoiseMode(NoiseMode::Off)),
                    TrayAction::ShowWindow => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    TrayAction::Quit => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }

            let st = self.state.lock().unwrap();
            let sig = (st.noise_mode, st.noise_mode_known, st.connected, st.battery);
            if sig != self.last_tray_signature {
                let mode_label = if st.noise_mode_known {
                    st.noise_mode.label_es()
                } else {
                    "Sincronizando"
                };
                let tooltip = format!(
                    "{} · {} (I: {} D: {})",
                    st.device_name,
                    mode_label,
                    st.battery.left.display(),
                    st.battery.right.display()
                );
                let icon_connected = st.connected && st.noise_mode_known;
                tray.update_status(st.noise_mode, icon_connected, &tooltip);
                self.last_tray_signature = sig;
            }
        }
    }

    fn render_battery_pill(
        ui: &mut egui::Ui,
        label: &str,
        reading: BatteryReading,
        sublabel: Option<&str>,
    ) {
        let frame = EguiFrame::default()
            .fill(Color32::from_rgb(34, 39, 49))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::symmetric(8.0, 8.0));
        frame.show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(label)
                        .size(11.0)
                        .color(Color32::from_rgb(156, 163, 175)),
                );
                ui.add_space(2.0);
                let pct_color = match reading.percent {
                    Some(p) if p <= 20 => Color32::from_rgb(248, 113, 113),
                    Some(_) => Color32::WHITE,
                    None => Color32::from_rgb(107, 114, 128),
                };
                ui.label(
                    RichText::new(reading.display())
                        .size(15.0)
                        .strong()
                        .color(pct_color),
                );
                if let Some(p) = reading.percent {
                    ui.add_space(4.0);
                    let frac = (p as f32 / 100.0).clamp(0.0, 1.0);
                    let bar_color = if p <= 20 {
                        Color32::from_rgb(248, 113, 113)
                    } else if reading.charging {
                        COLOR_TRANSP
                    } else {
                        COLOR_ANC
                    };
                    let bar_w = (ui.available_width() - 8.0).max(40.0);
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(bar_w, 4.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, Rounding::same(2.0), Color32::from_rgb(55, 65, 81));
                    let mut filled = rect;
                    filled.set_width(rect.width() * frac);
                    ui.painter()
                        .rect_filled(filled, Rounding::same(2.0), bar_color);
                }
                if let Some(sub) = sublabel {
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(sub)
                            .size(9.5)
                            .color(if reading.charging {
                                COLOR_TRANSP
                            } else {
                                Color32::from_rgb(148, 163, 184)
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
            Color32::from_rgb(38, 43, 54)
        };
        let text_color = if selected {
            Color32::WHITE
        } else {
            Color32::from_rgb(209, 213, 219)
        };

        let btn = egui::Button::new(RichText::new(label).size(13.0).strong().color(text_color))
            .fill(fill)
            .rounding(Rounding::same(12.0))
            .min_size(Vec2::new(ui.available_width().max(64.0), 42.0));
        ui.add(btn).clicked()
    }
}

impl eframe::App for MiBudsApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events(ctx);
        ctx.request_repaint_after(Duration::from_millis(120));

        let snapshot = self.state.lock().unwrap().clone();

        egui::CentralPanel::default()
            .frame(
                EguiFrame::default()
                    .fill(Color32::from_rgb(18, 20, 25))
                    .inner_margin(Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                // ── Cabecera minimalista ────────────────────────────────────
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&snapshot.device_name)
                            .font(FontId::proportional(19.0))
                            .strong()
                            .color(Color32::WHITE),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(if self.show_settings { "Listo" } else { "Ajustes" })
                            .clicked()
                        {
                            self.show_settings = !self.show_settings;
                        }
                        if snapshot.connected {
                            if ui.button("Act.").on_hover_text("Actualizar").clicked() {
                                self.send(AppCommand::RefreshInfo);
                            }
                        } else if ui.button("Conectar").clicked() {
                            self.send(AppCommand::Connect);
                        }
                    });
                });

                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    let dot_color = if snapshot.connected {
                        COLOR_TRANSP
                    } else {
                        Color32::from_rgb(148, 163, 184)
                    };
                    let (dot, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, dot_color);
                    ui.label(
                        RichText::new(&snapshot.status_message)
                            .size(12.0)
                            .color(Color32::from_rgb(156, 163, 175)),
                    );
                });

                ui.add_space(12.0);

                // ── Batería (Izq · Der · Estuche) ───────────────────────────
                let left_sub = if snapshot.battery.left.charging {
                    Some("Cargando")
                } else {
                    snapshot.wear_state.map(|w| if w.left_in_ear { "En oído" } else { "Fuera" })
                };
                let right_sub = if snapshot.battery.right.charging {
                    Some("Cargando")
                } else {
                    snapshot.wear_state.map(|w| if w.right_in_ear { "En oído" } else { "Fuera" })
                };
                let case_sub = if snapshot.battery.case.charging {
                    Some("Cargando")
                } else {
                    None
                };
                ui.columns(3, |cols| {
                    Self::render_battery_pill(&mut cols[0], "Izq.", snapshot.battery.left, left_sub);
                    Self::render_battery_pill(&mut cols[1], "Der.", snapshot.battery.right, right_sub);
                    Self::render_battery_pill(&mut cols[2], "Estuche", snapshot.battery.case, case_sub);
                });

                ui.add_space(14.0);

                // ── Tarjeta protagonista: Control de ruido ──────────────────
                Self::card_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Control de ruido")
                                .size(14.0)
                                .strong()
                                .color(Color32::WHITE),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(&self.config.hotkeys.rotate_mode)
                                    .size(11.0)
                                    .color(Color32::from_rgb(148, 163, 184)),
                            );
                        });
                    });

                    ui.add_space(10.0);

                    let active_mode = if snapshot.noise_mode_known {
                        Some(snapshot.noise_mode)
                    } else {
                        None
                    };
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
                            .size(12.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(45, 52, 66))
                    .rounding(Rounding::same(10.0))
                    .min_size(Vec2::new(ui.available_width(), 34.0));
                    if ui.add(rotate_btn).clicked() {
                        self.send(AppCommand::RotateNoiseMode);
                    }

                    // Sub-opciones contextuales (igual que en Xiaomi Earbuds)
                    match active_mode {
                        Some(NoiseMode::Anc) => {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Intensidad de cancelación")
                                    .size(11.5)
                                    .color(Color32::from_rgb(156, 163, 175)),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for lvl in [
                                    AncLevel::Adaptive,
                                    AncLevel::Light,
                                    AncLevel::Balanced,
                                    AncLevel::Deep,
                                ] {
                                    if ui
                                        .selectable_label(snapshot.anc_level == lvl, lvl.label_es())
                                        .clicked()
                                    {
                                        self.send(AppCommand::SetAncLevel(lvl));
                                    }
                                }
                            });
                        }
                        Some(NoiseMode::Transparency) => {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Modo transparencia")
                                    .size(11.5)
                                    .color(Color32::from_rgb(156, 163, 175)),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                for lvl in [
                                    TransparencyLevel::Normal,
                                    TransparencyLevel::EnhancedVoices,
                                ] {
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
                        Some(NoiseMode::Off) | None => {}
                    }
                });

                ui.add_space(12.0);

                // ── Funciones rápidas o Ajustes de atajos ───────────────────
                if !self.show_settings {
                    Self::card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new("Ajustes rápidos")
                                .size(14.0)
                                .strong()
                                .color(Color32::WHITE),
                        );
                        ui.add_space(8.0);

                        let mut wear = snapshot.wear_detection;
                        if ui.checkbox(&mut wear, "Detección de uso (in-ear)").changed() {
                            self.send(AppCommand::SetWearDetection(wear));
                        }

                        let mut low_lat = snapshot.low_latency;
                        if ui.checkbox(&mut low_lat, "Baja latencia (modo juego)").changed() {
                            self.send(AppCommand::SetLowLatency(low_lat));
                        }

                        let mut dual = snapshot.dual_connection;
                        if ui.checkbox(&mut dual, "Conexión dual").changed() {
                            self.send(AppCommand::SetDualConnection(dual));
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Ecualizador:");
                            let mut current_eq = snapshot.eq_preset;
                            egui::ComboBox::from_id_salt("eq_preset")
                                .selected_text(current_eq.label_es())
                                .show_ui(ui, |ui| {
                                    for p in EqPreset::ALL {
                                        if ui
                                            .selectable_value(&mut current_eq, p, p.label_es())
                                            .clicked()
                                        {
                                            self.send(AppCommand::SetEqPreset(p));
                                        }
                                    }
                                });
                        });
                    });
                } else {
                    Self::card_frame().show(ui, |ui| {
                        ui.label(
                            RichText::new("Atajos globales y preferencias")
                                .size(14.0)
                                .strong()
                                .color(Color32::WHITE),
                        );
                        ui.add_space(8.0);

                        ui.horizontal(|ui| {
                            ui.label("Rotar modo:");
                            ui.text_edit_singleline(&mut self.config.hotkeys.rotate_mode);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Solo ANC:");
                            ui.text_edit_singleline(&mut self.config.hotkeys.set_anc);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Solo Transp.:");
                            ui.text_edit_singleline(&mut self.config.hotkeys.set_transparency);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Solo Off:");
                            ui.text_edit_singleline(&mut self.config.hotkeys.set_off);
                        });

                        ui.add_space(6.0);
                        ui.checkbox(
                            &mut self.config.show_notifications,
                            "Notificaciones al cambiar modo",
                        );
                        ui.checkbox(
                            &mut self.config.start_with_windows,
                            "Iniciar con Windows",
                        );

                        ui.add_space(8.0);
                        if ui.button("Guardar configuración").clicked() {
                            let _ = self.config.save();
                            self.hotkeys = HotkeyManager::new(&self.config.hotkeys).ok();
                        }
                    });
                }

                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(format!("Transporte: {}", snapshot.transport_label))
                            .size(10.5)
                            .color(Color32::from_rgb(100, 116, 139)),
                    );
                });
            });
    }
}
