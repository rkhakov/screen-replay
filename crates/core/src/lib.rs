// sr-core: platform-independent recorder logic.
pub mod naming;
pub mod notices;
pub mod settings;

pub use notices::Notice;
pub use settings::{
    buffer_memory_estimate_bytes, default_bitrate, Hotkeys, Preset, PresetId, PresetTarget, Rect,
    Settings, SettingsError,
};
