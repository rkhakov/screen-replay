//! Capture → crop → letterbox → pacer → encoder, plus the ring buffer and resize tracking.
use super::{secs, CaptureFactory, Command, EncoderFactory};
use crate::frame::{crop, letterbox_to_nv12, output_size, BgraFrame};
use crate::h264::{AvcConfig, EncodedSample};
use crate::pacer::FramePacer;
use crate::platform::{CaptureEvent, CaptureSource, CaptureTarget, EncoderParams, VideoEncoder};
use crate::ringbuffer::RingBuffer;
use crate::settings::{default_bitrate, Rect, Settings};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const KEYFRAME_INTERVAL: Duration = Duration::from_secs(1);
/// A new source size must persist this long before the buffer is restarted.
const RESIZE_SETTLE: Duration = Duration::from_secs(2);

/// Encoder + pacer for one fixed output size; created from the first frame after (re)start.
struct Stream {
    src: (u32, u32),
    out: (u32, u32),
    encoder: Box<dyn VideoEncoder>,
    pacer: FramePacer,
}

/// Latest captured frame not yet taken by the engine. The capture overwrites
/// it, so a slow engine skips frames instead of queueing them.
type Mailbox = Arc<Mutex<Option<BgraFrame>>>;

/// Running capture with everything downstream of it up to the ring buffer.
pub(super) struct Pipeline {
    /// Tag of this capture's events; events with another tag are stale.
    pub(super) generation: u64,
    capture: Box<dyn CaptureSource>,
    mailbox: Mailbox,
    region: Option<Rect>,
    fps: u32,
    pub(super) ring: RingBuffer,
    stream: Option<Stream>,
    /// Source size differing from the fixed one, and since when.
    resize_pending: Option<((u32, u32), Duration)>,
    resize_reported: bool,
}

impl Pipeline {
    pub(super) fn start(
        factory: &CaptureFactory,
        target: &CaptureTarget,
        settings: &Settings,
        tx: &Sender<Command>,
        generation: u64,
    ) -> anyhow::Result<Pipeline> {
        let mut capture = factory();
        let tx = tx.clone();
        let mailbox = Mailbox::default();
        let slot = mailbox.clone();
        capture.start(
            target,
            settings.capture_cursor,
            Box::new(move |ev| {
                let cmd = match ev {
                    CaptureEvent::Frame(f) => {
                        let was_empty = lock(&slot).replace(f).is_none();
                        if !was_empty {
                            return; // the engine has not taken the previous one yet
                        }
                        Command::FrameReady { generation }
                    }
                    ev => Command::Capture {
                        generation,
                        event: ev,
                    },
                };
                let _ = tx.send(cmd);
            }),
        )?;
        Ok(Pipeline {
            generation,
            capture,
            mailbox,
            region: match target {
                CaptureTarget::Region { rect, .. } => Some(*rect),
                _ => None,
            },
            fps: settings.fps,
            ring: RingBuffer::new(secs(settings.pre_roll_secs)),
            stream: None,
            resize_pending: None,
            resize_reported: false,
        })
    }

    pub(super) fn stop(mut self) {
        self.capture.stop();
    }

    /// Takes the newest captured frame, if any.
    pub(super) fn take_frame(&self) -> Option<BgraFrame> {
        lock(&self.mailbox).take()
    }

    /// Drops the encoder, pacer and buffered samples; the next frame starts a new stream.
    pub(super) fn reset_stream(&mut self) {
        self.stream = None;
        self.ring.clear();
        self.resize_pending = None;
        self.resize_reported = false;
    }

    pub(super) fn on_frame(
        &mut self,
        frame: BgraFrame,
        now: Duration,
        encoders: &EncoderFactory,
    ) -> anyhow::Result<()> {
        let frame = match self.region {
            Some(rect) => crop(&frame, rect),
            None => frame,
        };
        let src = (frame.width, frame.height);
        if self.stream.is_none() {
            let out = output_size(src.0, src.1);
            let encoder = encoders(&EncoderParams {
                width: out.0,
                height: out.1,
                fps: self.fps,
                bitrate: default_bitrate(out.0, out.1, self.fps),
                keyframe_interval: KEYFRAME_INTERVAL,
            })?;
            self.stream = Some(Stream {
                src,
                out,
                encoder,
                pacer: FramePacer::new(self.fps, out.0, out.1),
            });
        }
        let stream = self.stream.as_mut().expect("stream created above");
        // Crop odd/extra pixels (top-left anchored) so the common case is not resampled.
        let (cw, ch) = output_size(src.0, src.1);
        let frame = if src.0 >= cw && src.1 >= ch && src != (cw, ch) {
            crop(
                &frame,
                Rect {
                    x: 0,
                    y: 0,
                    w: cw,
                    h: ch,
                },
            )
        } else {
            frame
        };
        stream
            .pacer
            .push(letterbox_to_nv12(&frame, stream.out.0, stream.out.1));
        let fixed = stream.src;
        self.observe_size(src, fixed, now);
        Ok(())
    }

    fn observe_size(&mut self, src: (u32, u32), fixed: (u32, u32), now: Duration) {
        if src == fixed {
            self.resize_pending = None;
            self.resize_reported = false;
        } else if self.resize_pending.map(|(s, _)| s) != Some(src) {
            self.resize_pending = Some((src, now));
            self.resize_reported = false;
        }
    }

    /// True once per size change, when the new size has persisted [`RESIZE_SETTLE`].
    pub(super) fn resize_settled(&mut self, now: Duration) -> bool {
        match self.resize_pending {
            Some((_, since))
                if !self.resize_reported && now.saturating_sub(since) >= RESIZE_SETTLE =>
            {
                self.resize_reported = true;
                true
            }
            _ => false,
        }
    }

    /// Encodes every paced frame that is due by `now` (catch-up is bounded by the
    /// pacer's lag limit). On an encoder error returns the samples encoded so far
    /// together with the error.
    pub(super) fn tick(&mut self, now: Duration) -> (Vec<EncodedSample>, Option<anyhow::Error>) {
        let mut out = Vec::new();
        let Some(stream) = self.stream.as_mut() else {
            return (out, None);
        };
        while let Some((frame, pts)) = stream.pacer.tick(now) {
            match stream.encoder.encode(&frame, pts) {
                Ok(samples) => out.extend(samples),
                Err(e) => return (out, Some(e)),
            }
        }
        (out, None)
    }

    /// Clock time the next paced frame is due, if a stream is running.
    pub(super) fn next_due(&self) -> Option<Duration> {
        self.stream.as_ref().and_then(|s| s.pacer.next_due())
    }

    pub(super) fn pts_now(&self) -> Duration {
        self.stream
            .as_ref()
            .map_or(Duration::ZERO, |s| s.pacer.pts_now())
    }

    pub(super) fn config(&self) -> Option<AvcConfig> {
        self.stream.as_ref().and_then(|s| s.encoder.config())
    }

    pub(super) fn request_keyframe(&mut self) {
        if let Some(s) = self.stream.as_mut() {
            s.encoder.request_keyframe();
        }
    }
}

/// Locks, ignoring poisoning (the slot holds a plain value).
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
