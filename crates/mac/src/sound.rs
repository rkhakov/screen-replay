//! Short start/stop cues, embedded in the binary (the same WAV files as
//! `sr-win`).
use objc2::rc::Retained;
use objc2::AllocAnyThread;
use objc2_app_kit::NSSound;
use objc2_foundation::NSData;
use std::sync::Mutex;

static START_WAV: &[u8] = include_bytes!("../../win/assets/start.wav");
static STOP_WAV: &[u8] = include_bytes!("../../win/assets/stop.wav");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Start,
    Stop,
}

/// The sound last started per cue, kept alive until the next one starts, so
/// playback is never cut short by a release.
static PLAYING: Mutex<[Option<Playing>; 2]> = Mutex::new([None, None]);

struct Playing(#[allow(dead_code)] Retained<NSSound>);

// SAFETY: the sound is only kept (and finally released) here, behind the
// mutex; retain and release are thread-safe, and nothing else calls it.
unsafe impl Send for Playing {}

/// Plays the cue asynchronously; returns at once. Never fails: if the sound
/// cannot be loaded or played, a warning is logged.
pub fn play(sound: Sound) {
    let (bytes, slot) = match sound {
        Sound::Start => (START_WAV, 0),
        Sound::Stop => (STOP_WAV, 1),
    };
    let data = NSData::with_bytes(bytes);
    let Some(s) = NSSound::initWithData(NSSound::alloc(), &data) else {
        log::warn!("NSSound cannot load {sound:?}");
        return;
    };
    if !s.play() {
        log::warn!("NSSound failed to play {sound:?}");
    }
    let mut playing = PLAYING.lock().unwrap_or_else(|e| e.into_inner());
    playing[slot] = Some(Playing(s));
}
