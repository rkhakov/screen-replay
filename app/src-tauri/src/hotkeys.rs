//! Global hotkeys (tauri-plugin-global-shortcut).
use crate::state::{lock, AppState};
use sr_core::{Command, Hotkeys};
use std::str::FromStr;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

/// Unregisters all hotkeys of this app and registers `h`. Returns the hotkey
/// strings that could not be parsed or registered (e.g. taken by another
/// program).
pub fn apply(app: &AppHandle, h: &Hotkeys) -> Result<(), Vec<String>> {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        eprintln!("screen-record: unregister hotkeys: {e}");
    }
    let mut failed = Vec::new();
    for keys in [&h.start, &h.stop, &h.next_preset] {
        let result = Shortcut::from_str(keys)
            .map_err(|e| e.to_string())
            .and_then(|sc| gs.register(sc).map_err(|e| e.to_string()));
        if let Err(e) = result {
            eprintln!("screen-record: hotkey {keys}: {e}");
            failed.push(keys.clone());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed)
    }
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

    #[test]
    fn maps_default_hotkeys_to_commands() {
        let h = Hotkeys::default();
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
            ..Hotkeys::default()
        };
        assert!(command_for(&h, &sc("Ctrl+Shift+F9")).is_none());
        assert!(matches!(
            command_for(&h, &sc("Ctrl+Shift+F10")),
            Some(Command::Stop)
        ));
    }
}
