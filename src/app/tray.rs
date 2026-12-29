//! Icono dinámico en la bandeja del sistema (Windows vía `tray-icon` + `muda`).

use crate::protocol::commands::NoiseMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    RotateMode,
    SetAnc,
    SetTransparency,
    SetOff,
    Connect,
    ReleaseChannel,
    ShowWindow,
    TrayLeftClick,
    Quit,
}

/// Mezcla un color RGBA opaco sobre un píxel RGBA sin premultiplicar.
fn blend_over(pixels: &mut [u8], idx: usize, sr: f32, sg: f32, sb: f32, sa: f32) {
    if sa <= 0.0 {
        return;
    }
    let dr = pixels[idx] as f32;
    let dg = pixels[idx + 1] as f32;
    let db = pixels[idx + 2] as f32;
    let da = pixels[idx + 3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return;
    }
    pixels[idx] = ((sr * sa + dr * da * (1.0 - sa)) / out_a).clamp(0.0, 255.0).round() as u8;
    pixels[idx + 1] = ((sg * sa + dg * da * (1.0 - sa)) / out_a).clamp(0.0, 255.0).round() as u8;
    pixels[idx + 2] = ((sb * sa + db * da * (1.0 - sa)) / out_a).clamp(0.0, 255.0).round() as u8;
    pixels[idx + 3] = (out_a * 255.0).clamp(0.0, 255.0).round() as u8;
}

/// Genera un icono de 32x32 RGBA estilo Xiaomi Earbuds con punto indicador de estado:
/// - ANC: azul Xiaomi (`#1677FF`)
/// - Transparencia: verde menta (`#22C58E`)
/// - Desactivado: gris pizarra claro (`#94A3B8`)
/// - Desconectado: base atenuada y punto gris oscuro (`#64748B`)
pub fn generate_mode_icon_rgba(mode: NoiseMode, connected: bool) -> (Vec<u8>, u32, u32) {
    use crate::app::icon::{TRAY_BASE_RGBA, TRAY_ICON_SIZE};

    let size = TRAY_ICON_SIZE;
    let mut pixels = TRAY_BASE_RGBA.to_vec();

    if !connected {
        for px in pixels.chunks_exact_mut(4) {
            px[0] = (px[0] as f32 * 0.58).round() as u8;
            px[1] = (px[1] as f32 * 0.58).round() as u8;
            px[2] = (px[2] as f32 * 0.58).round() as u8;
        }
    }

    let (r, g, b) = if !connected {
        (100.0_f32, 116.0_f32, 139.0_f32)
    } else {
        match mode {
            NoiseMode::Anc => (22.0, 119.0, 255.0),
            NoiseMode::Transparency => (34.0, 197.0, 142.0),
            NoiseMode::Off => (148.0, 163.0, 184.0),
        }
    };

    // Punto en el bolsillo inferior derecho (no tapa la silueta blanca de los audífonos)
    let cx = 24.5_f32;
    let cy = 24.5_f32;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;

            if dist <= 6.6 {
                let halo_a = ((6.6 - dist) / 0.8).clamp(0.0, 1.0);
                blend_over(&mut pixels, idx, 10.0, 12.0, 16.0, halo_a);
            }
            if dist <= 4.8 {
                let dot_a = ((4.8 - dist) / 0.8).clamp(0.0, 1.0);
                blend_over(&mut pixels, idx, r, g, b, dot_a);
            }
        }
    }

    (pixels, size, size)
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
        id_release: String,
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
            let item_release = MenuItem::new("Liberar canal (para teléfono)", true, None);
            let item_open = MenuItem::new("Abrir panel", true, None);
            let item_quit = MenuItem::new("Salir", true, None);

            menu.append(&item_rotate)?;
            menu.append(&PredefinedMenuItem::separator())?;
            menu.append(&item_anc)?;
            menu.append(&item_transp)?;
            menu.append(&item_off)?;
            menu.append(&PredefinedMenuItem::separator())?;
            menu.append(&item_connect)?;
            menu.append(&item_release)?;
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
                id_release: item_release.id().0.clone(),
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
                } else if id == &self.id_release {
                    return Some(TrayAction::ReleaseChannel);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icons_are_32x32_and_distinct_per_state() {
        let (anc, aw, ah) = generate_mode_icon_rgba(NoiseMode::Anc, true);
        let (transp, tw, th) = generate_mode_icon_rgba(NoiseMode::Transparency, true);
        let (off, ow, oh) = generate_mode_icon_rgba(NoiseMode::Off, true);
        let (disc, dw, dh) = generate_mode_icon_rgba(NoiseMode::Anc, false);

        for (buf, w, h) in [
            (&anc, aw, ah),
            (&transp, tw, th),
            (&off, ow, oh),
            (&disc, dw, dh),
        ] {
            assert_eq!((w, h), (32, 32));
            assert_eq!(buf.len(), 32 * 32 * 4);
        }

        assert_ne!(anc, transp);
        assert_ne!(anc, off);
        assert_ne!(transp, off);
        assert_ne!(anc, disc);
    }
}
