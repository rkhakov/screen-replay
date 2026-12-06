//! ScreenCaptureKit capture. The filter choice is tested on plain data; the
//! `#[ignore]` tests need the Screen Recording permission for the process
//! running them (`cargo test -p sr-mac --test capture -- --ignored`).
#![cfg(target_os = "macos")]

use sr_core::platform::{CaptureEvent, CaptureSource, CaptureTarget, WindowId, WindowSystem};
use sr_core::Rect;
use sr_mac::{
    build_filter_spec, DisplayEntry, FilterSpec, MacWindowSystem, PointRect, SckCapture,
    ShareableSnapshot, WindowEntry,
};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const OWN_PID: i32 = 4242;
const MAIN_UUID: &str = "11111111-2222-3333-4444-555555555555";

/// A 1440×900-point Retina main display and a 1920×1080 display to its right.
fn content() -> ShareableSnapshot {
    ShareableSnapshot {
        displays: vec![
            DisplayEntry {
                id: 1,
                uuid: MAIN_UUID.into(),
                frame: PointRect::new(0.0, 0.0, 1440.0, 900.0),
                pixel_width: 2880,
                pixel_height: 1800,
            },
            DisplayEntry {
                id: 2,
                uuid: "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into(),
                frame: PointRect::new(1440.0, 0.0, 1920.0, 1080.0),
                pixel_width: 1920,
                pixel_height: 1080,
            },
        ],
        windows: vec![
            WindowEntry {
                id: 77,
                frame: PointRect::new(100.0, 100.0, 800.0, 600.0),
            },
            WindowEntry {
                id: 78,
                frame: PointRect::new(1600.0, 50.0, 640.0, 480.0),
            },
        ],
    }
}

#[test]
fn filter_excludes_own_app() {
    let target = CaptureTarget::Monitor {
        device_name: MAIN_UUID.to_lowercase(),
    };
    let spec = build_filter_spec(&target, OWN_PID, &content()).unwrap();
    match spec {
        FilterSpec::Display {
            display_id,
            excluded_pids,
            width,
            height,
        } => {
            assert_eq!(display_id, 1);
            assert!(excluded_pids.contains(&OWN_PID), "{excluded_pids:?}");
            assert_eq!((width, height), (2880, 1800), "display pixels");
        }
        other => panic!("expected a display filter, got {other:?}"),
    }
}

#[test]
fn region_captures_whole_display() {
    let target = CaptureTarget::Region {
        device_name: "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE".into(),
        rect: Rect {
            x: 10,
            y: 10,
            w: 100,
            h: 100,
        },
    };
    let spec = build_filter_spec(&target, OWN_PID, &content()).unwrap();
    assert_eq!(
        spec,
        FilterSpec::Display {
            display_id: 2,
            excluded_pids: vec![OWN_PID],
            width: 1920,
            height: 1080,
        }
    );
}

#[test]
fn window_target_uses_window_filter() {
    // On the Retina display: points × 2.
    let spec = build_filter_spec(&CaptureTarget::Window(WindowId(77)), OWN_PID, &content());
    assert_eq!(
        spec.unwrap(),
        FilterSpec::Window {
            window_id: 77,
            width: 1600,
            height: 1200,
        }
    );
    // On the non-Retina display: points × 1.
    let spec = build_filter_spec(&CaptureTarget::Window(WindowId(78)), OWN_PID, &content());
    assert_eq!(
        spec.unwrap(),
        FilterSpec::Window {
            window_id: 78,
            width: 640,
            height: 480,
        }
    );
}

#[test]
fn unknown_window_is_error() {
    for id in [99, -1] {
        let r = build_filter_spec(&CaptureTarget::Window(WindowId(id)), OWN_PID, &content());
        assert!(r.is_err(), "window {id}: {r:?}");
    }
}

#[test]
fn unknown_display_is_error() {
    let target = CaptureTarget::Monitor {
        device_name: "00000000-0000-0000-0000-000000000000".into(),
    };
    assert!(build_filter_spec(&target, OWN_PID, &content()).is_err());
}

/// The display at the global origin (the main one).
fn main_monitor() -> sr_core::platform::MonitorInfo {
    MacWindowSystem
        .monitors()
        .into_iter()
        .find(|m| m.x == 0 && m.y == 0)
        .expect("no main display")
}

#[test]
#[ignore = "needs the Screen Recording permission"]
fn captures_main_display_frames() {
    let main = main_monitor();
    let (tx, rx) = mpsc::channel();
    let mut cap = SckCapture::new(30);
    cap.start(
        &CaptureTarget::Monitor {
            device_name: main.device_name.clone(),
        },
        true,
        Box::new(move |ev| {
            let _ = tx.send(ev);
        }),
    )
    .expect("start");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut frames = 0;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(CaptureEvent::Frame(f)) => {
                assert_eq!(f.width, main.width, "frame width is display pixels");
                assert_eq!(f.data.len(), f.width as usize * f.height as usize * 4);
                frames += 1;
            }
            Ok(CaptureEvent::Closed) => panic!("unexpected Closed"),
            Err(_) => break,
        }
    }
    cap.stop();
    cap.stop(); // idempotent
    assert!(frames >= 3, "only {frames} frames in 2 s");
    // Nothing is delivered after stop.
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
}

/// A 400x300-point window opened by a helper `osascript` (JXA +
/// `NSWindow`): libtest runs tests off the main thread, where AppKit cannot
/// create windows. The helper resizes the window to 600x450 points when the
/// file `resize` appears in its folder, and closes it when `close` appears,
/// then lingers a few seconds so the close is a window going away, not a
/// process exiting.
struct HelperWindow {
    child: std::process::Child,
    dir: tempfile::TempDir,
}

const HELPER_JS: &str = r#"
ObjC.import('Cocoa');
function run(argv) {
  const dir = argv[0];
  const flag = dir + '/close';
  const resizeFlag = dir + '/resize';
  const app = $.NSApplication.sharedApplication;
  app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);
  const w = $.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer(
    $.NSMakeRect(200, 200, 400, 300), $.NSWindowStyleMaskTitled,
    $.NSBackingStoreBuffered, false);
  w.title = 'sr-mac capture test';
  w.makeKeyAndOrderFront(null);
  const fm = $.NSFileManager.defaultManager;
  const spin = () => $.NSRunLoop.currentRunLoop.runUntilDate(
    $.NSDate.dateWithTimeIntervalSinceNow(0.05));
  let resized = false;
  for (let i = 0; i < 600 && !fm.fileExistsAtPath(flag); i++) {
    if (!resized && fm.fileExistsAtPath(resizeFlag)) {
      w.setContentSize($.NSMakeSize(600, 450));
      resized = true;
    }
    spin();
  }
  w.close;
  for (let i = 0; i < 60; i++) spin();
}
"#;

impl HelperWindow {
    fn open() -> (Self, WindowId) {
        let dir = tempfile::tempdir().unwrap();
        let child = std::process::Command::new("osascript")
            .args(["-l", "JavaScript", "-e", HELPER_JS])
            .arg(dir.path())
            .spawn()
            .expect("osascript");
        let pid = child.id() as i32;
        let helper = Self { child, dir };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let found = MacWindowSystem
                .list_windows()
                .into_iter()
                .find(|w| sr_mac::window_pid(w.id) == Some(pid));
            if let Some(w) = found {
                return (helper, w.id);
            }
            assert!(Instant::now() < deadline, "helper window did not appear");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn close_window(&self) {
        std::fs::write(self.dir.path().join("close"), b"").unwrap();
    }

    fn resize_window(&self) {
        std::fs::write(self.dir.path().join("resize"), b"").unwrap();
    }
}

impl Drop for HelperWindow {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "needs the Screen Recording permission"]
fn stream_stop_sends_closed() {
    let (helper, id) = HelperWindow::open();
    let (tx, rx) = mpsc::channel();
    let mut cap = SckCapture::new(30);
    cap.start(
        &CaptureTarget::Window(id),
        false,
        Box::new(move |ev| {
            let _ = tx.send(ev);
        }),
    )
    .expect("start");
    // Frames flow first.
    let first = rx.recv_timeout(Duration::from_secs(2)).expect("no frame");
    assert!(matches!(first, CaptureEvent::Frame(_)), "{first:?}");
    helper.close_window();
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut closed = 0;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(CaptureEvent::Closed) => closed += 1,
            Ok(CaptureEvent::Frame(_)) => {}
            Err(_) => break,
        }
    }
    cap.stop();
    assert_eq!(closed, 1, "Closed exactly once within 2 s");
}

#[test]
#[ignore = "needs the Screen Recording permission"]
fn resized_window_reconfigures_frames() {
    let (helper, id) = HelperWindow::open();
    let (tx, rx) = mpsc::channel();
    let mut cap = SckCapture::new(30);
    cap.start(
        &CaptureTarget::Window(id),
        false,
        Box::new(move |ev| {
            let _ = tx.send(ev);
        }),
    )
    .expect("start");
    let first = match rx.recv_timeout(Duration::from_secs(2)) {
        Ok(CaptureEvent::Frame(f)) => (f.width, f.height),
        other => panic!("expected a frame, got {other:?}"),
    };
    // The first delivered frame is the window's content size, not its
    // (slightly larger) shareable frame.
    let scale = sr_mac::device_of_window(id).map_or(1.0, |d| sr_mac::scale_of_device(&d));
    assert_eq!(
        first.0,
        (400.0 * scale).round() as u32,
        "first frame {first:?}"
    );
    helper.resize_window();
    // 400 -> 600 points wide: frames become 1.5x as wide (±2 px rounding).
    let want_width = first.0 * 3 / 2;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut last = first;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(CaptureEvent::Frame(f)) => {
                last = (f.width, f.height);
                if f.width.abs_diff(want_width) <= 2 {
                    assert!(f.height > first.1, "{last:?} after {first:?}");
                    cap.stop();
                    return;
                }
            }
            Ok(CaptureEvent::Closed) => panic!("unexpected Closed"),
            Err(_) => break,
        }
    }
    cap.stop();
    panic!("frames stayed {last:?} (first {first:?}), want width {want_width}");
}
