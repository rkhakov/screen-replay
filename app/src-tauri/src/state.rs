//! Managed app state and settings loading.
use crate::hotkeys::HotkeyStatus;
use crate::platform::WatchHandle;
use sr_core::i18n::Lang;
use sr_core::{Command, Language, RecState, Rect, Settings, SettingsError};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use tokio::sync::oneshot;

/// Tauri managed state.
pub struct AppState {
    pub tx: Sender<Command>,
    /// Current settings. Shared with the engine's capture factory (fps).
    pub settings: Arc<Mutex<Settings>>,
    pub settings_path: PathBuf,
    /// `true` while recording or in the tail (`RecState::Recording | Tail`).
    pub recording: Arc<AtomicBool>,
    /// Last state reported by the engine (tray header).
    pub rec_state: Arc<Mutex<RecState>>,
    /// Engine thread; taken (and joined) on shutdown.
    pub engine: Mutex<Option<JoinHandle<()>>>,
    /// Window watcher; kept alive for the app lifetime, dropped on shutdown.
    pub watcher: Mutex<Option<WatchHandle>>,
    /// Result of the last hotkey registration (startup or save), for the
    /// settings window.
    pub hotkey_status: Mutex<HotkeyStatus>,
    /// The region picker that is open, if any.
    pub region_pick: Mutex<Option<RegionPick>>,
}

/// A pending `pick_region`: where to send the answer and the monitor size
/// (physical pixels) to clamp it to.
pub struct RegionPick {
    pub tx: oneshot::Sender<Option<Rect>>,
    pub width: u32,
    pub height: u32,
}

/// Locks, ignoring poisoning (the data are plain values).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `Screen Replay/settings.json` in `%APPDATA%` (Windows) or
/// `~/Library/Application Support` (macOS). The `APPDATA` variable is read
/// first on every platform, so a test run can point it elsewhere.
pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Screen Replay").join("settings.json")
}

/// Loads the settings file and makes the result usable; see [`sanitize`].
/// The file itself is never rewritten here.
pub fn load_settings(path: &Path) -> Settings {
    let (s, errors) = sanitize(Settings::load(path));
    for e in errors {
        log::warn!("{}: {e} — default value used", path.display());
    }
    s
}

/// Replaces each invalid field with its default (pre-roll, post-roll, fps,
/// or all three hotkeys together), keeping everything else (presets, output
/// folder, ...). Returns the errors that were fixed.
pub fn sanitize(mut s: Settings) -> (Settings, Vec<SettingsError>) {
    let d = Settings::default();
    let mut errors = Vec::new();
    // Each fix removes its error and the defaults are valid, so this ends.
    while let Err(e) = s.validate() {
        match e {
            SettingsError::PreRollOutOfRange => s.pre_roll_secs = d.pre_roll_secs,
            SettingsError::PostRollOutOfRange => s.post_roll_secs = d.post_roll_secs,
            SettingsError::FpsOutOfRange => s.fps = d.fps,
            SettingsError::DuplicateHotkeys | SettingsError::EmptyHotkey => {
                s.hotkeys = d.hotkeys.clone()
            }
        }
        errors.push(e);
    }
    (s, errors)
}

/// The language of the app's texts: the setting, or for `System` the
/// system language (Russian or else English).
pub fn resolve_lang(l: Language) -> Lang {
    resolve_lang_with(l, crate::platform::system_language_is_russian)
}

fn resolve_lang_with(l: Language, system_is_russian: impl FnOnce() -> bool) -> Lang {
    match l {
        Language::En => Lang::En,
        Language::Ru => Lang::Ru,
        Language::System if system_is_russian() => Lang::Ru,
        Language::System => Lang::En,
    }
}

/// Takes only the active preset from settings the engine reported (after
/// "next preset"), keeping everything else the app has — the engine's copy
/// may predate a save from the settings window. An id the app no longer has
/// is ignored. Returns whether `app` changed.
pub fn merge_active_preset(app: &mut Settings, engine: &Settings) -> bool {
    let id = engine.active_preset;
    let known = id.is_none_or(|id| app.presets.iter().any(|p| p.id == id));
    if !known || app.active_preset == id {
        return false;
    }
    app.active_preset = id;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use sr_core::{Preset, PresetTarget};

    #[test]
    fn resolve_lang_follows_setting_then_system() {
        let never = || -> bool { panic!("system language asked") };
        assert_eq!(resolve_lang_with(Language::En, never), Lang::En);
        assert_eq!(resolve_lang_with(Language::Ru, never), Lang::Ru);
        assert_eq!(resolve_lang_with(Language::System, || true), Lang::Ru);
        assert_eq!(resolve_lang_with(Language::System, || false), Lang::En);
    }

    fn with_preset() -> Settings {
        let p = Preset {
            id: uuid::Uuid::new_v4(),
            name: "Notepad".into(),
            target: PresetTarget::Window {
                exe_name: "notepad.exe".into(),
                title_contains: String::new(),
            },
        };
        Settings {
            pre_roll_secs: 10,
            post_roll_secs: 5,
            fps: 24,
            output_dir: "C:/out".into(),
            active_preset: Some(p.id),
            presets: vec![p],
            ..Settings::default()
        }
    }

    #[test]
    fn valid_settings_unchanged() {
        let s = with_preset();
        assert_eq!(sanitize(s.clone()), (s, vec![]));
    }

    #[test]
    fn invalid_numbers_fall_back_to_defaults_only() {
        let s = Settings {
            pre_roll_secs: 301,
            post_roll_secs: 999,
            fps: 0,
            ..with_preset()
        };
        let (fixed, errors) = sanitize(s.clone());
        assert_eq!(
            errors,
            vec![
                SettingsError::PreRollOutOfRange,
                SettingsError::PostRollOutOfRange,
                SettingsError::FpsOutOfRange
            ]
        );
        let d = Settings::default();
        assert_eq!(
            (fixed.pre_roll_secs, fixed.post_roll_secs, fixed.fps),
            (d.pre_roll_secs, d.post_roll_secs, d.fps)
        );
        assert_eq!(fixed.presets, s.presets);
        assert_eq!(fixed.active_preset, s.active_preset);
        assert_eq!(fixed.output_dir, s.output_dir);
        assert!(fixed.validate().is_ok());
    }

    #[test]
    fn bad_hotkeys_fall_back_to_default_hotkeys() {
        let mut s = with_preset();
        s.hotkeys.stop = s.hotkeys.start.clone();
        s.hotkeys.next_preset = "Alt+F1".into();
        let (fixed, errors) = sanitize(s.clone());
        assert_eq!(errors, vec![SettingsError::DuplicateHotkeys]);
        assert_eq!(fixed.hotkeys, sr_core::Hotkeys::default());
        assert_eq!(fixed.fps, 24);

        let mut s = with_preset();
        s.hotkeys.next_preset = " ".into();
        let (fixed, errors) = sanitize(s);
        assert_eq!(errors, vec![SettingsError::EmptyHotkey]);
        assert!(fixed.validate().is_ok());
    }

    #[test]
    fn load_does_not_rewrite_invalid_file() {
        let dir = std::env::temp_dir().join(format!("sr-app-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let text = r#"{"fps": 500, "pre_roll_secs": 7}"#;
        std::fs::write(&path, text).unwrap();
        let s = load_settings(&path);
        assert_eq!((s.fps, s.pre_roll_secs), (30, 7));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn merge_takes_only_active_preset() {
        let mut app = with_preset();
        let p2 = Preset {
            id: uuid::Uuid::new_v4(),
            name: "Second".into(),
            target: PresetTarget::Monitor {
                device_name: "d".into(),
                width: 1,
                height: 1,
            },
        };
        app.presets.push(p2.clone());
        app.fps = 50;
        // The engine's copy is older: other fps, only the first preset known
        // by name "old".
        let mut engine = with_preset();
        engine.presets = app.presets.clone();
        engine.presets[0].name = "old".into();
        engine.active_preset = Some(p2.id);

        let before = app.clone();
        assert!(merge_active_preset(&mut app, &engine));
        assert_eq!(app.active_preset, Some(p2.id));
        assert_eq!(
            Settings {
                active_preset: before.active_preset,
                ..app.clone()
            },
            before
        );
        assert!(!merge_active_preset(&mut app, &engine));
    }

    #[test]
    fn merge_ignores_unknown_preset() {
        let mut app = with_preset();
        let before = app.clone();
        let engine = Settings {
            active_preset: Some(uuid::Uuid::new_v4()),
            ..with_preset()
        };
        assert!(!merge_active_preset(&mut app, &engine));
        assert_eq!(app, before);
    }
}
