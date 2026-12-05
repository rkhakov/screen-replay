// sr-core: platform-independent recorder logic.
pub mod frame;
pub mod matcher;
pub mod naming;
pub mod notices;
pub mod pacer;
pub mod platform;
pub mod settings;

pub use frame::{crop, letterbox_to_nv12, output_size, BgraFrame, Nv12Frame};
pub use matcher::{match_window, suggest_title_part, MatchResult};
pub use notices::Notice;
pub use pacer::FramePacer;
pub use platform::{WindowId, WindowInfo};
pub use settings::{
    buffer_memory_estimate_bytes, default_bitrate, Hotkeys, Preset, PresetId, PresetTarget, Rect,
    Settings, SettingsError,
};
