//! Atajos de teclado globales (Windows via `global-hotkey`).

use crate::app::config::HotkeyConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    RotateMode,
    SetAnc,
    SetTransparency,
    SetOff,
}

#[cfg(any(target_os = "windows", feature = "desktop"))]
pub mod platform {
    use std::collections::HashMap;
    use std::str::FromStr;

    use global_hotkey::hotkey::HotKey;
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use tracing::warn;

    use super::{HotkeyAction, HotkeyConfig};

    pub struct HotkeyManager {
        _manager: GlobalHotKeyManager,
        actions: HashMap<u32, HotkeyAction>,
    }

    impl HotkeyManager {
        pub fn new(cfg: &HotkeyConfig) -> anyhow::Result<Self> {
            let manager = GlobalHotKeyManager::new()?;
            let mut actions = HashMap::new();

            let bindings = [
                (&cfg.rotate_mode, HotkeyAction::RotateMode),
                (&cfg.set_anc, HotkeyAction::SetAnc),
                (&cfg.set_transparency, HotkeyAction::SetTransparency),
                (&cfg.set_off, HotkeyAction::SetOff),
            ];

            for (spec, action) in bindings {
                let trimmed = spec.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match HotKey::from_str(trimmed) {
                    Ok(hk) => {
                        if let Err(e) = manager.register(hk) {
                            warn!("No se pudo registrar el atajo '{trimmed}': {e}");
                        } else {
                            actions.insert(hk.id(), action);
                        }
                    }
                    Err(e) => warn!("Atajo inválido '{trimmed}': {e}"),
                }
            }

            Ok(Self {
                _manager: manager,
                actions,
            })
        }

        pub fn poll_action(&self) -> Option<HotkeyAction> {
            while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
                if event.state == HotKeyState::Pressed {
                    if let Some(action) = self.actions.get(&event.id) {
                        return Some(*action);
                    }
                }
            }
            None
        }
    }
}

#[cfg(not(any(target_os = "windows", feature = "desktop")))]
pub mod platform {
    use super::{HotkeyAction, HotkeyConfig};

    pub struct HotkeyManager;

    impl HotkeyManager {
        pub fn new(_cfg: &HotkeyConfig) -> anyhow::Result<Self> {
            Ok(Self)
        }

        pub fn poll_action(&self) -> Option<HotkeyAction> {
            None
        }
    }
}
