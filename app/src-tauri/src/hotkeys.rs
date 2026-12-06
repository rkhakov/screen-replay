//! Global hotkeys (tauri-plugin-global-shortcut).
use crate::state::{lock, AppState};
use serde::Serialize;
use sr_core::{Command, Hotkeys};
use std::str::FromStr;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

/// Hotkeys that failed to register, by reason. Strings as in the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HotkeyStatus {
    /// Not a valid shortcut ("Invalid shortcut").
    pub invalid: Vec<String>,
    /// Valid, but registration failed — taken by another program.
    pub busy: Vec<String>,
}

/// Unregisters all hotkeys of this app and registers `h`.
pub fn apply(app: &AppHandle, h: &Hotkeys) -> HotkeyStatus {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        log::warn!("unregister hotkeys: {e}");
    }
    let status = register_all(h, |sc| {
        gs.register(sc).map_err(|e| {
            log::warn!("hotkey {sc}: {e}");
            e.to_string()
        })
    });
    for keys in &status.invalid {
        log::warn!("hotkey {keys}: not a valid shortcut");
    }
    status
}

/// Parses each of `h` and passes it to `register`; sorts the failures into
/// unparsable and busy (registration error).
pub fn register_all(
    h: &Hotkeys,
    mut register: impl FnMut(Shortcut) -> Result<(), String>,
) -> HotkeyStatus {
    let mut status = HotkeyStatus::default();
    for keys in [&h.start, &h.stop, &h.next_preset] {
        match Shortcut::from_str(keys) {
            Err(_) => status.invalid.push(keys.clone()),
            Ok(sc) => {
                if register(sc).is_err() {
                    status.busy.push(keys.clone());
                }
            }
        }
    }
    status
}

/// Plugin handler: sends the engine command of a pressed hotkey.
pub fn on_shortcut(app: &AppHandle, sc: &Shortcut, ev: ShortcutEvent) {
    if ev.state() != ShortcutState::Pressed {
        return;
    }
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };
    let hotkeys = lock(&st.settings).hotkeys.clone();
    if let Some(c) = command_for(&hotkeys, sc) {
        let _ = st.tx.send(c);
    }
}

/// Engine command bound to `sc` in `h`, if any.
pub fn command_for(h: &Hotkeys, sc: &Shortcut) -> Option<Command> {
    let is = |keys: &str| Shortcut::from_str(keys).is_ok_and(|k| k == *sc);
    if is(&h.start) {
        Some(Command::Start)
    } else if is(&h.stop) {
        Some(Command::Stop)
    } else if is(&h.next_preset) {
        Some(Command::NextPreset)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sc(s: &str) -> Shortcut {
        Shortcut::from_str(s).unwrap()
    }

    /// The defaults differ per platform; these spell Ctrl on every one.
    fn ctrl_hotkeys() -> Hotkeys {
        Hotkeys {
            start: "Ctrl+Shift+F9".into(),
            stop: "Ctrl+Shift+F10".into(),
            next_preset: "Ctrl+Shift+F11".into(),
        }
    }

    #[test]
    fn maps_default_hotkeys_to_commands() {
        let d = Hotkeys::default();
        assert!(matches!(
            command_for(&d, &sc(&d.start)),
            Some(Command::Start)
        ));
        assert!(matches!(command_for(&d, &sc(&d.stop)), Some(Command::Stop)));
        assert!(matches!(
            command_for(&d, &sc(&d.next_preset)),
            Some(Command::NextPreset)
        ));
    }

    #[test]
    fn matches_hotkeys_spelled_differently() {
        let h = ctrl_hotkeys();
        assert!(matches!(
            command_for(&h, &sc("Ctrl+Shift+F9")),
            Some(Command::Start)
        ));
        assert!(matches!(
            command_for(&h, &sc("ctrl+shift+f10")),
            Some(Command::Stop)
        ));
        assert!(matches!(
            command_for(&h, &sc("Shift+Control+F11")),
            Some(Command::NextPreset)
        ));
        assert!(command_for(&h, &sc("Ctrl+Shift+F12")).is_none());
    }

    #[test]
    fn unparsable_setting_matches_nothing() {
        let h = Hotkeys {
            start: "Ctrl+Nonsense".into(),
            ..ctrl_hotkeys()
        };
        assert!(command_for(&h, &sc("Ctrl+Shift+F9")).is_none());
        assert!(matches!(
            command_for(&h, &sc("Ctrl+Shift+F10")),
            Some(Command::Stop)
        ));
    }

    #[test]
    fn register_all_sorts_invalid_and_busy() {
        let h = Hotkeys {
            start: "Ctrl+Nonsense".into(),
            stop: "Ctrl+Shift+F10".into(),
            next_preset: "Ctrl+Shift+F11".into(),
        };
        let mut seen = Vec::new();
        let status = register_all(&h, |s| {
            seen.push(s);
            if s == sc("Ctrl+Shift+F11") {
                Err("HotKey already registered".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(
            status,
            HotkeyStatus {
                invalid: vec!["Ctrl+Nonsense".into()],
                busy: vec!["Ctrl+Shift+F11".into()],
            }
        );
        assert_eq!(seen, [sc("Ctrl+Shift+F10"), sc("Ctrl+Shift+F11")]);

        let ok = register_all(&Hotkeys::default(), |_| Ok(()));
        assert_eq!(ok, HotkeyStatus::default());
    }
}
