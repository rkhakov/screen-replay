//! Constant-FPS frame pacer: repeats the last pushed frame at a fixed rate.
//!
//! `now` is a monotonic `Duration` from an arbitrary origin supplied by the caller.
//! The pts of emitted frames is `index / fps`, independent of the clock, so a clock
//! pause never leaves a hole in the video.

use std::time::Duration;

use crate::frame::Nv12Frame;

const NANOS_PER_SEC: u128 = 1_000_000_000;
const MAX_LAG: Duration = Duration::from_secs(1);

pub struct FramePacer {
    fps: u32,
    out_w: u32,
    out_h: u32,
    period: Duration,
    last: Option<Nv12Frame>,
    next_due: Option<Duration>,
    index: u64,
}

impl FramePacer {
    pub fn new(fps: u32, out_w: u32, out_h: u32) -> Self {
        assert!(fps > 0, "fps must be positive");
        Self {
            fps,
            out_w,
            out_h,
            period: Duration::from_nanos((NANOS_PER_SEC / fps as u128) as u64),
            last: None,
            next_due: None,
            index: 0,
        }
    }

    /// Remembers the latest frame; it must already have the output size.
    pub fn push(&mut self, frame: Nv12Frame) {
        debug_assert_eq!(
            (frame.width, frame.height),
            (self.out_w, self.out_h),
            "pushed frame size differs from the pacer output size"
        );
        self.last = Some(frame);
    }

    /// Returns the last frame and its pts when a frame is due (at most one per call).
    pub fn tick(&mut self, now: Duration) -> Option<(Nv12Frame, Duration)> {
        let frame = self.last.as_ref()?;
        let mut due = self.next_due.unwrap_or(now);
        if now.saturating_sub(due) > MAX_LAG {
            due = now;
        }
        if now < due {
            self.next_due = Some(due);
            return None;
        }
        let pts = self.pts_now();
        self.index += 1;
        self.next_due = Some(due + self.period);
        Some((frame.clone(), pts))
    }

    /// Clock time at which the next frame is due (`None` before the first emitted frame).
    pub fn next_due(&self) -> Option<Duration> {
        self.next_due
    }

    /// pts of the next frame to be emitted.
    pub fn pts_now(&self) -> Duration {
        let nanos = self.index as u128 * NANOS_PER_SEC / self.fps as u128;
        Duration::from_nanos(nanos as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(v: u8) -> Nv12Frame {
        Nv12Frame {
            width: 64,
            height: 64,
            data: vec![v; 64 * 64 * 3 / 2],
        }
    }

    fn at(i: u64) -> Duration {
        Duration::from_nanos(i * 1_000_000_000 / 30)
    }

    #[test]
    fn no_frame_before_first_push() {
        let mut p = FramePacer::new(30, 64, 64);
        assert!(p.tick(Duration::ZERO).is_none());
        assert!(p.tick(Duration::from_secs(5)).is_none());
    }

    #[test]
    fn emits_at_fps() {
        let mut p = FramePacer::new(30, 64, 64);
        p.push(frame(1));
        let pts: Vec<Duration> = (0..30)
            .filter_map(|i| p.tick(at(i)).map(|(_, t)| t))
            .collect();
        assert_eq!(pts.len(), 30);
        assert_eq!(pts[0], Duration::ZERO);
        assert_eq!(pts[1], Duration::from_nanos(33_333_333));
        assert_eq!(pts[29], Duration::from_nanos(29 * 1_000_000_000 / 30));
        // not due between frames
        assert!(p.tick(at(30) - Duration::from_millis(1)).is_none());
    }

    #[test]
    fn repeats_last_frame_when_no_new() {
        let mut p = FramePacer::new(30, 64, 64);
        p.push(frame(7));
        let frames: Vec<_> = (0..30).filter_map(|i| p.tick(at(i))).collect();
        assert_eq!(frames.len(), 30);
        assert!(frames.iter().all(|(f, _)| *f == frame(7)));
        p.push(frame(9));
        assert_eq!(p.tick(at(30)).unwrap().0, frame(9));
    }

    #[test]
    fn clock_jump_does_not_burst() {
        let mut p = FramePacer::new(30, 64, 64);
        p.push(frame(1));
        let (_, first) = p.tick(Duration::ZERO).unwrap();
        let jump = Duration::from_secs(3600);
        let emitted: Vec<_> = (0..10).filter_map(|_| p.tick(jump)).collect();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].1, first + Duration::from_nanos(33_333_333));
        assert_eq!(p.pts_now(), Duration::from_nanos(2 * 1_000_000_000 / 30));
    }
}
