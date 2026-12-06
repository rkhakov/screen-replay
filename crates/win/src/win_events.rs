//! Window-change notifications via WinEvent hooks on a dedicated thread.
//!
//! `on_change` is triggered only by `EVENT_OBJECT_DESTROY`, `EVENT_OBJECT_SHOW`,
//! `EVENT_OBJECT_HIDE` and `EVENT_OBJECT_NAMECHANGE` with `OBJID_WINDOW` /
//! `CHILDID_SELF`, from other processes, when the window is top-level
//! (`GetAncestor(hwnd, GA_ROOT) == hwnd`) or already dead (`!IsWindow`). The
//! hook is out-of-context, so a window whose process was killed is usually
//! gone by the time its HIDE/DESTROY arrives; dead windows are let through so
//! that disappearance is never missed (this also lets through some destroyed
//! child windows; the throttle absorbs them). Moves, focus, state and z-order
//! changes are not hooked at all. Calls are
//! throttled to at most one per 300 ms, with a trailing call after a burst.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{Error, Result};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetAncestor, GetMessageW, IsWindow, KillTimer, PeekMessageW,
    PostThreadMessageW, SetTimer, TranslateMessage, CHILDID_SELF, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_NAMECHANGE, GA_ROOT, MSG, OBJID_WINDOW, PM_NOREMOVE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER,
};

/// Minimum spacing between two `on_change` calls.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Keeps the watcher running; dropping it unhooks and stops the thread.
/// Only exists for a running watcher (hooks installed, message loop alive).
pub struct WatchHandle {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        // The thread is alive until it receives this, so the id is still ours.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Calls `on_change` (on the watcher thread) when a top-level window is shown,
/// hidden or renamed (see module docs), at most once per 300 ms; the last
/// change of a burst always gets a trailing call. Returns once the hooks are
/// installed; fails if they cannot be.
pub fn watch_windows(on_change: impl Fn() + Send + 'static) -> Result<WatchHandle> {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("sr-win-events".into())
        .spawn(move || run_watcher(Box::new(on_change), tx))
        .map_err(|e| Error::new(E_FAIL, format!("spawn window watcher thread: {e}")))?;
    let started = rx
        .recv()
        .unwrap_or_else(|_| Err(Error::new(E_FAIL, "window watcher thread died")));
    match started {
        Ok(thread_id) => Ok(WatchHandle {
            thread_id,
            thread: Some(thread),
        }),
        Err(e) => {
            let _ = thread.join();
            Err(e)
        }
    }
}

struct WatchState {
    on_change: Rc<dyn Fn()>,
    debounce: Debounce,
    timer: usize,
}

thread_local! {
    // WinEvent callbacks carry no user data; they run on this thread's loop.
    static STATE: RefCell<Option<WatchState>> = const { RefCell::new(None) };
}

/// Event ranges hooked; `triggers` is the same set as a predicate.
const HOOKED: [(u32, u32); 2] = [
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), // DESTROY, SHOW, HIDE
    (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
];

fn triggers(event: u32) -> bool {
    HOOKED.iter().any(|&(lo, hi)| (lo..=hi).contains(&event))
}

fn run_watcher(on_change: Box<dyn Fn() + Send>, started: mpsc::Sender<Result<u32>>) {
    unsafe {
        // Create the message queue before anyone can post WM_QUIT to it.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);

        STATE.with(|s| {
            *s.borrow_mut() = Some(WatchState {
                on_change: Rc::from(on_change as Box<dyn Fn()>),
                debounce: Debounce::new(DEBOUNCE),
                timer: 0,
            })
        });
        let mut hooks = Vec::new();
        for (lo, hi) in HOOKED {
            let hook = SetWinEventHook(
                lo,
                hi,
                None,
                Some(on_win_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_invalid() {
                for h in hooks {
                    let _ = UnhookWinEvent(h);
                }
                STATE.with(|s| s.borrow_mut().take());
                let _ = started.send(Err(Error::new(E_FAIL, "SetWinEventHook failed")));
                return;
            }
            hooks.push(hook);
        }
        let _ = started.send(Ok(GetCurrentThreadId()));

        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER && msg.hwnd.is_invalid() {
                on_timer(msg.wParam.0);
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        for h in hooks {
            let _ = UnhookWinEvent(h);
        }
        STATE.with(|s| {
            if let Some(st) = s.borrow_mut().take() {
                if st.timer != 0 {
                    let _ = KillTimer(None, st.timer);
                }
            }
        });
    }
}

unsafe extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if !triggers(event)
        || hwnd.is_invalid()
        || id_object != OBJID_WINDOW.0
        || id_child != CHILDID_SELF as i32
        || !is_dead_or_top_level(hwnd)
    {
        return;
    }
    let fire = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut()?;
        let now = Instant::now();
        match st.debounce.on_event(now) {
            Step::FireNow => Some(st.on_change.clone()),
            Step::ArmTimer(delay) => {
                let ms = delay.as_millis().clamp(1, u32::MAX as u128) as u32;
                st.timer = unsafe { SetTimer(None, 0, ms, None) };
                if st.timer == 0 {
                    // No timer, no trailing call: fire now rather than wedge.
                    st.debounce.arm_failed(now);
                    return Some(st.on_change.clone());
                }
                None
            }
            Step::Nothing => None,
        }
    });
    // Called outside the borrow so the callback may do anything.
    if let Some(f) = fire {
        f();
    }
}

fn is_dead_or_top_level(hwnd: HWND) -> bool {
    unsafe { !IsWindow(Some(hwnd)).as_bool() || GetAncestor(hwnd, GA_ROOT) == hwnd }
}

fn on_timer(timer_id: usize) {
    let fire = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut()?;
        if st.timer == 0 || st.timer != timer_id {
            return None;
        }
        let _ = unsafe { KillTimer(None, st.timer) };
        st.timer = 0;
        st.debounce
            .on_timer(Instant::now())
            .then(|| st.on_change.clone())
    });
    if let Some(f) = fire {
        f();
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    FireNow,
    ArmTimer(Duration),
    Nothing,
}

/// Throttle: fires at once if the last call was at least `period` ago,
/// otherwise schedules a single trailing call at `last + period`.
struct Debounce {
    period: Duration,
    last_fire: Option<Instant>,
    pending: bool,
}

impl Debounce {
    fn new(period: Duration) -> Self {
        Debounce {
            period,
            last_fire: None,
            pending: false,
        }
    }

    fn on_event(&mut self, now: Instant) -> Step {
        if self.pending {
            return Step::Nothing; // trailing call already scheduled
        }
        match self.last_fire {
            Some(last) if now.duration_since(last) < self.period => {
                self.pending = true;
                Step::ArmTimer(self.period - now.duration_since(last))
            }
            _ => {
                self.last_fire = Some(now);
                Step::FireNow
            }
        }
    }

    /// The trailing timer could not be armed: the caller fires right away
    /// instead, so the pending call is consumed here.
    fn arm_failed(&mut self, now: Instant) {
        self.pending = false;
        self.last_fire = Some(now);
    }

    /// Returns whether the trailing call should run now.
    fn on_timer(&mut self, now: Instant) -> bool {
        if !self.pending {
            return false;
        }
        self.pending = false;
        self.last_fire = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Duration = Duration::from_millis(300);
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn first_event_fires_immediately() {
        let t0 = Instant::now();
        let mut d = Debounce::new(P);
        assert_eq!(d.on_event(t0), Step::FireNow);
    }

    #[test]
    fn burst_collapses_into_one_trailing_call() {
        let t0 = Instant::now();
        let mut d = Debounce::new(P);
        assert_eq!(d.on_event(t0), Step::FireNow);
        assert_eq!(d.on_event(t0 + ms(100)), Step::ArmTimer(ms(200)));
        assert_eq!(d.on_event(t0 + ms(150)), Step::Nothing);
        assert_eq!(d.on_event(t0 + ms(250)), Step::Nothing);
        assert!(d.on_timer(t0 + ms(300)), "trailing call must not be lost");
        // Next event inside the new window waits again.
        assert_eq!(d.on_event(t0 + ms(400)), Step::ArmTimer(ms(200)));
    }

    #[test]
    fn timer_without_pending_does_not_fire() {
        let t0 = Instant::now();
        let mut d = Debounce::new(P);
        assert!(!d.on_timer(t0));
    }

    #[test]
    fn event_after_quiet_period_fires_immediately() {
        let t0 = Instant::now();
        let mut d = Debounce::new(P);
        assert_eq!(d.on_event(t0), Step::FireNow);
        assert_eq!(d.on_event(t0 + ms(300)), Step::FireNow);
    }
    #[test]
    fn failed_timer_does_not_wedge_debounce() {
        let t0 = Instant::now();
        let mut d = Debounce::new(P);
        assert_eq!(d.on_event(t0), Step::FireNow);
        assert_eq!(d.on_event(t0 + ms(100)), Step::ArmTimer(ms(200)));
        // SetTimer failed: the caller fires right away instead.
        d.arm_failed(t0 + ms(100));
        assert_eq!(d.on_event(t0 + ms(150)), Step::ArmTimer(ms(250)));
        d.arm_failed(t0 + ms(150));
        assert_eq!(d.on_event(t0 + ms(500)), Step::FireNow);
    }

    #[test]
    fn only_show_hide_and_rename_trigger() {
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_DESTROY, EVENT_OBJECT_FOCUS, EVENT_OBJECT_HIDE,
            EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_REORDER, EVENT_OBJECT_SHOW,
            EVENT_OBJECT_STATECHANGE,
        };
        assert!(triggers(EVENT_OBJECT_DESTROY));
        assert!(triggers(EVENT_OBJECT_SHOW));
        assert!(triggers(EVENT_OBJECT_HIDE));
        assert!(triggers(EVENT_OBJECT_NAMECHANGE));
        for e in [
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_FOCUS,
            EVENT_OBJECT_STATECHANGE,
            EVENT_OBJECT_REORDER,
        ] {
            assert!(!triggers(e), "{e:#x}");
        }
    }

    #[test]
    fn watch_returns_ok_and_drops_cleanly() {
        let handle: windows::core::Result<WatchHandle> = watch_windows(|| {});
        let handle = handle.expect("hook installed");
        let started = Instant::now();
        drop(handle);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "drop took too long"
        );
    }
}
