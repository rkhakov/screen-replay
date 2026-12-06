#![cfg(windows)]
//! WGC capture against real windows/monitors. Uses the `test_window` helper.
mod common;

use common::{find_titled, init_dpi, poll, unique_title, Helper};
use sr_core::frame::BgraFrame;
use sr_core::platform::{CaptureEvent, CaptureSource, CaptureTarget, WindowId, WindowSystem};
use sr_core::settings::Rect;
use sr_win::{WgcCapture, WinWindowSystem};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

fn channel_sink() -> (Box<dyn FnMut(CaptureEvent) + Send>, Receiver<CaptureEvent>) {
    let (tx, rx) = mpsc::channel();
    (
        Box::new(move |e| {
            let _ = tx.send(e);
        }),
        rx,
    )
}

/// Waits for the first `Frame` event (ignores nothing else: a `Closed` fails).
fn first_frame(rx: &Receiver<CaptureEvent>, timeout: Duration) -> BgraFrame {
    match rx.recv_timeout(timeout) {
        Ok(CaptureEvent::Frame(f)) => f,
        other => panic!("expected a frame within {timeout:?}, got {other:?}"),
    }
}

fn spawn_window() -> (Helper, WindowId) {
    let (title, _) = unique_title();
    let helper = Helper::spawn(&title);
    let info = poll(Duration::from_secs(5), || find_titled(&title))
        .expect("helper window not listed within 5 s");
    // Give the window a moment to paint once.
    std::thread::sleep(Duration::from_millis(200));
    (helper, info.id)
}

fn rect_size(r: RECT) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}

fn assert_frame_consistent(f: &BgraFrame) {
    assert!(f.width > 0 && f.height > 0, "{}x{}", f.width, f.height);
    assert_eq!(f.data.len(), (f.width * f.height * 4) as usize);
}

fn primary_monitor() -> sr_core::platform::MonitorInfo {
    WinWindowSystem
        .monitors()
        .into_iter()
        .find(|m| m.x == 0 && m.y == 0)
        .expect("no primary monitor at (0, 0)")
}

#[test]
fn captures_test_window_frame() {
    init_dpi();
    let (_helper, id) = spawn_window();
    let hwnd = HWND(id.0 as *mut _);
    let mut window_rect = RECT::default();
    let mut frame_bounds = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut window_rect).unwrap();
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame_bounds as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
        .unwrap();
    }

    let mut cap = WgcCapture::new(30);
    let (sink, rx) = channel_sink();
    let started = Instant::now();
    cap.start(&CaptureTarget::Window(id), true, sink)
        .expect("start");
    let f = first_frame(&rx, Duration::from_secs(2));
    let took = started.elapsed();
    cap.stop();

    assert_frame_consistent(&f);
    let (bw, bh) = rect_size(frame_bounds);
    eprintln!(
        "frame {}x{} in {took:?}; DWM extended frame bounds {bw}x{bh}; GetWindowRect {:?}",
        f.width,
        f.height,
        rect_size(window_rect)
    );
    assert!(
        (f.width as i32 - bw).abs() <= 16 && (f.height as i32 - bh).abs() <= 16,
        "frame {}x{} vs DWM extended frame bounds {bw}x{bh}",
        f.width,
        f.height
    );
}

#[test]
fn captures_primary_monitor() {
    init_dpi();
    let m = primary_monitor();
    let mut cap = WgcCapture::new(30);
    for target in [
        CaptureTarget::Monitor {
            device_name: m.device_name.clone(),
        },
        // Region: the full monitor frame is delivered (the engine crops).
        CaptureTarget::Region {
            device_name: m.device_name.clone(),
            rect: Rect {
                x: 10,
                y: 10,
                w: 100,
                h: 100,
            },
        },
    ] {
        let (sink, rx) = channel_sink();
        cap.start(&target, false, sink).expect("start");
        let f = first_frame(&rx, Duration::from_secs(2));
        cap.stop();
        assert_frame_consistent(&f);
        assert_eq!((f.width, f.height), (m.width, m.height), "{target:?}");
    }
}

#[test]
fn unknown_monitor_is_error() {
    let mut cap = WgcCapture::new(30);
    let (sink, _rx) = channel_sink();
    let target = CaptureTarget::Monitor {
        device_name: r"\\.\DISPLAY_NOPE".into(),
    };
    assert!(cap.start(&target, true, sink).is_err());
}

#[test]
fn closed_event_on_window_close() {
    init_dpi();
    let (mut helper, id) = spawn_window();
    let mut cap = WgcCapture::new(30);
    let (sink, rx) = channel_sink();
    cap.start(&CaptureTarget::Window(id), true, sink)
        .expect("start");
    first_frame(&rx, Duration::from_secs(2));

    helper.0.kill().expect("kill helper");
    let _ = helper.0.wait();
    let deadline = Instant::now() + Duration::from_secs(2);
    let closed = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(CaptureEvent::Closed) => break true,
            Ok(CaptureEvent::Frame(_)) => continue,
            Err(_) => break false,
        }
    };
    assert!(closed, "no Closed event within 2 s after the window died");
    cap.stop(); // after Closed: must not hang
    cap.stop(); // idempotent
}

#[test]
fn stop_is_clean() {
    init_dpi();
    let (_helper, id) = spawn_window();
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut cap = WgcCapture::new(30);
        for _ in 0..5 {
            let (sink, rx) = channel_sink();
            cap.start(&CaptureTarget::Window(id), true, sink)
                .expect("start");
            first_frame(&rx, Duration::from_secs(2));
            cap.stop();
            // No events after stop returned.
            while let Ok(e) = rx.try_recv() {
                assert!(matches!(e, CaptureEvent::Frame(_)), "{e:?}");
            }
            assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        }
        // start while running restarts; Drop stops.
        let (sink1, _rx1) = channel_sink();
        cap.start(&CaptureTarget::Window(id), true, sink1)
            .expect("start 1");
        let (sink2, rx2) = channel_sink();
        cap.start(&CaptureTarget::Window(id), true, sink2)
            .expect("start 2");
        first_frame(&rx2, Duration::from_secs(2));
        drop(cap);
        done_tx.send(()).unwrap();
    });
    done_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("start/stop cycles hung or panicked");
}
