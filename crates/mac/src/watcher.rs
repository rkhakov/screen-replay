//! Window-change notifications by polling the window list.
//!
//! macOS has no public notification for other apps' windows appearing,
//! closing or being renamed, so a thread lists the windows every second and
//! calls `on_change` when the `(window, title)` set differs from the
//! previous poll.
use crate::windows_list::MacWindowSystem;
use objc2::rc::autoreleasepool;
use sr_core::platform::{WindowId, WindowSystem};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

/// Spacing between two window-list polls.
const POLL: Duration = Duration::from_secs(1);

/// Keeps the watcher running; dropping it stops and joins the thread.
pub struct WatchHandle {
    /// Dropping the sender wakes the thread and ends it.
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Calls `on_change` (on the watcher thread) at most once per second when a
/// listed window appears, disappears or changes its title. The first poll
/// only records the windows.
pub fn watch_windows(on_change: impl Fn() + Send + 'static) -> anyhow::Result<WatchHandle> {
    let (stop, stopped) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("sr-mac-window-watch".into())
        .spawn(move || run(stopped, on_change))
        .map_err(|e| anyhow::anyhow!("spawn window watcher thread: {e}"))?;
    Ok(WatchHandle {
        stop: Some(stop),
        thread: Some(thread),
    })
}

fn run(stopped: mpsc::Receiver<()>, on_change: impl Fn()) {
    let mut prev = autoreleasepool(|_| snapshot());
    while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(POLL) {
        // This thread has no run loop to drain autoreleased objects, so each
        // poll gets its own pool.
        let next = autoreleasepool(|_| snapshot());
        if changed(&prev, &next) {
            on_change();
        }
        prev = next;
    }
}

/// The listed windows and their titles, sorted.
fn snapshot() -> Vec<(WindowId, String)> {
    let mut windows: Vec<_> = MacWindowSystem
        .list_windows()
        .into_iter()
        .map(|w| (w.id, w.title))
        .collect();
    sort(&mut windows);
    windows
}

fn sort(windows: &mut [(WindowId, String)]) {
    windows.sort_by(|(a, at), (b, bt)| a.0.cmp(&b.0).then_with(|| at.cmp(bt)));
}

/// Whether two snapshots differ as sets of `(window, title)`.
fn changed(prev: &[(WindowId, String)], next: &[(WindowId, String)]) -> bool {
    if prev.len() != next.len() {
        return true;
    }
    let (mut prev, mut next) = (prev.to_vec(), next.to_vec());
    sort(&mut prev);
    sort(&mut next);
    prev != next
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn w(id: isize, title: &str) -> (WindowId, String) {
        (WindowId(id), title.to_string())
    }

    #[test]
    fn changed_detects_new_closed_and_renamed() {
        let base = [w(1, "a"), w(2, "b")];
        assert!(!changed(&base, &base));
        assert!(changed(&base, &[w(1, "a"), w(2, "b"), w(3, "c")]), "new");
        assert!(changed(&base, &[w(1, "a")]), "closed");
        assert!(changed(&base, &[w(1, "a"), w(2, "b2")]), "renamed");
    }

    #[test]
    fn changed_ignores_order() {
        assert!(!changed(&[w(1, "a"), w(2, "b")], &[w(2, "b"), w(1, "a")]));
    }

    #[test]
    fn watch_drops_cleanly() {
        let handle = watch_windows(|| {}).expect("watcher starts");
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        drop(handle);
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "drop took {:?}",
            started.elapsed()
        );
    }
}
