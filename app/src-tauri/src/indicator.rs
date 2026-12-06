//! The recording indicator ("pill") window and the runtime side of the
//! indication: runs the actions of [`crate::indication`] — pill, toasts and
//! sounds — for engine state changes and notices.
use crate::indication::{self, Action, Phase, SoundKind};
use crate::state::lock;
use serde::Serialize;
use sr_core::{
    match_window, Indication, MatchResult, Notice, Notifier, PresetTarget, RecState, Settings,
    WindowSystem,
};
use sr_win::{
    device_of_window, exclude_from_capture, primary_work_area, scale_of_device,
    work_area_of_device, Sound, ToastNotifier, WinWindowSystem,
};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_HIDE,
};

pub const INDICATOR_WINDOW: &str = "indicator";
/// Event to the pill page: [`ShowEvent`].
pub const EV_SHOW: &str = "indicator://show";
/// Pill size and its distance from the work-area edges, CSS pixels.
const PILL_W: f64 = 200.0;
const PILL_H: f64 = 40.0;
const MARGIN: f64 = 16.0;
/// How long a pill may outlive the recording without a notice.
const SAFETY_NET: Duration = Duration::from_secs(3);

/// The engine's notifier: toasts what the user's toggles allow and runs the
/// pill and sound actions of notices and state changes.
pub struct AppNotifier {
    app: AppHandle,
    settings: Arc<Mutex<Settings>>,
    toast: ToastNotifier,
}

impl AppNotifier {
    pub fn new(app: AppHandle, settings: Arc<Mutex<Settings>>, toast: ToastNotifier) -> Self {
        Self {
            app,
            settings,
            toast,
        }
    }

    /// The engine state changed from `prev` to `next`. Any thread.
    pub fn on_state(&self, prev: RecState, next: RecState) {
        let (ind, post_roll, target) = {
            let s = lock(&self.settings);
            (s.indication, s.post_roll_secs, active_target(&s).cloned())
        };
        track_progress(&self.app, prev, next, post_roll);
        let suppress =
            indication::suppress_toasts(target.as_ref(), &ind, pill_available(&self.app));
        for a in indication::on_transition(prev, next, &ind, post_roll, suppress) {
            self.run(a);
        }
        if indication::arms_safety_net(prev, next) {
            let h = self.app.clone();
            let _ = self.app.run_on_main_thread(move || arm_safety_net(&h));
        }
    }

    fn run(&self, a: Action) {
        match a {
            Action::Toast(n) => self.toast.notify(&n),
            Action::Sound(k) => sr_win::play(match k {
                SoundKind::Start => Sound::Start,
                SoundKind::Stop => Sound::Stop,
            }),
            pill => {
                let h = self.app.clone();
                let _ = self.app.run_on_main_thread(move || apply(&h, pill));
            }
        }
    }
}

impl Notifier for AppNotifier {
    fn notify(&self, n: &Notice) {
        let ind = lock(&self.settings).indication;
        let (toast, action) = indication::on_notice(n, &ind);
        if toast {
            self.toast.notify(n);
        }
        if let Some(a) = action {
            self.run(a);
        }
    }
}

/// Managed state of the pill window.
#[derive(Default)]
pub struct Pill(Mutex<PillState>);

#[derive(Default)]
struct PillState {
    /// The window's handle once it exists and is excluded from capture;
    /// `None`: the pill is never shown.
    hwnd: Option<isize>,
    /// Bumped by every show or hide; the safety net acts only if it is unchanged.
    epoch: u64,
    /// "Saved" or the preview is showing (it asks to be hidden after 2 s).
    transient: bool,
    /// The recording's progress, kept whether the pill shows or not, so a
    /// pill shown mid-recording continues the clock.
    progress: Progress,
}

#[derive(Debug, Clone, Copy, Default)]
enum Progress {
    #[default]
    Idle,
    Recording {
        since: Instant,
    },
    Finishing {
        until: Instant,
    },
}

/// `ms`: for "recording" the time recorded so far, for "finishing" the time
/// left; the page counts on from it.
#[derive(Debug, Clone, Serialize)]
struct ShowEvent {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    ms: Option<u64>,
}

/// Creates the hidden pill window. If it cannot be created or excluded from
/// capture, the pill stays unavailable (never shown) and the log says why.
pub fn create(app: &AppHandle) {
    app.manage(Pill::default());
    let built = WebviewWindowBuilder::new(
        app,
        INDICATOR_WINDOW,
        WebviewUrl::App("indicator.html".into()),
    )
    .title(sr_core::i18n::tr("window.indicator"))
    .inner_size(PILL_W, PILL_H)
    .transparent(true)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    .resizable(false)
    .shadow(false)
    .visible(false)
    .build();
    let win = match built {
        Ok(w) => w,
        Err(e) => {
            log::warn!("indicator window not created, no pill: {e}");
            return;
        }
    };
    if let Err(e) = win.set_ignore_cursor_events(true) {
        log::warn!("indicator cannot let clicks through, the pill is disabled: {e}");
        return;
    }
    let hwnd = match win.hwnd() {
        Ok(h) => h.0 as isize,
        Err(e) => {
            log::warn!("indicator: no HWND, no pill: {e}");
            return;
        }
    };
    if visible_for_test() {
        log::warn!("indicator: SR_PILL_VISIBLE_FOR_TEST=1, the pill is NOT excluded from capture");
        lock(&app.state::<Pill>().0).hwnd = Some(hwnd);
    } else if exclude_from_capture(hwnd) {
        lock(&app.state::<Pill>().0).hwnd = Some(hwnd);
    } else {
        log::warn!("indicator cannot be excluded from capture, the pill is disabled");
    }
}

/// Debug builds only: `SR_PILL_VISIBLE_FOR_TEST=1` leaves the pill
/// capturable, so its look can be screenshotted.
#[cfg(debug_assertions)]
fn visible_for_test() -> bool {
    std::env::var_os("SR_PILL_VISIBLE_FOR_TEST").is_some_and(|v| v == "1")
}

#[cfg(not(debug_assertions))]
fn visible_for_test() -> bool {
    false
}

/// Whether the pill window exists and may be shown.
fn pill_available(app: &AppHandle) -> bool {
    app.try_state::<Pill>()
        .is_some_and(|p| lock(&p.0).hwnd.is_some())
}

/// Keeps the recording's start time and the tail's end. Any thread.
fn track_progress(app: &AppHandle, prev: RecState, next: RecState, post_roll_secs: u32) {
    let Some(pill) = app.try_state::<Pill>() else {
        return;
    };
    let mut p = lock(&pill.0);
    p.progress = match (prev, next) {
        (RecState::Recording, RecState::Recording)
        | (RecState::Tail { .. }, RecState::Tail { .. }) => return,
        (_, RecState::Recording) => Progress::Recording {
            since: Instant::now(),
        },
        (_, RecState::Tail { .. }) => Progress::Finishing {
            until: Instant::now() + Duration::from_secs(post_roll_secs.into()),
        },
        (_, RecState::Ready | RecState::NoTarget) => Progress::Idle,
    };
}

/// Runs a pill action. Main thread.
fn apply(app: &AppHandle, a: Action) {
    match a {
        Action::ShowRecording => show(app, "recording", None),
        Action::ShowFinishing { secs } => show(app, "finishing", Some(secs)),
        Action::ShowSaved => show(app, "saved", None),
        Action::ShowPreview => show(app, "preview", None),
        Action::HidePill => hide(app),
        Action::Toast(_) | Action::Sound(_) => {}
    }
}

fn show(app: &AppHandle, kind: &'static str, secs: Option<u32>) {
    let (Some(pill), Some(win)) = (
        app.try_state::<Pill>(),
        app.get_webview_window(INDICATOR_WINDOW),
    ) else {
        return;
    };
    let (hwnd, ms) = {
        let mut p = lock(&pill.0);
        let Some(hwnd) = p.hwnd else {
            return;
        };
        p.epoch += 1;
        p.transient = matches!(kind, "saved" | "preview");
        let now = Instant::now();
        let ms = match (kind, p.progress) {
            ("recording", Progress::Recording { since }) => Some(now - since),
            ("recording", _) => Some(Duration::ZERO),
            ("finishing", Progress::Finishing { until }) => {
                Some(until.saturating_duration_since(now))
            }
            ("finishing", _) => Some(Duration::from_secs(secs.unwrap_or(0).into())),
            _ => None,
        }
        .map(|d| d.as_millis() as u64);
        (hwnd, ms)
    };
    // A new recording may target another monitor; a pill appearing without
    // a recording first (overlay turned on meanwhile) needs a place too.
    if kind == "recording" || !win.is_visible().unwrap_or(false) {
        place(app, &win);
    }
    let _ = win.emit_to(INDICATOR_WINDOW, EV_SHOW, ShowEvent { kind, ms });
    show_inactive(hwnd);
}

fn hide(app: &AppHandle) {
    let Some(pill) = app.try_state::<Pill>() else {
        return;
    };
    let hwnd = {
        let mut p = lock(&pill.0);
        p.epoch += 1;
        p.transient = false;
        p.hwnd
    };
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut c_void), SW_HIDE);
        }
        // The page drops its content, so it never flashes on the next show.
        let hidden = ShowEvent {
            kind: "hidden",
            ms: None,
        };
        let _ = app.emit_to(INDICATOR_WINDOW, EV_SHOW, hidden);
    }
}

/// The indication settings changed from `prev` to the shared settings' ones:
/// the pill is hidden, moved and shown again in its current kind (the clock
/// goes on), or previews its new place. Main thread.
pub fn settings_changed(app: &AppHandle, prev: &Indication) {
    let Some(st) = app.try_state::<crate::state::AppState>() else {
        return;
    };
    let next = lock(&st.settings).indication;
    match indication::on_indication_change(prev, &next, phase(app)) {
        Some(Action::HidePill) => hide(app),
        Some(show) => {
            // In the new corner even when it is already showing.
            if let Some(win) = app.get_webview_window(INDICATOR_WINDOW) {
                if pill_available(app) {
                    place(app, &win);
                }
            }
            apply(app, show);
        }
        None => {}
    }
}

/// Where the recording is now, for [`indication::on_indication_change`].
fn phase(app: &AppHandle) -> Phase {
    let progress = app
        .try_state::<Pill>()
        .map_or(Progress::Idle, |p| lock(&p.0).progress);
    match progress {
        Progress::Idle => Phase::Idle,
        Progress::Recording { .. } => Phase::Recording,
        Progress::Finishing { until } => {
            let left = until.saturating_duration_since(Instant::now());
            Phase::Finishing {
                left_secs: left.as_secs_f64().ceil() as u32,
            }
        }
    }
}

/// Shows the window on top without activating it. Tauri's `show()` uses
/// `SW_SHOW`, which would take the focus from the user's window, so the pill
/// is shown and hidden with Win32 calls only.
fn show_inactive(hwnd: isize) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
    let hwnd = HWND(hwnd as *mut c_void);
    if let Err(e) = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) } {
        log::warn!("indicator show: {e}");
    }
}

/// Hides the pill in [`SAFETY_NET`] unless something shows or hides it first.
fn arm_safety_net(app: &AppHandle) {
    let Some(pill) = app.try_state::<Pill>() else {
        return;
    };
    let epoch = lock(&pill.0).epoch;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SAFETY_NET);
        let h = app.clone();
        let _ = app.run_on_main_thread(move || {
            let unchanged = h
                .try_state::<Pill>()
                .is_some_and(|p| lock(&p.0).epoch == epoch);
            if unchanged {
                hide(&h);
            }
        });
    });
}

/// The pill page is done showing "Saved" or the preview. Ignored if the
/// pill shows something else by now.
#[tauri::command]
pub fn indicator_hide(app: AppHandle) {
    let transient = app
        .try_state::<Pill>()
        .is_some_and(|p| lock(&p.0).transient);
    if transient {
        hide(&app);
    }
}

/// Moves and sizes the pill for the active preset's monitor and the chosen
/// corner, in physical pixels.
fn place(app: &AppHandle, win: &tauri::WebviewWindow) {
    let Some(st) = app.try_state::<crate::state::AppState>() else {
        return;
    };
    let s = lock(&st.settings).clone();
    let device = target_device(&s);
    let (work, scale) = match device
        .as_deref()
        .and_then(|d| Some((d, work_area_of_device(d)?)))
    {
        Some((d, work)) => (work, scale_of_device(d)),
        None => {
            let scale = app
                .primary_monitor()
                .ok()
                .flatten()
                .map_or(1.0, |m| m.scale_factor());
            (primary_work_area(), scale)
        }
    };
    let (w, h) = (
        (PILL_W * scale).round() as u32,
        (PILL_H * scale).round() as u32,
    );
    let margin = (MARGIN * scale).round() as i32;
    let (x, y) = indication::pill_position(work, s.indication.overlay_corner, w, h, margin);
    // Moving onto a monitor with another DPI may rescale the window, so the
    // size is set once it is there, then the position again.
    let _ = win.set_position(PhysicalPosition::new(x, y));
    let _ = win.set_size(PhysicalSize::new(w, h));
    let _ = win.set_position(PhysicalPosition::new(x, y));
}

/// What the active preset records.
fn active_target(s: &Settings) -> Option<&PresetTarget> {
    let preset = s.presets.iter().find(|p| Some(p.id) == s.active_preset)?;
    Some(&preset.target)
}

/// GDI device name of the monitor the active preset records, if known.
fn target_device(s: &Settings) -> Option<String> {
    match active_target(s)? {
        PresetTarget::Window {
            exe_name,
            title_contains,
        } => match match_window(exe_name, title_contains, &WinWindowSystem.list_windows()) {
            MatchResult::Unique(id) => device_of_window(id),
            MatchResult::NotFound | MatchResult::Ambiguous(_) => None,
        },
        PresetTarget::Monitor { device_name, .. } | PresetTarget::Region { device_name, .. } => {
            Some(device_name.clone())
        }
    }
}
