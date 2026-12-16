//! Screen Replay tray application: wires the sr-core engine to the platform
//! implementations (see [`platform`]), the tray menu and global hotkeys.
// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod hotkeys;
mod indication;
mod indicator;
mod logfile;
mod platform;
mod state;
mod tray;

use indicator::AppNotifier;
use platform::{create_encoder, new_capture, new_notifier, watch_windows, WindowSystemImpl};
use sr_core::{spawn_engine, Command, EngineDeps, Notice, Notifier, RecState, StdFiles};
use state::{lock, AppState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

pub const MAIN_WINDOW: &str = "main";

fn main() {
    if let Some(dir) = state::settings_path().parent() {
        logfile::init(dir);
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{info}");
        default_hook(info);
    }));
    tauri::Builder::default()
        // Must be the first plugin: a second launch exits before anything else runs.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show_settings(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(hotkeys::on_shortcut)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::get_strings,
            commands::get_hotkey_status,
            commands::get_state,
            commands::save_settings,
            commands::save_ui_settings,
            commands::get_log_path,
            commands::get_capture_permission,
            commands::open_capture_settings,
            commands::restart_app,
            commands::open_log_folder,
            commands::list_windows,
            commands::window_thumbnail,
            commands::count_matches,
            commands::list_monitors,
            commands::monitor_thumbnail,
            commands::memory_estimate,
            commands::pick_folder,
            commands::pick_region,
            commands::region_done,
            indicator::indicator_hide,
        ])
        .setup(|app| {
            // A menu-bar app: no Dock icon, no app menu.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            setup(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, ev| match ev {
            // The settings window only hides; the app lives in the tray.
            WindowEvent::CloseRequested { api, .. } if window.label() == MAIN_WINDOW => {
                api.prevent_close();
                let _ = window.hide();
                let _ = window.emit(commands::EV_WINDOW_HIDDEN, ());
            }
            WindowEvent::Destroyed if window.label() == commands::REGION_WINDOW => {
                commands::region_closed(window.app_handle())
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building the Tauri application")
        .run(|app, ev| match ev {
            // Only "Exit" (app.exit) ends the app, never a closed window.
            RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            RunEvent::Exit => shutdown(app),
            _ => {}
        });
}

fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let settings_path = state::settings_path();
    let settings = state::load_settings(&settings_path);
    // Before the tray, any window or any notice is built.
    sr_core::i18n::set_lang(state::resolve_lang(settings.language));
    let shared = Arc::new(Mutex::new(settings.clone()));
    let recording = Arc::new(AtomicBool::new(false));
    let rec_state = Arc::new(Mutex::new(RecState::NoTarget));
    let notifier = Arc::new(AppNotifier::new(
        app.clone(),
        shared.clone(),
        new_notifier(),
    ));
    // Before the engine starts, so the first recording finds the pill.
    indicator::create(app);
    commands::apply_theme(app, settings.theme);

    let deps = EngineDeps {
        capture: {
            // Read at pipeline start, so a new fps applies to the next pipeline.
            let s = shared.clone();
            Box::new(move || new_capture(lock(&s).fps))
        },
        encoder: Box::new(create_encoder),
        windows: Arc::new(WindowSystemImpl::default()),
        notifier: notifier.clone(),
        files: Box::new(StdFiles),
        now_local: Box::new(|| chrono::Local::now().naive_local()),
        on_state: {
            let (app, recording, rec_state, notifier) = (
                app.clone(),
                recording.clone(),
                rec_state.clone(),
                notifier.clone(),
            );
            Box::new(move |st| {
                let is_recording = tray::is_recording(st);
                recording.store(is_recording, Ordering::SeqCst);
                let prev = std::mem::replace(&mut *lock(&rec_state), st);
                // The window first: it must know of the recording before a
                // save it sends can be refused for it.
                let _ = app.emit(commands::EV_REC_STATE, is_recording);
                notifier.on_state(prev, st);
                let h = app.clone();
                let _ = app.run_on_main_thread(move || tray::refresh(&h));
            })
        },
        on_settings: {
            let app = app.clone();
            Box::new(move |s| {
                let (s, h) = (s.clone(), app.clone());
                let _ = app.run_on_main_thread(move || settings_changed_by_engine(&h, s));
            })
        },
    };
    let (tx, engine) = spawn_engine(deps, settings.clone());

    let watcher = {
        let tx = tx.clone();
        match watch_windows(move || {
            let _ = tx.send(Command::WindowsChanged);
        }) {
            Ok(h) => Some(h),
            Err(e) => {
                log::warn!("window watcher unavailable, no auto-rebind: {e}");
                None
            }
        }
    };

    app.manage(AppState {
        tx,
        settings: shared,
        settings_path,
        recording,
        rec_state,
        engine: Mutex::new(Some(engine)),
        watcher: Mutex::new(watcher),
        hotkey_status: Mutex::new(Default::default()),
        region_pick: Mutex::new(None),
    });
    // Only now: the pages invoke commands that need `AppState` as they load.
    for conf in &app.config().app.windows {
        tauri::WebviewWindowBuilder::from_config(app, conf)?.build()?;
    }
    // The config holds the English title; this one follows the language.
    commands::set_window_titles(app);

    // Once per start: the system prompt appears only when it was not decided.
    if !platform::screen_capture_allowed() {
        platform::request_screen_capture();
    }

    tray::create(app)?;
    apply_autostart(app, settings.autostart);
    let status = hotkeys::apply(app, &settings.hotkeys);
    // Unparsable ones (only from a hand-edited file) are shown in the
    // settings window, not toasted as "busy".
    if !status.busy.is_empty() {
        notifier.notify(&Notice::HotkeyBusy(status.busy.join(", ")));
    }
    *lock(&app.state::<AppState>().hotkey_status) = status;
    if settings.presets.is_empty() {
        // First run (or every preset deleted): nothing to record yet.
        show_settings(app);
    }
    Ok(())
}

/// The engine switched the active preset: take it over, persist and show it.
fn settings_changed_by_engine(app: &AppHandle, engine: sr_core::Settings) {
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };
    let merged = {
        let mut s = lock(&st.settings);
        state::merge_active_preset(&mut s, &engine).then(|| s.clone())
    };
    if let Some(s) = merged {
        if let Err(e) = s.save(&st.settings_path) {
            log::warn!("save settings: {e}");
        }
        let _ = app.emit(commands::EV_ACTIVE_PRESET, s.active_preset);
    }
    tray::refresh(app);
}

/// Registers or removes the autostart entry to match the settings.
pub fn apply_autostart(app: &AppHandle, enabled: bool) {
    let al = app.autolaunch();
    let result = match (enabled, al.is_enabled()) {
        (true, Ok(false)) => al.enable(),
        (true, Ok(true)) if platform::autostart_is_stale(&app.package_info().name) => al.enable(),
        (false, Ok(true)) => al.disable(),
        (_, Ok(_)) => Ok(()),
        (_, Err(e)) => Err(e),
    };
    if let Err(e) = result {
        log::warn!("autostart: {e}");
    }
}

/// Shows and focuses the settings window. When it was hidden (closed), the
/// page reloads its data; unsaved edits in an open window are kept.
pub fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN_WINDOW) {
        let was_hidden = !w.is_visible().unwrap_or(false);
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        if was_hidden {
            let _ = w.emit(commands::EV_WINDOW_SHOWN, ());
        }
    }
}

/// Stops the engine (finishing an open file) and the window watcher. Safe to
/// call more than once.
pub fn shutdown(app: &AppHandle) {
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };
    if let Some(engine) = lock(&st.engine).take() {
        let _ = st.tx.send(Command::Shutdown);
        if engine.join().is_err() {
            log::error!("engine thread panicked");
        }
    }
    drop(lock(&st.watcher).take());
}

#[cfg(test)]
mod tests {
    use super::MAIN_WINDOW;

    /// Tauri builds `create: true` windows before the setup hook, so their
    /// pages could call commands before `AppState` is managed ("state not
    /// managed"). `setup` creates them itself, after `manage`.
    #[test]
    fn config_windows_are_left_to_setup() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let windows = conf["app"]["windows"].as_array().unwrap();
        assert!(windows.iter().any(|w| w["label"] == MAIN_WINDOW));
        for w in windows {
            assert_eq!(
                w["create"], false,
                "window {} is created too early",
                w["label"]
            );
        }
    }

    /// Compares source text: the release constant is not compiled in debug
    /// tests or on macOS.
    #[test]
    fn toast_app_id_is_the_bundle_identifier() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let id = conf["identifier"].as_str().unwrap();
        let want = format!("pub const TOAST_APP_ID: &str = \"{id}\";");
        assert!(
            include_str!("platform.rs").contains(&want),
            "expected `{want}` in platform.rs"
        );
    }
}
