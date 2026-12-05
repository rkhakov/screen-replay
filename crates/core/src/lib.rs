// sr-core: platform-independent recorder logic.
pub mod fmp4;
pub mod frame;
pub mod h264;
pub mod matcher;
pub mod naming;
pub mod notices;
pub mod pacer;
pub mod platform;
pub mod recorder;
pub mod ringbuffer;
pub mod settings;

pub use fmp4::{summarize, Fmp4Summary, Fmp4Writer};
pub use frame::{crop, letterbox_to_nv12, output_size, BgraFrame, Nv12Frame};
pub use h264::{annexb_to_avcc, AvcConfig, EncodedSample};
pub use matcher::{match_window, suggest_title_part, MatchResult};
pub use notices::Notice;
pub use pacer::FramePacer;
pub use platform::{WindowId, WindowInfo};
pub use recorder::{Input, NoticeKind, Output, RecState, Recorder};
pub use ringbuffer::RingBuffer;
pub use settings::{
    buffer_memory_estimate_bytes, default_bitrate, Hotkeys, Preset, PresetId, PresetTarget, Rect,
    Settings, SettingsError,
};
