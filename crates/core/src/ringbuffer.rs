//! GOP-based ring buffer holding the last N seconds of encoded video.
use crate::h264::EncodedSample;
use std::collections::VecDeque;
use std::time::Duration;

pub struct RingBuffer {
    window: Duration,
    /// Each GOP starts with a keyframe; the last one may still be filling.
    gops: VecDeque<Vec<EncodedSample>>,
    bytes: usize,
}

impl RingBuffer {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            gops: VecDeque::new(),
            bytes: 0,
        }
    }

    pub fn push(&mut self, s: EncodedSample) {
        if self.window.is_zero() {
            return;
        }
        if s.keyframe {
            self.gops.push_back(Vec::new());
        } else if self.gops.is_empty() {
            return; // nothing decodable before the first keyframe
        }
        self.bytes += s.data.len();
        self.gops.back_mut().expect("gop exists").push(s);
        self.evict();
    }

    /// Drops the oldest GOP while the rest still covers at least `window`.
    fn evict(&mut self) {
        while self.gops.len() > 1 {
            let newest_end = self.newest_end();
            let next_start = self.gops[1][0].pts;
            if newest_end.saturating_sub(next_start) < self.window {
                break;
            }
            let old = self.gops.pop_front().expect("len > 1");
            self.bytes -= old.iter().map(|s| s.data.len()).sum::<usize>();
        }
    }

    fn newest_end(&self) -> Duration {
        self.gops
            .back()
            .and_then(|g| g.last())
            .map_or(Duration::ZERO, |s| s.pts + s.duration)
    }

    /// Copy of all kept samples; starts with a keyframe (empty if none yet).
    pub fn snapshot(&self) -> Vec<EncodedSample> {
        self.gops.iter().flatten().cloned().collect()
    }

    pub fn clear(&mut self) {
        self.gops.clear();
        self.bytes = 0;
    }

    pub fn len_bytes(&self) -> usize {
        self.bytes
    }

    /// Covered duration: end of the newest sample minus start of the oldest kept GOP.
    pub fn duration(&self) -> Duration {
        match self.gops.front() {
            Some(g) => self.newest_end().saturating_sub(g[0].pts),
            None => Duration::ZERO,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(i: u64, key: bool) -> EncodedSample {
        EncodedSample {
            pts: Duration::from_nanos(i * 1_000_000_000 / 30),
            duration: Duration::from_nanos(1_000_000_000 / 30),
            keyframe: key,
            data: vec![0; 10],
        }
    }

    fn fill(rb: &mut RingBuffer, seconds: u64) {
        for i in 0..seconds * 30 {
            rb.push(sample(i, i % 30 == 0));
        }
    }

    #[test]
    fn ring_starts_with_keyframe() {
        let mut rb = RingBuffer::new(Duration::from_secs(5));
        fill(&mut rb, 12);
        let snap = rb.snapshot();
        assert!(snap[0].keyframe);
    }

    #[test]
    fn ring_keeps_at_least_window() {
        let mut rb = RingBuffer::new(Duration::from_secs(5));
        fill(&mut rb, 20);
        let snap = rb.snapshot();
        assert!(snap[0].keyframe);
        let last = snap.last().unwrap();
        let covered = last.pts + last.duration - snap[0].pts;
        assert!(covered >= Duration::from_secs(5), "{covered:?}");
        assert!(covered <= Duration::from_secs(6), "{covered:?}");
        assert_eq!(rb.duration(), covered);
        assert_eq!(rb.len_bytes(), snap.len() * 10);
    }

    #[test]
    fn ring_zero_window_stores_nothing() {
        let mut rb = RingBuffer::new(Duration::ZERO);
        fill(&mut rb, 3);
        assert!(rb.snapshot().is_empty());
        assert_eq!(rb.len_bytes(), 0);
    }

    #[test]
    fn ring_drops_leading_non_key() {
        let mut rb = RingBuffer::new(Duration::from_secs(5));
        rb.push(sample(0, false));
        rb.push(sample(1, false));
        assert!(rb.snapshot().is_empty());
        rb.push(sample(2, true));
        rb.push(sample(3, false));
        let snap = rb.snapshot();
        assert_eq!(snap.len(), 2);
        assert!(snap[0].keyframe);
    }

    #[test]
    fn ring_clear_empties() {
        let mut rb = RingBuffer::new(Duration::from_secs(5));
        fill(&mut rb, 3);
        rb.clear();
        assert!(rb.snapshot().is_empty());
        assert_eq!(rb.len_bytes(), 0);
        assert_eq!(rb.duration(), Duration::ZERO);
    }
}
