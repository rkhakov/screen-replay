//! Screen Record tray application: wires the sr-core engine to the Windows
//! implementations from sr-win, the tray menu and global hotkeys.
// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hotkeys;
mod state;
mod tray;

use sr_core::{spawn_engine, Command, EngineDeps, Notice, Notifier, RecState, StdFiles};
use sr_win::{create_encoder, watch_windows, ToastNotifier, WgcCapture, WinWindowSystem};
use state::{lock, AppState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Toasts are shown under PowerShell's AppUserModelID until the installer
/// registers our own (Task 16).
const TOAST_APP_ID: &str = sr_win::POWERSHELL_APP_ID;
const MAIN_WINDOW: &str = "main";

fn main() {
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
        .setup(|app| {
            setup(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, ev| {
            // The settings window only hides; the app lives in the tray.
            if let WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building the Tauri application")
        .run(|app, ev| match ev {
            // Only "Выход" (app.exit) ends the app, never a closed window.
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
    let shared = Arc::new(Mutex::new(settings.clone()));
    let recording = Arc::new(AtomicBool::new(false));
    let rec_state = Arc::new(Mutex::new(RecState::NoTarget));
    let notifier = Arc::new(ToastNotifier::new(TOAST_APP_ID));

    let deps = EngineDeps {
        capture: {
            // Read at pipeline start, so a new fps applies to the next pipeline.
            let s = shared.clone();
            Box::new(move || Box::new(WgcCapture::new(lock(&s).fps)))
        },
        encoder: Box::new(create_encoder),
        windows: Arc::new(WinWindowSystem),
        notifier: notifier.clone(),
        files: Box::new(StdFiles),
        now_local: Box::new(|| chrono::Local::now().naive_local()),
        on_state: {
            let (app, recording, rec_state) = (app.clone(), recording.clone(), rec_state.clone());
            Box::new(move |st| {
                recording.store(tray::is_recording(st), Ordering::SeqCst);
                *lock(&rec_state) = st;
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
                eprintln!("screen-record: window watcher unavailable, no auto-rebind: {e}");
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
    });

    tray::create(app)?;
    apply_autostart(app, settings.autostart);
    if let Err(failed) = hotkeys::apply(app, &settings.hotkeys) {
        notifier.notify(&Notice::HotkeyBusy(failed.join(", ")));
    }
    Ok(())
}

/// The engine switched the active preset: persist and show it.
fn settings_changed_by_engine(app: &AppHandle, s: sr_core::Settings) {
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };
    if let Err(e) = s.save(&st.settings_path) {
        eprintln!("screen-record: save settings: {e}");
    }
    *lock(&st.settings) = s;
    tray::refresh(app);
}

/// Registers or removes the autostart entry to match the settings.
fn apply_autostart(app: &AppHandle, enabled: bool) {
    let al = app.autolaunch();
    let result = match (enabled, al.is_enabled()) {
        (true, Ok(false)) => al.enable(),
        (false, Ok(true)) => al.disable(),
        (_, Ok(_)) => Ok(()),
        (_, Err(e)) => Err(e),
    };
    if let Err(e) = result {
        eprintln!("screen-record: autostart: {e}");
    }
}

/// Shows and focuses the settings window.
pub fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN_WINDOW) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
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
            eprintln!("screen-record: engine thread panicked");
        }
    }
    drop(lock(&st.watcher).take());
}
