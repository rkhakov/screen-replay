//! Tauri commands of the settings window (`ui/index.html`) and the region
//! picker overlay (`ui/region.html`).
use crate::hotkeys::{self, HotkeyStatus};
use crate::platform::{self, WindowSystemImpl};
use crate::state::{lock, sanitize, AppState, RegionPick};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sr_core::i18n::{self, tr, tr_args, Lang};
use sr_core::{
    buffer_memory_estimate_bytes, match_window, suggest_title_part, Command, Indication, Language,
    MatchResult, MonitorInfo, PresetTarget, Rect, Settings, SettingsError, Theme, WindowId,
    WindowInfo, WindowSystem,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::Shortcut;
use tokio::sync::oneshot;

pub const REGION_WINDOW: &str = "region";
/// Event: `bool`, whether a recording (or its tail) is running.
pub const EV_REC_STATE: &str = "rec-state";
/// Event: `Option<PresetId>`, the active preset changed outside the window.
pub const EV_ACTIVE_PRESET: &str = "active-preset";
/// Event: the settings window was opened (the page reloads its data).
pub const EV_WINDOW_SHOWN: &str = "settings-shown";
/// Event: the settings window was closed (hidden); the page closes the
/// preset editor so window snapshots do not stay in memory.
pub const EV_WINDOW_HIDDEN: &str = "settings-hidden";
/// Event to every window: the language changed; pages fetch `get_strings`
/// again and redraw their texts.
pub const EV_LANGUAGE_CHANGED: &str = "language-changed";

/// Window labels and the keys of their titles.
const WINDOW_TITLES: [(&str, &str); 3] = [
    (crate::MAIN_WINDOW, "window.settings"),
    (crate::indicator::INDICATOR_WINDOW, "window.indicator"),
    (REGION_WINDOW, "window.region_picker"),
];

/// Smallest region side, physical pixels (minimum output frame).
const MIN_REGION: u32 = 64;
/// Used for the memory estimate when no monitor is reported.
const FALLBACK_SIZE: (u32, u32) = (1920, 1080);

/// A validation error tagged with the settings field it belongs to:
/// `pre_roll`, `post_roll`, `fps`, `hotkeys` or `presets`. `key` and `args`
/// let the window show it again in another language; `message` is the text
/// in the current one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub field: &'static str,
    pub key: &'static str,
    pub args: BTreeMap<&'static str, String>,
    pub message: String,
}

impl FieldError {
    pub fn new(field: &'static str, key: &'static str, args: &[(&'static str, &str)]) -> Self {
        Self {
            field,
            key,
            args: args.iter().map(|(n, v)| (*n, v.to_string())).collect(),
            message: tr_args(key, args),
        }
    }

    pub fn of(field: &'static str, e: &SettingsError) -> Self {
        Self::new(field, e.key(), &[])
    }
}

/// What `get_strings` returns: the language code and every key's text.
#[derive(Debug, Clone, Serialize)]
pub struct StringsPayload {
    pub lang: String,
    pub strings: BTreeMap<String, String>,
}

pub fn strings_payload(lang: Lang) -> StringsPayload {
    StringsPayload {
        lang: i18n::lang_code(lang).to_string(),
        strings: i18n::strings(lang),
    }
}

/// Why `save_settings` refused: a general `message`, or field errors.
/// `recording`: refused only because a recording runs; the window holds the
/// edit and sends it again afterwards (it may not have heard of the
/// recording yet).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SaveError {
    pub message: Option<String>,
    pub fields: Vec<FieldError>,
    pub recording: bool,
}

impl SaveError {
    fn message(m: impl Into<String>) -> Self {
        Self {
            message: Some(m.into()),
            fields: Vec::new(),
            recording: false,
        }
    }

    fn recording() -> Self {
        Self {
            recording: true,
            ..Self::message(tr("error.recording_locked"))
        }
    }
}

/// An open window for the "+ Window" picker.
#[derive(Debug, Clone, Serialize)]
pub struct WindowEntry {
    #[serde(flatten)]
    pub info: WindowInfo,
    /// Title part proposed for the preset (`suggest_title_part`).
    pub suggested_title: String,
}

/// Snapshot and icon of a window for the picker card, as PNG data URLs.
#[derive(Debug, Clone, Serialize)]
pub struct ThumbnailEntry {
    pub image: Option<String>,
    pub icon: Option<String>,
    pub minimized: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorEntry {
    pub device_name: String,
    /// What the settings window shows for the monitor.
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

/// A rectangle in CSS pixels of the region overlay window.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct CssRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

// ---- pure helpers ----

fn field_of(e: &SettingsError) -> &'static str {
    match e {
        SettingsError::PreRollOutOfRange => "pre_roll",
        SettingsError::PostRollOutOfRange => "post_roll",
        SettingsError::FpsOutOfRange => "fps",
        SettingsError::DuplicateHotkeys | SettingsError::EmptyHotkey => "hotkeys",
    }
}

/// All validation errors of `s`, each tagged with its field. Besides
/// [`Settings::validate`], hotkeys spelled differently but meaning the same
/// keys ("Ctrl+F9" / "Control+F9") count as duplicates, and region presets
/// must fit their monitor (field `presets`).
pub fn field_errors(s: &Settings) -> Vec<FieldError> {
    let mut errors: Vec<FieldError> = sanitize(s.clone())
        .1
        .iter()
        .map(|e| FieldError::of(field_of(e), e))
        .collect();
    if errors.iter().all(|e| e.field != "hotkeys") {
        let h = &s.hotkeys;
        let parsed: Vec<Shortcut> = [&h.start, &h.stop, &h.next_preset]
            .into_iter()
            .filter_map(|k| Shortcut::from_str(k).ok())
            .collect();
        let dup = parsed
            .iter()
            .enumerate()
            .any(|(i, a)| parsed[i + 1..].contains(a));
        if dup {
            errors.push(FieldError::of("hotkeys", &SettingsError::DuplicateHotkeys));
        }
    }
    errors.extend(s.presets.iter().filter_map(|p| match &p.target {
        PresetTarget::Region {
            monitor_width,
            monitor_height,
            rect,
            ..
        } if !region_fits(rect, *monitor_width, *monitor_height) => Some(FieldError::new(
            "presets",
            "error.region_invalid",
            &[("name", &p.name)],
        )),
        _ => None,
    }));
    errors
}

/// Whether `rect` is at least 64×64 and lies fully inside a monitor of
/// `mon_w`×`mon_h` (coordinates relative to its top-left).
pub fn region_fits(rect: &Rect, mon_w: u32, mon_h: u32) -> bool {
    let inside = |pos: i32, len: u32, max: u32| {
        pos >= 0 && pos as u64 + len as u64 <= max as u64 && len >= MIN_REGION
    };
    inside(rect.x, rect.w, mon_w) && inside(rect.y, rect.h, mon_h)
}

/// Makes `active_preset` point at an existing preset: kept if it does,
/// otherwise the first preset (or none when there are no presets).
pub fn fix_active_preset(s: &mut Settings) {
    if s.active().is_none() {
        s.active_preset = s.presets.first().map(|p| p.id);
    }
}

/// Number of windows a preset with these fields would match right now.
pub fn match_count(r: MatchResult) -> usize {
    match r {
        MatchResult::NotFound => 0,
        MatchResult::Unique(_) => 1,
        MatchResult::Ambiguous(n) => n,
    }
}

/// Width and height of the largest monitor (by area).
pub fn largest_monitor(monitors: &[MonitorInfo]) -> (u32, u32) {
    monitors
        .iter()
        .max_by_key(|m| m.width as u64 * m.height as u64)
        .map_or(FALLBACK_SIZE, |m| (m.width, m.height))
}

/// Converts a rectangle in CSS pixels of the overlay (which covers exactly
/// the monitor) to physical pixels relative to the monitor's top-left,
/// clamped to the monitor. `None` when smaller than 64×64 or `dpr` is bad.
pub fn css_to_physical(css: CssRect, dpr: f64, mon_w: u32, mon_h: u32) -> Option<Rect> {
    let finite = [css.x, css.y, css.w, css.h, dpr]
        .iter()
        .all(|v| v.is_finite());
    if !finite || dpr <= 0.0 {
        return None;
    }
    // Scaled and clamped edge, as a pixel index 0..=max.
    let edge = |v: f64, max: u32| (v * dpr).round().clamp(0.0, max as f64) as u32;
    let (x0, x1) = (css.x.min(css.x + css.w), css.x.max(css.x + css.w));
    let (y0, y1) = (css.y.min(css.y + css.h), css.y.max(css.y + css.h));
    let (left, right) = (edge(x0, mon_w), edge(x1, mon_w));
    let (top, bottom) = (edge(y0, mon_h), edge(y1, mon_h));
    let (w, h) = (right - left, bottom - top);
    (w >= MIN_REGION && h >= MIN_REGION).then_some(Rect {
        x: left as i32,
        y: top as i32,
        w,
        h,
    })
}

/// Puts new indication, theme and language into `s`, leaving every other
/// field alone.
pub fn merge_ui_settings(
    s: &mut Settings,
    indication: Indication,
    theme: Theme,
    language: Language,
) {
    s.indication = indication;
    s.theme = theme;
    s.language = language;
}

/// The window theme for `t`; `None` follows Windows.
pub fn theme_to_tauri(t: Theme) -> Option<tauri::Theme> {
    match t {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    }
}

/// Stores indication, theme and language in the shared settings and the
/// settings file. Allowed while recording: none is used by the engine, which
/// is not told.
pub fn store_ui_settings(
    state: &AppState,
    indication: Indication,
    theme: Theme,
    language: Language,
) -> Result<(), String> {
    let mut s = lock(&state.settings).clone();
    merge_ui_settings(&mut s, indication, theme, language);
    s.save(&state.settings_path)
        .map_err(|e| tr_args("error.save_settings", &[("error", &e.to_string())]))?;
    *lock(&state.settings) = s;
    Ok(())
}

/// Applies the theme to every open window (settings, pill, region picker).
pub fn apply_theme(app: &AppHandle, theme: Theme) {
    for w in app.webview_windows().values() {
        if let Err(e) = w.set_theme(theme_to_tauri(theme)) {
            log::warn!("set theme of {}: {e}", w.label());
        }
    }
}

/// Switches the app to `language` when it resolves to another language:
/// the tray menu, the window titles and the open pages follow at once.
/// Notices use the new language from now on. Call on the main thread.
pub fn apply_language(app: &AppHandle, language: Language) {
    let lang = crate::state::resolve_lang(language);
    if lang == i18n::lang() {
        return;
    }
    i18n::set_lang(lang);
    crate::tray::refresh(app);
    set_window_titles(app);
    if let Err(e) = app.emit(EV_LANGUAGE_CHANGED, ()) {
        log::warn!("emit {EV_LANGUAGE_CHANGED}: {e}");
    }
}

/// Sets the title of each open window in the current language.
pub fn set_window_titles(app: &AppHandle) {
    for (label, key) in WINDOW_TITLES {
        if let Some(w) = app.get_webview_window(label) {
            if let Err(e) = w.set_title(&tr(key)) {
                log::warn!("set title of {label}: {e}");
            }
        }
    }
}

// ---- commands ----

/// Every UI text in the current language, for the pages' `t()`.
#[tauri::command]
pub fn get_strings() -> StringsPayload {
    strings_payload(i18n::lang())
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    lock(&state.settings).clone()
}

#[tauri::command]
pub fn get_hotkey_status(state: State<'_, AppState>) -> HotkeyStatus {
    lock(&state.hotkey_status).clone()
}

/// Whether a recording (or its tail) is running.
#[tauri::command]
pub fn get_state(state: State<'_, AppState>) -> bool {
    state.recording.load(Ordering::SeqCst)
}

/// Validates and applies new settings. Returns the hotkeys that could not be
/// registered.
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    s: Settings,
) -> Result<HotkeyStatus, SaveError> {
    let mut s = s;
    if state.recording.load(Ordering::SeqCst) {
        return Err(SaveError::recording());
    }
    let fields = field_errors(&s);
    if !fields.is_empty() {
        return Err(SaveError {
            message: None,
            fields,
            recording: false,
        });
    }
    fix_active_preset(&mut s);
    let prev_indication = lock(&state.settings).indication;
    s.save(&state.settings_path).map_err(|e| {
        SaveError::message(tr_args("error.save_settings", &[("error", &e.to_string())]))
    })?;
    *lock(&state.settings) = s.clone();
    let _ = state.tx.send(Command::SettingsChanged(s.clone()));
    let status = hotkeys::apply(&app, &s.hotkeys);
    *lock(&state.hotkey_status) = status.clone();
    crate::apply_autostart(&app, s.autostart);
    crate::indicator::settings_changed(&app, &prev_indication);
    crate::tray::refresh(&app);
    Ok(status)
}

/// Saves the indication, theme and language settings. Unlike
/// [`save_settings`], works during a recording: the pill, toasts, sounds and
/// texts read them live.
#[tauri::command]
pub fn save_ui_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    indication: Indication,
    theme: Theme,
    language: Language,
) -> Result<(), String> {
    let prev_indication = lock(&state.settings).indication;
    store_ui_settings(&state, indication, theme, language)?;
    apply_theme(&app, theme);
    apply_language(&app, language);
    crate::indicator::settings_changed(&app, &prev_indication);
    Ok(())
}

/// Path of the diagnostics log, shown in the settings window.
#[tauri::command]
pub fn get_log_path(state: State<'_, AppState>) -> PathBuf {
    log_dir(&state).map_or_else(PathBuf::new, |d| crate::logfile::log_path(&d))
}

/// Opens the folder of the diagnostics log in Explorer or Finder, with the
/// log selected when it exists.
#[tauri::command]
pub fn open_log_folder(state: State<'_, AppState>) -> Result<(), String> {
    let dir = log_dir(&state).ok_or_else(|| tr("error.log_folder_not_found"))?;
    let log = crate::logfile::log_path(&dir);
    let opened = if log.is_file() {
        platform::reveal_file(&log)
    } else {
        std::fs::create_dir_all(&dir)
            .map_err(|e| tr_args("error.open_folder", &[("error", &e.to_string())]))?;
        platform::open_folder(&platform::explorer_path(&dir))
    };
    opened.map_err(|e| tr_args("error.open_explorer", &[("error", &e.to_string())]))
}

/// Whether the OS lets the app record the screen (always true on Windows).
#[tauri::command]
pub fn get_capture_permission() -> bool {
    platform::screen_capture_allowed()
}

/// Opens the system pane where the screen recording permission is granted.
#[tauri::command]
pub fn open_capture_settings() -> Result<(), String> {
    platform::open_privacy_settings()
        .map_err(|e| tr_args("error.open_settings", &[("error", &e.to_string())]))
}

/// Restarts the app: a granted permission applies only to a new process.
#[tauri::command]
pub fn restart_app(app: AppHandle) {
    // Commands without `async` run on the main thread, where `restart()`
    // would skip `RunEvent::Exit` and the app's shutdown; this one goes
    // through the event loop.
    app.request_restart();
}

/// The log lives next to the settings file.
fn log_dir(state: &AppState) -> Option<PathBuf> {
    state.settings_path.parent().map(PathBuf::from)
}

#[tauri::command]
pub async fn list_windows() -> Vec<WindowEntry> {
    WindowSystemImpl::default()
        .list_windows()
        .into_iter()
        .map(|info| WindowEntry {
            suggested_title: suggest_title_part(&info.title),
            info,
        })
        .collect()
}

/// Snapshot and icon of window `id` (as `list_windows` returned it), or
/// `None` if it no longer exists. Runs off the async runtime.
#[tauri::command]
pub async fn window_thumbnail(id: isize) -> Option<ThumbnailEntry> {
    tauri::async_runtime::spawn_blocking(move || {
        platform::window_thumbnail(WindowId(id)).map(|t| ThumbnailEntry {
            image: t.image_png.as_deref().map(png_data_url),
            icon: t.icon_png.as_deref().map(png_data_url),
            minimized: t.minimized,
        })
    })
    .await
    .unwrap_or_else(|e| {
        log::warn!("window_thumbnail task failed: {e}");
        None
    })
}

/// Snapshot of monitor `device_name` as a PNG data URL, or `None` if it is
/// not connected or the snapshot failed. Runs off the async runtime.
#[tauri::command]
pub async fn monitor_thumbnail(device_name: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        platform::monitor_thumbnail(&device_name).map(|png| png_data_url(&png))
    })
    .await
    .unwrap_or_else(|e| {
        log::warn!("monitor_thumbnail task failed: {e}");
        None
    })
}

fn png_data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", BASE64.encode(png))
}

#[tauri::command]
pub async fn count_matches(exe: String, title: String) -> usize {
    match_count(match_window(
        &exe,
        &title,
        &WindowSystemImpl::default().list_windows(),
    ))
}

#[tauri::command]
pub fn list_monitors() -> Vec<MonitorEntry> {
    WindowSystemImpl::default()
        .monitors()
        .into_iter()
        .map(|m| MonitorEntry {
            label: platform::monitor_label(&m),
            device_name: m.device_name,
            width: m.width,
            height: m.height,
            x: m.x,
            y: m.y,
        })
        .collect()
}

/// Approximate pre-roll buffer size in bytes, for the largest monitor.
#[tauri::command]
pub fn memory_estimate(fps: u32, pre_secs: u32) -> u64 {
    let (w, h) = largest_monitor(&WindowSystemImpl::default().monitors());
    buffer_memory_estimate_bytes(w, h, fps, pre_secs)
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<PathBuf> {
    let (tx, rx) = oneshot::channel();
    let mut dialog = app.dialog().file().set_title(tr("dialog.output_folder"));
    if let Some(st) = app.try_state::<AppState>() {
        let dir = lock(&st.settings).output_dir.clone();
        if dir.is_dir() {
            dialog = dialog.set_directory(dir);
        }
    }
    if let Some(w) = app.get_webview_window(crate::MAIN_WINDOW) {
        dialog = dialog.set_parent(&w);
    }
    dialog.pick_folder(move |p| {
        let _ = tx.send(p);
    });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

/// Opens the region overlay on monitor `device_name` and waits for the user:
/// the selected rectangle (physical pixels, relative to the monitor), or
/// `None` when cancelled.
#[tauri::command]
pub async fn pick_region(app: AppHandle, device_name: String) -> Result<Option<Rect>, String> {
    let mon = WindowSystemImpl::default()
        .monitors()
        .into_iter()
        .find(|m| m.device_name == device_name)
        .ok_or_else(|| tr("error.monitor_not_found"))?;
    let st = app.state::<AppState>();
    let theme = theme_to_tauri(lock(&st.settings).theme);
    let (tx, rx) = oneshot::channel();
    {
        let mut pick = lock(&st.region_pick);
        if pick.is_some() {
            return Err(tr("error.region_picker_open"));
        }
        *pick = Some(RegionPick {
            tx,
            width: mon.width,
            height: mon.height,
        });
    }
    let built =
        WebviewWindowBuilder::new(&app, REGION_WINDOW, WebviewUrl::App("region.html".into()))
            .title(tr("window.region_picker"))
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .theme(theme)
            .visible(false)
            .build();
    let win = match built {
        Ok(w) => w,
        Err(e) => {
            lock(&st.region_pick).take();
            return Err(tr_args(
                "error.open_region_picker",
                &[("error", &e.to_string())],
            ));
        }
    };
    // Position first: moving onto a monitor with another DPI may rescale the
    // window, so the size is set once it is there.
    let scale = platform::scale_of_device(&mon.device_name);
    platform::move_window(&win, mon.x, mon.y, scale);
    platform::resize_window(&win, mon.width, mon.height, scale);
    // The settings window is hidden so the area under it can be selected.
    let main = app
        .get_webview_window(crate::MAIN_WINDOW)
        .filter(|m| m.is_visible().unwrap_or(false));
    if let Some(m) = &main {
        let _ = m.hide();
    }
    let _ = win.show();
    let _ = win.set_focus();

    let result = rx.await.unwrap_or(None);

    let _ = win.destroy();
    if let Some(m) = &main {
        let _ = m.show();
        let _ = m.set_focus();
    }
    Ok(result)
}

/// Called by the overlay: `rect` in CSS pixels, or `None` to cancel. Returns
/// `false` when the rectangle is too small (the overlay stays open).
#[tauri::command]
pub fn region_done(state: State<'_, AppState>, rect: Option<CssRect>, dpr: f64) -> bool {
    let mut pick = lock(&state.region_pick);
    let Some(p) = pick.as_ref() else {
        return true;
    };
    let answer = match rect {
        None => None,
        Some(css) => match css_to_physical(css, dpr, p.width, p.height) {
            Some(r) => Some(r),
            None => return false,
        },
    };
    if let Some(p) = pick.take() {
        let _ = p.tx.send(answer);
    }
    true
}

/// The overlay window went away (e.g. Alt+F4): cancels a pending pick.
pub fn region_closed(app: &AppHandle) {
    if let Some(st) = app.try_state::<AppState>() {
        if let Some(p) = lock(&st.region_pick).take() {
            let _ = p.tx.send(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sr_core::i18n::Lang;
    use sr_core::{Corner, Language, Preset};
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::{mpsc, Arc, Mutex};

    #[test]
    fn capture_permission_is_the_platform_answer() {
        assert_eq!(get_capture_permission(), platform::screen_capture_allowed());
    }

    fn ui_indication() -> Indication {
        Indication {
            overlay: false,
            overlay_corner: Corner::BottomLeft,
            notify_start: false,
            notify_stop: true,
            notify_saved: false,
            sounds: true,
        }
    }

    #[test]
    fn merge_ui_settings_changes_only_indication_theme_and_language() {
        let before = Settings {
            presets: vec![monitor_preset()],
            fps: 24,
            pre_roll_secs: 7,
            ..Settings::default()
        };
        let mut s = before.clone();
        merge_ui_settings(&mut s, ui_indication(), Theme::Dark, Language::Ru);
        assert_eq!(s.indication, ui_indication());
        assert_eq!(s.theme, Theme::Dark);
        assert_eq!(s.language, Language::Ru);
        let expected = Settings {
            indication: ui_indication(),
            theme: Theme::Dark,
            language: Language::Ru,
            ..before
        };
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
    }

    #[test]
    fn theme_maps_to_window_theme() {
        assert_eq!(theme_to_tauri(Theme::System), None);
        assert_eq!(theme_to_tauri(Theme::Light), Some(tauri::Theme::Light));
        assert_eq!(theme_to_tauri(Theme::Dark), Some(tauri::Theme::Dark));
    }

    #[test]
    fn ui_settings_saved_while_recording_without_telling_the_engine() {
        let dir = std::env::temp_dir().join(format!("sr-ui-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("settings.json");
        let (tx, rx) = mpsc::channel();
        let current = Settings {
            fps: 24,
            ..Settings::default()
        };
        let state = AppState {
            tx,
            settings: Arc::new(Mutex::new(current.clone())),
            settings_path: path.clone(),
            recording: Arc::new(AtomicBool::new(true)),
            rec_state: Arc::new(Mutex::new(sr_core::RecState::Recording)),
            engine: Mutex::new(None),
            watcher: Mutex::new(None),
            hotkey_status: Mutex::new(Default::default()),
            region_pick: Mutex::new(None),
        };

        store_ui_settings(&state, ui_indication(), Theme::Light, Language::En).unwrap();

        let shared = lock(&state.settings).clone();
        assert_eq!(shared.indication, ui_indication());
        assert_eq!(shared.theme, Theme::Light);
        assert_eq!(shared.language, Language::En);
        assert_eq!(shared.fps, 24);
        let on_disk = Settings::load(&path);
        assert_eq!(on_disk.indication, ui_indication());
        assert_eq!(on_disk.theme, Theme::Light);
        assert_eq!(on_disk.language, Language::En);
        assert_eq!(on_disk.fps, 24);
        assert!(rx.try_recv().is_err(), "the engine is not told");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn field_names(s: &Settings) -> Vec<&'static str> {
        field_errors(s).iter().map(|e| e.field).collect()
    }

    #[test]
    fn valid_settings_have_no_field_errors() {
        assert!(field_errors(&Settings::default()).is_empty());
    }

    #[test]
    fn every_error_is_tagged_with_its_field() {
        let s = Settings {
            pre_roll_secs: 301,
            post_roll_secs: 400,
            fps: 0,
            ..Settings::default()
        };
        let errors = field_errors(&s);
        assert_eq!(
            errors,
            vec![
                FieldError::of("pre_roll", &SettingsError::PreRollOutOfRange),
                FieldError::of("post_roll", &SettingsError::PostRollOutOfRange),
                FieldError::of("fps", &SettingsError::FpsOutOfRange),
            ]
        );

        let mut s = Settings::default();
        s.hotkeys.stop = s.hotkeys.start.clone();
        assert_eq!(field_names(&s), ["hotkeys"]);
        let mut s = Settings::default();
        s.hotkeys.stop = "".into();
        assert_eq!(field_errors(&s)[0].message, tr("error.empty_hotkey"));
    }

    #[test]
    fn same_keys_spelled_differently_are_duplicates() {
        let mut s = Settings::default();
        s.hotkeys.start = "Ctrl+Shift+F9".into();
        s.hotkeys.stop = "Shift+Control+F9".into();
        assert_eq!(
            field_errors(&s),
            vec![FieldError::of("hotkeys", &SettingsError::DuplicateHotkeys)]
        );
        // Unparsable strings are not duplicates of anything here; they are
        // reported by registration as invalid.
        let mut s = Settings::default();
        s.hotkeys.stop = "Ctrl+Nonsense".into();
        s.hotkeys.next_preset = "Alt+Nonsense".into();
        assert!(field_errors(&s).is_empty());
    }

    #[test]
    fn window_entry_id_serializes_as_a_number() {
        let entry = WindowEntry {
            info: WindowInfo {
                id: WindowId(4242),
                exe_name: "a.exe".into(),
                title: "A".into(),
            },
            suggested_title: "A".into(),
        };
        assert_eq!(serde_json::to_value(&entry).unwrap()["id"], 4242);
    }

    #[test]
    fn thumbnail_entry_serializes_for_the_ui() {
        let v = serde_json::to_value(ThumbnailEntry {
            image: None,
            icon: Some("data:image/png;base64,AA==".into()),
            minimized: true,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "image": null,
                "icon": "data:image/png;base64,AA==",
                "minimized": true
            })
        );
    }

    #[test]
    fn png_data_url_has_png_prefix() {
        let url = png_data_url(&[1, 2, 3]);
        assert!(url.starts_with("data:image/png;base64,"), "{url}");
        assert_eq!(url, "data:image/png;base64,AQID");
    }

    #[test]
    fn save_error_serializes_for_the_ui() {
        let e = SaveError {
            message: None,
            fields: vec![FieldError::new(
                "presets",
                "error.region_invalid",
                &[("name", "Game")],
            )],
            recording: false,
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["message"], serde_json::Value::Null);
        assert_eq!(v["recording"], false);
        // The key and args let the window show the error in a new language.
        assert_eq!(
            v["fields"][0],
            serde_json::json!({
                "field": "presets",
                "key": "error.region_invalid",
                "args": { "name": "Game" },
                "message": tr_args("error.region_invalid", &[("name", "Game")]),
            })
        );
    }

    #[test]
    fn refusal_during_recording_is_flagged_for_the_ui() {
        let v = serde_json::to_value(SaveError::recording()).unwrap();
        assert_eq!(v["recording"], true);
        assert_eq!(v["message"], tr("error.recording_locked"));
        assert_eq!(v["fields"], serde_json::json!([]));
        assert_eq!(
            serde_json::to_value(SaveError::message("x")).unwrap()["recording"],
            false
        );
    }

    fn r(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn region_fits_inside_monitor_only() {
        assert!(region_fits(&r(0, 0, 1920, 1080), 1920, 1080));
        assert!(region_fits(&r(1856, 1016, 64, 64), 1920, 1080));
        assert!(!region_fits(&r(1857, 0, 64, 64), 1920, 1080));
        assert!(!region_fits(&r(0, 1017, 64, 64), 1920, 1080));
        assert!(!region_fits(&r(-1, 0, 100, 100), 1920, 1080));
        assert!(!region_fits(&r(0, -5, 100, 100), 1920, 1080));
        assert!(!region_fits(&r(0, 0, 63, 100), 1920, 1080));
        assert!(!region_fits(&r(0, 0, 100, 63), 1920, 1080));
        assert!(!region_fits(&r(i32::MAX, 0, u32::MAX, 100), 1920, 1080));
    }

    #[test]
    fn region_outside_its_monitor_is_a_presets_error() {
        let region = |name: &str, rect: Rect| Preset {
            id: uuid::Uuid::new_v4(),
            name: name.into(),
            target: PresetTarget::Region {
                device_name: "d".into(),
                monitor_width: 1920,
                monitor_height: 1080,
                rect,
            },
        };
        let mut s = Settings {
            presets: vec![
                region("Good", r(100, 100, 640, 480)),
                region("Old", r(2000, 1200, 640, 480)),
                monitor_preset(),
            ],
            ..Settings::default()
        };
        let errors = field_errors(&s);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].field, "presets");
        assert_eq!(
            errors[0].message,
            tr_args("error.region_invalid", &[("name", "Old")])
        );

        s.presets.remove(1);
        assert!(field_errors(&s).is_empty());
    }

    fn monitor_preset() -> Preset {
        Preset {
            id: uuid::Uuid::new_v4(),
            name: "m".into(),
            target: PresetTarget::Monitor {
                device_name: "d".into(),
                width: 1,
                height: 1,
            },
        }
    }

    #[test]
    fn active_preset_fixed_to_existing() {
        let (a, b) = (monitor_preset(), monitor_preset());
        let mut s = Settings {
            presets: vec![a.clone(), b.clone()],
            active_preset: Some(b.id),
            ..Settings::default()
        };
        fix_active_preset(&mut s);
        assert_eq!(s.active_preset, Some(b.id));

        s.active_preset = Some(uuid::Uuid::new_v4());
        fix_active_preset(&mut s);
        assert_eq!(s.active_preset, Some(a.id));

        s.active_preset = None;
        fix_active_preset(&mut s);
        assert_eq!(s.active_preset, Some(a.id));

        s.presets.clear();
        fix_active_preset(&mut s);
        assert_eq!(s.active_preset, None);
    }

    #[test]
    fn match_count_per_result() {
        assert_eq!(match_count(MatchResult::NotFound), 0);
        assert_eq!(match_count(MatchResult::Unique(WindowId(5))), 1);
        assert_eq!(match_count(MatchResult::Ambiguous(3)), 3);
    }

    fn mon(w: u32, h: u32) -> MonitorInfo {
        MonitorInfo {
            device_name: "d".into(),
            width: w,
            height: h,
            x: 0,
            y: 0,
        }
    }

    #[test]
    fn largest_monitor_by_area() {
        assert_eq!(
            largest_monitor(&[mon(1920, 1080), mon(2560, 1440), mon(3440, 900)]),
            (2560, 1440)
        );
        assert_eq!(largest_monitor(&[]), FALLBACK_SIZE);
    }

    fn css(x: f64, y: f64, w: f64, h: f64) -> CssRect {
        CssRect { x, y, w, h }
    }

    #[test]
    fn css_rect_scaled_to_physical() {
        assert_eq!(
            css_to_physical(css(10.0, 20.0, 100.0, 50.0), 1.5, 2560, 1440),
            Some(Rect {
                x: 15,
                y: 30,
                w: 150,
                h: 75
            })
        );
        assert_eq!(
            css_to_physical(css(0.0, 0.0, 64.0, 64.0), 1.0, 1920, 1080),
            Some(Rect {
                x: 0,
                y: 0,
                w: 64,
                h: 64
            })
        );
    }

    #[test]
    fn css_rect_normalized_and_clamped() {
        // Dragged up-left and past the monitor edges.
        assert_eq!(
            css_to_physical(css(1000.0, 600.0, -1100.0, -700.0), 2.0, 1920, 1080),
            Some(Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080
            })
        );
        assert_eq!(
            css_to_physical(css(900.0, 500.0, 200.0, 200.0), 2.0, 1920, 1080),
            Some(Rect {
                x: 1800,
                y: 1000,
                w: 120,
                h: 80
            })
        );
    }

    #[test]
    fn small_or_bad_rect_rejected() {
        assert_eq!(
            css_to_physical(css(0.0, 0.0, 63.0, 100.0), 1.0, 1920, 1080),
            None
        );
        assert_eq!(
            css_to_physical(css(0.0, 0.0, 100.0, 40.0), 1.5, 1920, 1080),
            None
        );
        // Mostly outside the monitor: what is left is too small.
        assert_eq!(
            css_to_physical(css(1900.0, 0.0, 300.0, 300.0), 1.0, 1920, 1080),
            None
        );
        assert_eq!(
            css_to_physical(css(0.0, 0.0, 100.0, 100.0), 0.0, 1920, 1080),
            None
        );
        assert_eq!(
            css_to_physical(css(0.0, 0.0, 100.0, 100.0), f64::NAN, 1920, 1080),
            None
        );
        assert_eq!(
            css_to_physical(css(f64::NAN, 0.0, 100.0, 100.0), 1.0, 1920, 1080),
            None
        );
    }

    // ---- localization ----

    fn en_map() -> BTreeMap<String, String> {
        serde_json::from_str(include_str!("../../../locales/en.json")).unwrap()
    }

    #[test]
    fn strings_payload_has_lang_and_every_key() {
        let v = serde_json::to_value(strings_payload(Lang::Ru)).unwrap();
        let mut fields: Vec<&String> = v.as_object().unwrap().keys().collect();
        fields.sort();
        assert_eq!(fields, ["lang", "strings"]);
        assert_eq!(v["lang"], "ru");
        let strings = v["strings"].as_object().unwrap();
        // Platform overrides (`<key>@macos`) are folded into their base keys.
        let en = en_map();
        let base: Vec<_> = en.keys().filter(|k| !k.ends_with("@macos")).collect();
        for key in &base {
            assert!(strings.contains_key(*key), "missing {key}");
        }
        assert_eq!(strings.len(), base.len());
    }

    #[test]
    fn settings_error_keys_exist() {
        let en = en_map();
        for e in [
            SettingsError::PreRollOutOfRange,
            SettingsError::PostRollOutOfRange,
            SettingsError::FpsOutOfRange,
            SettingsError::DuplicateHotkeys,
            SettingsError::EmptyHotkey,
        ] {
            assert!(en.contains_key(e.key()), "unknown key {}", e.key());
            assert_ne!(e.to_string(), e.key());
        }
    }

    #[test]
    fn window_title_keys_exist() {
        let en = en_map();
        for (_, key) in WINDOW_TITLES {
            assert!(en.contains_key(key), "unknown key {key}");
        }
    }

    /// Files under `dir` (recursively) with one of `exts`.
    fn files(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, exts, out);
            } else if path
                .extension()
                .is_some_and(|e| exts.iter().any(|x| e == *x))
            {
                out.push(path);
            }
        }
    }

    const KEY_AREAS: [&str; 7] = [
        "ui.",
        "error.",
        "window.",
        "settings.",
        "notice.",
        "tray.",
        "dialog.",
    ];

    /// Every quoted literal of `text` that looks like a locale key: an area
    /// prefix followed only by `[a-z0-9_.]`. Catches `data-i18n*="…"`,
    /// `t('…')` and keys kept in tables.
    fn quoted_keys(text: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for line in text.lines() {
            let mut rest = line;
            while let Some(i) = rest.find(['\'', '"']) {
                let q = rest.as_bytes()[i] as char;
                let after = &rest[i + 1..];
                let Some(end) = after.find(q) else { break };
                let lit = &after[..end];
                let keyish = KEY_AREAS.iter().any(|a| lit.starts_with(a))
                    && lit
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.".contains(c));
                if keyish {
                    keys.push(lit.to_string());
                }
                rest = &after[end + 1..];
            }
        }
        keys
    }

    /// The literal first argument of every `tr(…)` / `tr_args(…)` call,
    /// with any whitespace or newlines before the opening quote.
    fn tr_keys(text: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for pat in ["tr(", "tr_args("] {
            for (i, _) in text.match_indices(pat) {
                let before = text[..i].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let Some(arg) = text[i + pat.len()..].trim_start().strip_prefix('"') else {
                    continue;
                };
                keys.push(arg[..arg.find('"').unwrap()].to_string());
            }
        }
        keys
    }

    #[test]
    fn quoted_keys_found() {
        let html = r#"<b data-i18n="ui.a.b">x</b> t('ui.c', { n }) "settings/core.js" 'error.x_y'"#;
        assert_eq!(quoted_keys(html), ["ui.a.b", "ui.c", "error.x_y"]);
        assert_eq!(
            tr_keys(r#"tr("tray.quit") + tr_args("error.x", &[]) + str("no") + tr(key)"#),
            ["tray.quit", "error.x"]
        );
        assert_eq!(
            tr_keys("tr(\n    \"ui.a\",\n) + tr_args( \"ui.b\", &[])"),
            ["ui.a", "ui.b"]
        );
    }

    /// A key mistyped in the pages or the Rust code would show as the key.
    #[test]
    fn every_key_used_exists_in_en_json() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let en = en_map();
        let mut missing = Vec::new();

        let mut ui = Vec::new();
        files(&root.join("../ui"), &["html", "js"], &mut ui);
        assert!(ui.len() >= 5, "UI files not found");
        let mut rust = Vec::new();
        files(&root.join("src"), &["rs"], &mut rust);
        files(&root.join("../../crates/core/src"), &["rs"], &mut rust);

        let mut seen = 0;
        for (paths, scan) in [
            (&ui, quoted_keys as fn(&str) -> Vec<String>),
            (&rust, tr_keys),
        ] {
            for path in paths {
                let text = std::fs::read_to_string(path).unwrap();
                // Rust tests may look up missing keys on purpose.
                let code = text.split("#[cfg(test)]").next().unwrap();
                for key in scan(code) {
                    seen += 1;
                    if !en.contains_key(&key) {
                        missing.push(format!("{}: {key}", path.display()));
                    }
                }
            }
        }
        assert!(seen > 100, "only {seen} keys found");
        assert!(missing.is_empty(), "unknown keys:\n{}", missing.join("\n"));
    }
}
