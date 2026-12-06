// sr-core: platform-independent recorder logic.
pub mod engine;
#[cfg(feature = "fakes")]
pub mod fakes;
pub mod fmp4;
pub mod frame;
pub mod h264;
pub mod i18n;
pub mod matcher;
pub mod naming;
pub mod notices;
pub mod pacer;
pub mod platform;
pub mod recorder;
pub mod ringbuffer;
pub mod settings;

pub use engine::{spawn_engine, Command, Engine, EngineDeps};
pub use fmp4::{summarize, Fmp4Summary, Fmp4Writer};
pub use frame::{crop, letterbox_to_nv12, output_size, BgraFrame, Nv12Frame};
pub use h264::{annexb_to_avcc, AvcConfig, EncodedSample};
pub use matcher::{match_window, suggest_title_part, MatchResult};
pub use notices::Notice;
pub use pacer::FramePacer;
pub use platform::{
    CaptureEvent, CaptureSource, CaptureTarget, EncoderParams, FileSink, MonitorInfo, Notifier,
    PermissionDenied, StdFiles, VideoEncoder, WindowId, WindowInfo, WindowSystem,
};
pub use recorder::{Input, NoticeKind, Output, RecState, Recorder};
pub use ringbuffer::RingBuffer;
pub use settings::{
    buffer_memory_estimate_bytes, default_bitrate, Corner, Hotkeys, Indication, Language, Preset,
    PresetId, PresetTarget, Rect, Settings, SettingsError, Theme,
};
