//! Window-change notifications via a WinEvent hook on a dedicated thread.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, PeekMessageW, PostThreadMessageW, SetTimer,
    TranslateMessage, CHILDID_SELF, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, MSG, OBJID_WINDOW,
    PM_NOREMOVE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_TIMER,
};

/// Minimum spacing between two `on_change` calls.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Keeps the watcher running; dropping it unhooks and stops the thread.
pub struct WatchHandle {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        // Fails only if the thread already exited (hook could not be set).
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Calls `on_change` (on the watcher thread) when a top-level window is shown,
/// hidden, created or renamed, at most once per 300 ms; the last change of a
/// burst always gets a trailing call.
pub fn watch_windows(on_change: impl Fn() + Send + 'static) -> WatchHandle {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("sr-win-events".into())
        .spawn(move || run_watcher(Box::new(on_change), tx))
        .expect("spawn window watcher thread");
    let thread_id = rx.recv().expect("window watcher thread started");
    WatchHandle {
        thread_id,
        thread: Some(thread),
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

fn run_watcher(on_change: Box<dyn Fn() + Send>, started: mpsc::Sender<u32>) {
    unsafe {
        // Create the message queue before anyone can post WM_QUIT to it.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = started.send(GetCurrentThreadId());

        let hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_NAMECHANGE,
            None,
            Some(on_win_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        if hook.is_invalid() {
            return;
        }
        STATE.with(|s| {
            *s.borrow_mut() = Some(WatchState {
                on_change: Rc::from(on_change as Box<dyn Fn()>),
                debounce: Debounce::new(DEBOUNCE),
                timer: 0,
            })
        });

        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER && msg.hwnd.is_invalid() {
                on_timer();
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = UnhookWinEvent(hook);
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
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if hwnd.is_invalid() || id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    let fire = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut()?;
        match st.debounce.on_event(Instant::now()) {
            Step::FireNow => Some(st.on_change.clone()),
            Step::ArmTimer(delay) => {
                let ms = delay.as_millis().clamp(1, u32::MAX as u128) as u32;
                st.timer = unsafe { SetTimer(None, 0, ms, None) };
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

fn on_timer() {
    let fire = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let st = s.as_mut()?;
        if st.timer != 0 {
            let _ = unsafe { KillTimer(None, st.timer) };
            st.timer = 0;
        }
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
}
