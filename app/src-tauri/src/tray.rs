//! Tray icon and its menu.
use crate::state::{lock, AppState};
use sr_core::i18n::tr;
use sr_core::{Command, PresetId, RecState, Settings};
use std::sync::atomic::Ordering;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};

const TRAY_ID: &str = "main";
const START: &str = "start";
const STOP: &str = "stop";
const SETTINGS: &str = "settings";
const OPEN_DIR: &str = "open_dir";
const QUIT: &str = "quit";
const PRESET_PREFIX: &str = "preset:";

const RECORDING_ICON: &[u8] = include_bytes!("../icons/recording.png");
const FINISHING_ICON: &[u8] = include_bytes!("../icons/finishing.png");

/// What the menu shows, independent of Tauri.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuModel {
    pub header: String,
    pub presets: Vec<PresetItem>,
    pub start_enabled: bool,
    pub stop_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetItem {
    pub id: PresetId,
    pub name: String,
    pub checked: bool,
    pub enabled: bool,
}

pub fn is_recording(state: RecState) -> bool {
    matches!(state, RecState::Recording | RecState::Tail { .. })
}

pub fn model(s: &Settings, state: RecState) -> MenuModel {
    let recording = is_recording(state);
    let header = tr(match state {
        RecState::NoTarget => "tray.no_target",
        RecState::Ready if s.pre_roll_secs > 0 => "tray.buffering",
        RecState::Ready => "tray.ready",
        RecState::Recording => "tray.recording",
        RecState::Tail { .. } => "tray.finishing",
    });
    let presets = s
        .presets
        .iter()
        .map(|p| PresetItem {
            id: p.id,
            name: p.name.clone(),
            checked: s.active_preset == Some(p.id),
            enabled: !recording,
        })
        .collect();
    MenuModel {
        header,
        presets,
        start_enabled: !recording,
        stop_enabled: state == RecState::Recording,
    }
}

/// Creates the tray icon (once, at startup) with the current menu.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Screen Replay")
        .show_menu_on_left_click(true)
        .on_menu_event(|app, ev| on_menu(app, ev.id().as_ref()));
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    refresh(app);
    Ok(())
}

/// Rebuilds the menu from the managed state. Call on the main thread.
pub fn refresh(app: &AppHandle) {
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };
    let s = lock(&st.settings).clone();
    let state = *lock(&st.rec_state);
    rebuild(app, &s, state);
}

/// Replaces the tray menu and icon for `s` and `state`.
pub fn rebuild(app: &AppHandle, s: &Settings, state: RecState) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    match build_menu(app, &model(s, state)) {
        Ok(menu) => {
            if let Err(e) = tray.set_menu(Some(menu)) {
                log::warn!("tray menu: {e}");
            }
        }
        Err(e) => log::warn!("tray menu: {e}"),
    }
    let icon = match state {
        RecState::Recording => Image::from_bytes(RECORDING_ICON).ok(),
        RecState::Tail { .. } => Image::from_bytes(FINISHING_ICON).ok(),
        RecState::NoTarget | RecState::Ready => app.default_window_icon().cloned(),
    };
    let _ = tray.set_icon(icon);
}

fn build_menu(app: &AppHandle, m: &MenuModel) -> tauri::Result<Menu<tauri::Wry>> {
    let none = None::<&str>;
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "header", &m.header, false, none)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    if !m.presets.is_empty() {
        for p in &m.presets {
            let id = format!("{PRESET_PREFIX}{}", p.id);
            menu.append(&CheckMenuItem::with_id(
                app, id, &p.name, p.enabled, p.checked, none,
            )?)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
    }
    menu.append(&MenuItem::with_id(
        app,
        START,
        tr("tray.start"),
        m.start_enabled,
        none,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        STOP,
        tr("tray.stop"),
        m.stop_enabled,
        none,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        SETTINGS,
        tr("tray.settings"),
        true,
        none,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        OPEN_DIR,
        tr("tray.open_folder"),
        true,
        none,
    )?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, QUIT, tr("tray.quit"), true, none)?)?;
    Ok(menu)
}

fn on_menu(app: &AppHandle, id: &str) {
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };
    match id {
        START => {
            let _ = st.tx.send(Command::Start);
        }
        STOP => {
            let _ = st.tx.send(Command::Stop);
        }
        SETTINGS => crate::show_settings(app),
        OPEN_DIR => open_output_dir(&lock(&st.settings).output_dir),
        QUIT => {
            crate::shutdown(app);
            app.exit(0);
        }
        _ => {
            if let Some(Ok(preset)) = id.strip_prefix(PRESET_PREFIX).map(str::parse) {
                select_preset(app, &st, preset);
            }
        }
    }
}

/// Makes `id` the active preset (outside recording), saves and tells the engine.
fn select_preset(app: &AppHandle, st: &AppState, id: PresetId) {
    if !st.recording.load(Ordering::SeqCst) {
        let changed = {
            let mut s = lock(&st.settings);
            (s.active_preset != Some(id)).then(|| {
                s.active_preset = Some(id);
                s.clone()
            })
        };
        if let Some(s) = changed {
            if let Err(e) = s.save(&st.settings_path) {
                log::warn!("save settings: {e}");
            }
            let _ = app.emit(crate::commands::EV_ACTIVE_PRESET, s.active_preset);
            let _ = st.tx.send(Command::SettingsChanged(s));
        }
    }
    // The check item toggled itself; restore the real marks.
    refresh(app);
}

/// Opens the output folder in Explorer, creating it first if missing.
fn open_output_dir(dir: &std::path::Path) {
    if let Err(e) = std::fs::create_dir_all(dir) {
        log::warn!("create {}: {e}", dir.display());
    }
    if let Err(e) = std::process::Command::new("explorer.exe").arg(dir).spawn() {
        log::warn!("cannot start explorer: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sr_core::{Preset, PresetTarget};
    use std::time::Duration;

    fn settings(pre: u32) -> Settings {
        let p = |name: &str| Preset {
            id: uuid::Uuid::new_v4(),
            name: name.into(),
            target: PresetTarget::Monitor {
                device_name: "d".into(),
                width: 1,
                height: 1,
            },
        };
        let presets = vec![p("First"), p("Second")];
        Settings {
            pre_roll_secs: pre,
            active_preset: Some(presets[1].id),
            presets,
            ..Settings::default()
        }
    }

    #[test]
    fn header_per_state() {
        let s = settings(60);
        let header = |s: &Settings, st| model(s, st).header;
        assert_eq!(header(&s, RecState::Ready), tr("tray.buffering"));
        assert_eq!(header(&settings(0), RecState::Ready), tr("tray.ready"));
        assert_eq!(header(&s, RecState::Recording), tr("tray.recording"));
        let tail = RecState::Tail {
            until: Duration::from_secs(5),
        };
        assert_eq!(header(&s, tail), tr("tray.finishing"));
        assert_eq!(header(&s, RecState::NoTarget), tr("tray.no_target"));
    }

    /// A mistyped header key would show as the key itself.
    #[test]
    fn header_keys_resolve() {
        let tail = RecState::Tail {
            until: Duration::from_secs(5),
        };
        for (pre, st) in [
            (60, RecState::NoTarget),
            (60, RecState::Ready),
            (0, RecState::Ready),
            (60, RecState::Recording),
            (60, tail),
        ] {
            let h = model(&settings(pre), st).header;
            assert!(!h.is_empty() && !h.starts_with("tray."), "{st:?}: {h}");
        }
    }

    #[test]
    fn presets_checked_and_locked_while_recording() {
        let s = settings(60);
        let m = model(&s, RecState::Ready);
        let names: Vec<_> = m.presets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["First", "Second"]);
        assert_eq!(
            m.presets.iter().map(|p| p.checked).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(m.presets[0].id, s.presets[0].id);
        assert!(m.presets.iter().all(|p| p.enabled));

        let m = model(&s, RecState::Recording);
        assert!(m.presets.iter().all(|p| !p.enabled));
    }

    #[test]
    fn start_stop_enabled_by_state() {
        let s = settings(60);
        let flags = |st| {
            let m = model(&s, st);
            (m.start_enabled, m.stop_enabled)
        };
        assert_eq!(flags(RecState::NoTarget), (true, false));
        assert_eq!(flags(RecState::Ready), (true, false));
        assert_eq!(flags(RecState::Recording), (false, true));
        let tail = RecState::Tail {
            until: Duration::from_secs(5),
        };
        assert_eq!(flags(tail), (false, false));
    }
}
