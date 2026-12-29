//! Configuración persistente en `config.toml`.

use std::fs;
use std::path::PathBuf;

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// Atajo principal que rota: Cancelación (ANC) → Transparencia → Desactivado.
    pub rotate_mode: String,
    /// Atajos individuales opcionales (cadena vacía = deshabilitado).
    pub set_anc: String,
    pub set_transparency: String,
    pub set_off: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            rotate_mode: "Ctrl+Alt+N".to_string(),
            set_anc: String::new(),
            set_transparency: String::new(),
            set_off: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub hotkeys: HotkeyConfig,
    pub show_notifications: bool,
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub rotate_on_tray_click: bool,
    pub last_device_name: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hotkeys: HotkeyConfig::default(),
            show_notifications: true,
            start_with_windows: false,
            start_minimized: false,
            rotate_on_tray_click: false,
            last_device_name: None,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        let proj = ProjectDirs::from("com", "mibuds", "mibuds-control")?;
        Some(proj.config_dir().join("config.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(content) = fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&content).unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let Some(path) = Self::config_path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let encoded = toml::to_string_pretty(self)?;
        fs::write(path, encoded)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_roundtrips_toml() {
        let cfg = AppConfig::default();
        let text = toml::to_string_pretty(&cfg).unwrap();
        let parsed: AppConfig = toml::from_str(&text).unwrap();
        assert_eq!(parsed.hotkeys.rotate_mode, "Ctrl+Alt+N");
        assert!(parsed.show_notifications);
        assert!(!parsed.start_with_windows);
    }
}
