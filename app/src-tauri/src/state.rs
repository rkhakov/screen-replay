//! Managed app state and settings loading.
use sr_core::{Command, RecState, Settings, SettingsError};
use sr_win::WatchHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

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
}

/// Locks, ignoring poisoning (the data are plain values).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `%APPDATA%\ScreenRecord\settings.json`. The `APPDATA` variable is read
/// first (so a test run can point it elsewhere), then the known folder.
pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ScreenRecord").join("settings.json")
}

/// Loads the settings file and makes the result usable; see [`sanitize`].
/// The file itself is never rewritten here.
pub fn load_settings(path: &Path) -> Settings {
    let (s, errors) = sanitize(Settings::load(path));
    for e in errors {
        eprintln!(
            "screen-record: {}: {e} — default value used",
            path.display()
        );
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

#[cfg(test)]
mod tests {
    use super::*;
    use sr_core::{Preset, PresetTarget};

    fn with_preset() -> Settings {
        let p = Preset {
            id: uuid::Uuid::new_v4(),
            name: "Блокнот".into(),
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
}
