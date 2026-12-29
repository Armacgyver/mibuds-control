//! Icono dinámico en la bandeja del sistema (Windows vía `tray-icon` + `muda`).

use crate::protocol::commands::NoiseMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    RotateMode,
    SetAnc,
    SetTransparency,
    SetOff,
    Connect,
    ShowWindow,
    TrayLeftClick,
    Quit,
}

/// Genera un icono circular minimalista de 32x32 RGBA según el modo activo:
/// - ANC: azul Xiaomi (`#1677FF`)
/// - Transparencia: verde menta (`#10B981`)
/// - Desactivado / desconectado: gris neutro (`#6B7280` / `#64748B`)
pub fn generate_mode_icon_rgba(mode: NoiseMode, connected: bool) -> (Vec<u8>, u32, u32) {
    const SIZE: u32 = 32;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];

    let (r, g, b) = if !connected {
        (100, 116, 139)
    } else {
        match mode {
            NoiseMode::Anc => (22, 119, 255),
            NoiseMode::Transparency => (16, 185, 129),
            NoiseMode::Off => (107, 114, 128),
        }
    };

    let center = (SIZE as f32) / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * SIZE + x) * 4) as usize;

            if dist <= 13.5 {
                // Anillo blanco central minimalista
                if (4.5..=7.5).contains(&dist) {
                    pixels[idx] = 255;
                    pixels[idx + 1] = 255;
                    pixels[idx + 2] = 255;
                    pixels[idx + 3] = 255;
                } else {
                    pixels[idx] = r;
                    pixels[idx + 1] = g;
                    pixels[idx + 2] = b;
                    pixels[idx + 3] = 255;
                }
            }
        }
    }

    (pixels, SIZE, SIZE)
}

#[cfg(any(target_os = "windows", feature = "desktop"))]
pub mod platform {
    use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };

    use super::{generate_mode_icon_rgba, TrayAction};
    use crate::protocol::commands::NoiseMode;

    pub struct SystemTray {
        tray: TrayIcon,
        id_rotate: String,
        id_anc: String,
        id_transp: String,
        id_off: String,
        id_connect: String,
        id_open: String,
        id_quit: String,
    }

    impl SystemTray {
        pub fn new(initial_mode: NoiseMode, connected: bool) -> anyhow::Result<Self> {
            let menu = Menu::new();
            let item_rotate = MenuItem::new("Rotar modo (ANC > Transp. > Off)", true, None);
            let item_anc = MenuItem::new("Cancelación (ANC)", true, None);
            let item_transp = MenuItem::new("Transparencia", true, None);
            let item_off = MenuItem::new("Desactivado", true, None);
            let item_connect = MenuItem::new("Conectar / Reconectar", true, None);
            let item_open = MenuItem::new("Abrir panel", true, None);
            let item_quit = MenuItem::new("Salir", true, None);

            menu.append(&item_rotate)?;
            menu.append(&PredefinedMenuItem::separator())?;
            menu.append(&item_anc)?;
            menu.append(&item_transp)?;
            menu.append(&item_off)?;
            menu.append(&PredefinedMenuItem::separator())?;
            menu.append(&item_connect)?;
            menu.append(&item_open)?;
            menu.append(&item_quit)?;

            let (rgba, w, h) = generate_mode_icon_rgba(initial_mode, connected);
            let icon = Icon::from_rgba(rgba, w, h)?;
            let tray = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("MiBuds Control · Redmi Buds 6 Pro")
                .with_icon(icon)
                .build()?;

            Ok(Self {
                tray,
                id_rotate: item_rotate.id().0.clone(),
                id_anc: item_anc.id().0.clone(),
                id_transp: item_transp.id().0.clone(),
                id_off: item_off.id().0.clone(),
                id_connect: item_connect.id().0.clone(),
                id_open: item_open.id().0.clone(),
                id_quit: item_quit.id().0.clone(),
            })
        }

        pub fn update_status(&self, mode: NoiseMode, connected: bool, tooltip: &str) {
            let (rgba, w, h) = generate_mode_icon_rgba(mode, connected);
            if let Ok(icon) = Icon::from_rgba(rgba, w, h) {
                let _ = self.tray.set_icon(Some(icon));
            }
            let _ = self.tray.set_tooltip(Some(tooltip));
        }

        pub fn poll_action(&self) -> Option<TrayAction> {
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                let id = &ev.id.0;
                if id == &self.id_rotate {
                    return Some(TrayAction::RotateMode);
                } else if id == &self.id_anc {
                    return Some(TrayAction::SetAnc);
                } else if id == &self.id_transp {
                    return Some(TrayAction::SetTransparency);
                } else if id == &self.id_off {
                    return Some(TrayAction::SetOff);
                } else if id == &self.id_connect {
                    return Some(TrayAction::Connect);
                } else if id == &self.id_open {
                    return Some(TrayAction::ShowWindow);
                } else if id == &self.id_quit {
                    return Some(TrayAction::Quit);
                }
            }

            while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = ev
                {
                    return Some(TrayAction::TrayLeftClick);
                }
            }

            None
        }
    }
}

#[cfg(not(any(target_os = "windows", feature = "desktop")))]
pub mod platform {
    use super::TrayAction;
    use crate::protocol::commands::NoiseMode;

    pub struct SystemTray;

    impl SystemTray {
        pub fn new(_initial_mode: NoiseMode, _connected: bool) -> anyhow::Result<Self> {
            Ok(Self)
        }

        pub fn update_status(&self, _mode: NoiseMode, _connected: bool, _tooltip: &str) {}

        pub fn poll_action(&self) -> Option<TrayAction> {
            None
        }
    }
}

/// Muestra una notificación toast nativa en Windows (no-op en otros SO).
#[cfg(target_os = "windows")]
pub fn notify_text(title: &str, body: &str) {
    let _ = tauri_winrt_notification::Toast::new(tauri_winrt_notification::Toast::POWERSHELL_APP_ID)
        .title(title)
        .text1(body)
        .show();
}

#[cfg(not(target_os = "windows"))]
pub fn notify_text(title: &str, body: &str) {
    tracing::info!("Notificación [{title}]: {body}");
}

pub fn notify_mode_change(mode: NoiseMode) {
    notify_text("Redmi Buds 6 Pro", &format!("Modo: {}", mode.label_es()));
}
