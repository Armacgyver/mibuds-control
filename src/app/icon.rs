//! Iconos integrados de MiBuds Control (ventana, bandeja e interfaz).

pub const APP_ICON_SIZE: u32 = 128;
pub const APP_ICON_RGBA: &[u8] = include_bytes!("../../assets/app-icon-128.rgba");

pub const TRAY_ICON_SIZE: u32 = 32;
pub const TRAY_BASE_RGBA: &[u8] = include_bytes!("../../assets/tray-base-32.rgba");

#[cfg(feature = "gui")]
pub fn window_icon_data() -> eframe::egui::IconData {
    eframe::egui::IconData {
        rgba: APP_ICON_RGBA.to_vec(),
        width: APP_ICON_SIZE,
        height: APP_ICON_SIZE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_icon_dimensions_and_squircle_alpha() {
        assert_eq!(
            APP_ICON_RGBA.len(),
            (APP_ICON_SIZE * APP_ICON_SIZE * 4) as usize
        );
        // Esquina transparente por el squircle
        assert_eq!(APP_ICON_RGBA[3], 0);
        // Centro opaco
        let center_idx = (((APP_ICON_SIZE / 2) * APP_ICON_SIZE + (APP_ICON_SIZE / 2)) * 4) as usize;
        assert_eq!(APP_ICON_RGBA[center_idx + 3], 255);
    }

    #[test]
    fn tray_base_dimensions_and_squircle_alpha() {
        assert_eq!(
            TRAY_BASE_RGBA.len(),
            (TRAY_ICON_SIZE * TRAY_ICON_SIZE * 4) as usize
        );
        // Esquina transparente por el squircle
        assert_eq!(TRAY_BASE_RGBA[3], 0);
        // Centro opaco
        let center_idx =
            (((TRAY_ICON_SIZE / 2) * TRAY_ICON_SIZE + (TRAY_ICON_SIZE / 2)) * 4) as usize;
        assert_eq!(TRAY_BASE_RGBA[center_idx + 3], 255);
    }
}
