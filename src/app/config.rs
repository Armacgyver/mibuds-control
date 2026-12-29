//! Configuración persistente en `config.toml` e integración con inicio de Windows.

use std::fs;
use std::path::PathBuf;

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// Atajo principal que rota: Cancelación (ANC) > Transparencia > Desactivado.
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
    pub low_battery_alerts: bool,
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub rotate_on_tray_click: bool,
    pub minimize_to_tray: bool,
    pub shared_multipoint_mode: bool,
    pub last_device_name: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hotkeys: HotkeyConfig::default(),
            show_notifications: true,
            low_battery_alerts: true,
            start_with_windows: false,
            start_minimized: false,
            rotate_on_tray_click: false,
            minimize_to_tray: false,
            shared_multipoint_mode: false,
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

/// Activa o desactiva el arranque automático con Windows (`HKCU\...\Run`).
#[cfg(target_os = "windows")]
pub fn apply_start_with_windows(enabled: bool) -> anyhow::Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let value_name = to_wide("MiBudsControl");

    unsafe {
        let mut hkey = HKEY::default();
        let open_rc = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if open_rc.0 != 0 {
            return Err(anyhow::anyhow!(
                "No se pudo abrir la clave Run del registro (código {})",
                open_rc.0
            ));
        }

        let res = if enabled {
            let exe = std::env::current_exe()?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            let wide_val = to_wide(&cmd);
            let bytes = std::slice::from_raw_parts(
                wide_val.as_ptr().cast::<u8>(),
                wide_val.len() * std::mem::size_of::<u16>(),
            );
            let rc = RegSetValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                0,
                REG_SZ,
                Some(bytes),
            );
            if rc.0 != 0 {
                Err(anyhow::anyhow!(
                    "No se pudo guardar inicio con Windows (código {})",
                    rc.0
                ))
            } else {
                Ok(())
            }
        } else {
            let rc = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            if rc.0 != 0 && rc != ERROR_FILE_NOT_FOUND {
                Err(anyhow::anyhow!(
                    "No se pudo eliminar inicio con Windows (código {})",
                    rc.0
                ))
            } else {
                Ok(())
            }
        };

        let _ = RegCloseKey(hkey);
        res
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_start_with_windows(_enabled: bool) -> anyhow::Result<()> {
    Ok(())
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
        assert!(parsed.low_battery_alerts);
        assert!(!parsed.start_with_windows);
        assert!(!parsed.minimize_to_tray);
        assert!(!parsed.shared_multipoint_mode);
    }

    #[test]
    fn legacy_config_toml_deserializes_with_defaults() {
        let legacy = r#"
show_notifications = false
start_with_windows = true
[hotkeys]
rotate_mode = "Ctrl+Alt+M"
"#;
        let parsed: AppConfig = toml::from_str(legacy).unwrap();
        assert!(!parsed.show_notifications);
        assert!(parsed.start_with_windows);
        assert!(parsed.low_battery_alerts);
        assert!(!parsed.minimize_to_tray);
        assert!(!parsed.shared_multipoint_mode);
        assert_eq!(parsed.hotkeys.rotate_mode, "Ctrl+Alt+M");
    }
}
