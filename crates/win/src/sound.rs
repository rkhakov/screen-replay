//! Short start/stop cues, embedded in the binary.
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

static START_WAV: &[u8] = include_bytes!("../assets/start.wav");
static STOP_WAV: &[u8] = include_bytes!("../assets/stop.wav");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Start,
    Stop,
}

/// Plays the cue asynchronously; returns at once. Never fails: if there is no
/// audio device or playback fails, a warning is logged.
pub fn play(sound: Sound) {
    let bytes = match sound {
        Sound::Start => START_WAV,
        Sound::Stop => STOP_WAV,
    };
    // With SND_MEMORY the "name" is a pointer to the whole WAV image. The
    // bytes are 'static, so they outlive the asynchronous playback.
    let ok = unsafe {
        PlaySoundW(
            PCWSTR(bytes.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if !ok.as_bool() {
        log::warn!("PlaySoundW failed for {sound:?}");
    }
}
