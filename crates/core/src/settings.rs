use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub type PresetId = uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresetTarget {
    Window {
        exe_name: String,
        title_contains: String,
    },
    Monitor {
        device_name: String,
        width: u32,
        height: u32,
    },
    Region {
        device_name: String,
        monitor_width: u32,
        monitor_height: u32,
        rect: Rect,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub id: PresetId,
    pub name: String,
    pub target: PresetTarget,
}

/// Strings in the global-shortcut plugin format, e.g. `"Ctrl+Shift+F9"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub start: String,
    pub stop: String,
    pub next_preset: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        // global-hotkey parses "Cmd" as the Super/Command modifier on macOS.
        const MOD: &str = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        Self {
            start: format!("{MOD}+Shift+F9"),
            stop: format!("{MOD}+Shift+F10"),
            next_preset: format!("{MOD}+Shift+F11"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Unknown values load as `System` (see [`lenient_enum!`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// How the app tells the user that recording is happening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Indication {
    pub overlay: bool,
    pub overlay_corner: Corner,
    pub notify_start: bool,
    pub notify_stop: bool,
    pub notify_saved: bool,
    pub sounds: bool,
}

impl Default for Indication {
    fn default() -> Self {
        Self {
            overlay: true,
            overlay_corner: Corner::TopRight,
            notify_start: true,
            notify_stop: true,
            notify_saved: true,
            sounds: false,
        }
    }
}

/// Language of the app's texts; `System` follows the system UI language.
/// Unknown values load as `System` (see [`lenient_enum!`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    System,
    En,
    Ru,
}

/// Deserializes an enum from its snake_case name, mapping any unknown
/// value to `System`, so one stale or hand-edited value does not reset
/// the whole settings file.
macro_rules! lenient_enum {
    ($ty:ident { $($name:literal => $variant:ident),+ $(,)? }) => {
        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let value = String::deserialize(d)?;
                Ok(match value.as_str() {
                    $($name => $ty::$variant,)+
                    _ => $ty::System,
                })
            }
        }
    };
}

lenient_enum!(Theme { "light" => Light, "dark" => Dark });
lenient_enum!(Language { "en" => En, "ru" => Ru });

/// A settings validation error. Displays as its text in the current language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    PreRollOutOfRange,
    PostRollOutOfRange,
    FpsOutOfRange,
    DuplicateHotkeys,
    EmptyHotkey,
}

impl SettingsError {
    /// Locale key of the error text.
    pub fn key(&self) -> &'static str {
        match self {
            SettingsError::PreRollOutOfRange => "error.pre_roll_range",
            SettingsError::PostRollOutOfRange => "error.post_roll_range",
            SettingsError::FpsOutOfRange => "error.fps_range",
            SettingsError::DuplicateHotkeys => "error.duplicate_hotkeys",
            SettingsError::EmptyHotkey => "error.empty_hotkey",
        }
    }
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::i18n::tr(self.key()))
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub pre_roll_secs: u32,
    pub post_roll_secs: u32,
    pub fps: u32,
    pub capture_cursor: bool,
    pub output_dir: PathBuf,
    pub hotkeys: Hotkeys,
    pub autostart: bool,
    pub presets: Vec<Preset>,
    pub active_preset: Option<PresetId>,
    pub indication: Indication,
    pub theme: Theme,
    pub language: Language,
}

impl Default for Settings {
    fn default() -> Self {
        let output_dir = dirs::video_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join("Videos")))
            .unwrap_or_else(|| PathBuf::from("Videos"))
            .join("Screen Replay");
        Self {
            pre_roll_secs: 60,
            post_roll_secs: 60,
            fps: 30,
            capture_cursor: true,
            output_dir,
            hotkeys: Hotkeys::default(),
            autostart: false,
            presets: Vec::new(),
            active_preset: None,
            indication: Indication::default(),
            theme: Theme::default(),
            language: Language::default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.pre_roll_secs > 300 {
            return Err(SettingsError::PreRollOutOfRange);
        }
        if self.post_roll_secs > 300 {
            return Err(SettingsError::PostRollOutOfRange);
        }
        if !(1..=60).contains(&self.fps) {
            return Err(SettingsError::FpsOutOfRange);
        }
        let h = &self.hotkeys;
        if [&h.start, &h.stop, &h.next_preset]
            .iter()
            .any(|s| s.trim().is_empty())
        {
            return Err(SettingsError::EmptyHotkey);
        }
        let norm = |s: &str| s.trim().to_lowercase();
        let (a, b, c) = (norm(&h.start), norm(&h.stop), norm(&h.next_preset));
        if a == b || a == c || b == c {
            return Err(SettingsError::DuplicateHotkeys);
        }
        Ok(())
    }

    /// Missing file gives defaults. A file that cannot be parsed (including
    /// invalid UTF-8) is renamed to `<name>.bak` and defaults are returned.
    /// Any other read error (sharing violation, access denied, ...) also returns
    /// defaults, but the file is copied to `<name>.bak` when possible so a later
    /// `save` cannot silently destroy the user's data.
    pub fn load(path: &Path) -> Settings {
        let bak = || {
            let mut b = path.as_os_str().to_owned();
            b.push(".bak");
            PathBuf::from(b)
        };
        match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(s) => s,
                Err(_) => {
                    let _ = std::fs::rename(path, bak());
                    Settings::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(_) => {
                let _ = std::fs::copy(path, bak());
                Settings::default()
            }
        }
    }

    /// Writes via a temporary file and rename.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }

    pub fn active(&self) -> Option<&Preset> {
        let id = self.active_preset?;
        self.presets.iter().find(|p| p.id == id)
    }

    /// Next preset after the active one, wrapping around.
    pub fn next_preset_id(&self) -> Option<PresetId> {
        if self.presets.is_empty() {
            return None;
        }
        let idx = self
            .active_preset
            .and_then(|id| self.presets.iter().position(|p| p.id == id));
        let next = match idx {
            Some(i) => (i + 1) % self.presets.len(),
            None => 0,
        };
        Some(self.presets[next].id)
    }
}

/// `w*h*fps/10` bits per second, clamped to 2..=40 Mbit/s.
pub fn default_bitrate(w: u32, h: u32, fps: u32) -> u32 {
    let bits = (w as u64 * h as u64 * fps as u64) / 10;
    bits.clamp(2_000_000, 40_000_000) as u32
}

pub fn buffer_memory_estimate_bytes(w: u32, h: u32, fps: u32, secs: u32) -> u64 {
    default_bitrate(w, h, fps) as u64 / 8 * secs as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str, target: PresetTarget) -> Preset {
        Preset {
            id: PresetId::new_v4(),
            name: name.into(),
            target,
        }
    }

    /// The UI mock serves this file as `get_settings`. A field renamed,
    /// added or removed here would be dropped or added by the round trip.
    #[test]
    fn ui_mock_settings_match_the_struct() {
        let json = include_str!("../../../app/ui-mock/settings.json");
        let file: serde_json::Value = serde_json::from_str(json).unwrap();
        let parsed: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            file,
            "update app/ui-mock/settings.json to the Settings fields"
        );
    }

    #[test]
    fn defaults_match_spec() {
        let s = Settings::default();
        assert_eq!(
            (
                s.pre_roll_secs,
                s.post_roll_secs,
                s.fps,
                s.capture_cursor,
                s.autostart
            ),
            (60, 60, 30, true, false)
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            (
                s.hotkeys.start.as_str(),
                s.hotkeys.stop.as_str(),
                s.hotkeys.next_preset.as_str()
            ),
            ("Cmd+Shift+F9", "Cmd+Shift+F10", "Cmd+Shift+F11")
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            (
                s.hotkeys.start.as_str(),
                s.hotkeys.stop.as_str(),
                s.hotkeys.next_preset.as_str()
            ),
            ("Ctrl+Shift+F9", "Ctrl+Shift+F10", "Ctrl+Shift+F11")
        );
        assert!(s.output_dir.ends_with("Screen Replay"));
        assert!(s.validate().is_ok());
    }

    #[test]
    fn validate_rejects_out_of_range() {
        let ok = Settings {
            pre_roll_secs: 300,
            post_roll_secs: 300,
            fps: 60,
            ..Default::default()
        };
        assert!(ok.validate().is_ok());
        let zero = Settings {
            pre_roll_secs: 0,
            post_roll_secs: 0,
            fps: 1,
            ..Default::default()
        };
        assert!(zero.validate().is_ok());

        let s = Settings {
            pre_roll_secs: 301,
            ..Default::default()
        };
        assert_eq!(s.validate(), Err(SettingsError::PreRollOutOfRange));
        let s = Settings {
            post_roll_secs: 301,
            ..Default::default()
        };
        assert_eq!(s.validate(), Err(SettingsError::PostRollOutOfRange));
        let s = Settings {
            fps: 0,
            ..Default::default()
        };
        assert_eq!(s.validate(), Err(SettingsError::FpsOutOfRange));
        let s = Settings {
            fps: 61,
            ..Default::default()
        };
        assert_eq!(s.validate(), Err(SettingsError::FpsOutOfRange));

        let mut s = Settings::default();
        s.hotkeys.stop = s.hotkeys.start.clone();
        assert_eq!(s.validate(), Err(SettingsError::DuplicateHotkeys));
        let mut s = Settings::default();
        s.hotkeys.next_preset = s.hotkeys.stop.to_lowercase();
        assert_eq!(s.validate(), Err(SettingsError::DuplicateHotkeys));
        let mut s = Settings::default();
        s.hotkeys.start = "  ".into();
        assert_eq!(s.validate(), Err(SettingsError::EmptyHotkey));
    }

    #[test]
    fn load_missing_or_corrupt_gives_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(!dir.path().join("settings.json.bak").exists());

        std::fs::write(&path, "{ not json !!").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(dir.path().join("settings.json.bak").exists());
        assert!(!path.exists());
    }

    #[test]
    fn load_non_utf8_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, [0xFF, 0xFE, 0x00]).unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(dir.path().join("settings.json.bak").exists());
        assert!(!path.exists());
    }

    #[test]
    fn old_file_without_language_loads_as_system() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"fps": 45, "theme": "dark"}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.fps, 45);
        assert_eq!(s.language, Language::System);
    }

    #[test]
    fn unknown_language_and_theme_load_as_system() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"fps": 45, "language": "de", "theme": "neon"}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.fps, 45);
        assert_eq!(s.language, Language::System);
        assert_eq!(s.theme, Theme::System);
        assert!(!dir.path().join("settings.json.bak").exists());
    }

    #[test]
    fn language_serializes_lowercase() {
        assert_eq!(serde_json::to_string(&Language::En).unwrap(), r#""en""#);
        assert_eq!(serde_json::to_string(&Language::Ru).unwrap(), r#""ru""#);
        assert_eq!(
            serde_json::to_string(&Language::System).unwrap(),
            r#""system""#
        );
        let s: Settings = serde_json::from_str(r#"{"language": "ru"}"#).unwrap();
        assert_eq!(s.language, Language::Ru);
    }

    #[test]
    fn load_partial_file_fills_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"fps": 45}"#).unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.fps, 45);
        assert_eq!(s.pre_roll_secs, 60);
    }

    #[test]
    fn save_load_roundtrip_all_target_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("settings.json");
        let p1 = preset(
            "Window",
            PresetTarget::Window {
                exe_name: "a.exe".into(),
                title_contains: "Doc".into(),
            },
        );
        let p2 = preset(
            "Monitor",
            PresetTarget::Monitor {
                device_name: "\\\\.\\DISPLAY1".into(),
                width: 1920,
                height: 1080,
            },
        );
        let p3 = preset(
            "Region",
            PresetTarget::Region {
                device_name: "\\\\.\\DISPLAY2".into(),
                monitor_width: 2560,
                monitor_height: 1440,
                rect: Rect {
                    x: -10,
                    y: 20,
                    w: 640,
                    h: 480,
                },
            },
        );
        let s = Settings {
            fps: 24,
            autostart: true,
            active_preset: Some(p2.id),
            presets: vec![p1, p2, p3],
            ..Default::default()
        };
        s.save(&path).unwrap();
        assert!(!dir.path().join("sub").join("settings.json.tmp").exists());
        assert_eq!(Settings::load(&path), s);
    }

    #[test]
    fn next_preset_cycles() {
        let t = || PresetTarget::Monitor {
            device_name: "d".into(),
            width: 1,
            height: 1,
        };
        let (a, b, c) = (preset("a", t()), preset("b", t()), preset("c", t()));
        let mut s = Settings::default();
        assert_eq!(s.next_preset_id(), None);
        s.presets = vec![a.clone(), b.clone(), c.clone()];
        s.active_preset = Some(a.id);
        assert_eq!(s.active().map(|p| p.name.as_str()), Some("a"));
        assert_eq!(s.next_preset_id(), Some(b.id));
        s.active_preset = Some(b.id);
        assert_eq!(s.next_preset_id(), Some(c.id));
        s.active_preset = Some(c.id);
        assert_eq!(s.next_preset_id(), Some(a.id));
        s.active_preset = None;
        assert_eq!(s.next_preset_id(), Some(a.id));
        assert!(s.active().is_none());
    }

    #[test]
    fn old_settings_json_gets_indication_defaults() {
        let s: Settings = serde_json::from_str(r#"{"fps": 45}"#).unwrap();
        assert_eq!(s.theme, Theme::System);
        assert_eq!(
            s.indication,
            Indication {
                overlay: true,
                overlay_corner: Corner::TopRight,
                notify_start: true,
                notify_stop: true,
                notify_saved: true,
                sounds: false,
            }
        );
    }

    #[test]
    fn indication_roundtrip() {
        let s = Settings {
            theme: Theme::Dark,
            indication: Indication {
                overlay: false,
                overlay_corner: Corner::BottomLeft,
                notify_start: false,
                notify_stop: true,
                notify_saved: false,
                sounds: true,
            },
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""overlay_corner":"bottom_left""#));
        assert!(json.contains(r#""theme":"dark""#));
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        let i: Indication = serde_json::from_str(r#"{"overlay_corner":"bottom_left"}"#).unwrap();
        assert_eq!(i.overlay_corner, Corner::BottomLeft);
        assert!(i.overlay);
    }

    #[test]
    fn bitrate_clamped() {
        assert_eq!(default_bitrate(1920, 1080, 30), 6_220_800);
        assert_eq!(default_bitrate(64, 64, 1), 2_000_000);
        assert_eq!(default_bitrate(7680, 4320, 60), 40_000_000);
        assert_eq!(
            buffer_memory_estimate_bytes(1920, 1080, 30, 60),
            6_220_800 / 8 * 60
        );
    }
}
