//! Windows Graphics Capture source on the `windows-capture` crate.
//!
//! Frames are BGRA8, copied without row padding into [`BgraFrame`]. The rate
//! is capped at `max_fps`: WGC's minimum update interval is set where the OS
//! supports it, and frames arriving too soon after the last delivered one are
//! dropped (the engine converts every frame, so it must not be flooded).
//! Monitor and Region targets capture the whole monitor; the engine crops.
use sr_core::frame::BgraFrame;
use sr_core::platform::{CaptureEvent, CaptureSource, CaptureTarget};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings, TryIntoCaptureItemWithType,
};
use windows_capture::window::Window;

type Sink = Arc<Mutex<Box<dyn FnMut(CaptureEvent) + Send>>>;

/// WGC capture source. One capture at a time; [`CaptureSource::stop`] (also
/// called by `start` and `Drop`) ends it and joins its thread.
pub struct WgcCapture {
    max_fps: u32,
    control: Option<CaptureControl<Handler, Infallible>>,
}

impl WgcCapture {
    /// `max_fps` caps the delivered frame rate (0 is treated as 1).
    pub fn new(max_fps: u32) -> Self {
        Self {
            max_fps,
            control: None,
        }
    }

    fn launch<T>(
        &self,
        item: T,
        cursor: bool,
        border: DrawBorderSettings,
        sink: &Sink,
    ) -> anyhow::Result<CaptureControl<Handler, Infallible>>
    where
        T: TryIntoCaptureItemWithType + Send + 'static,
    {
        let cursor = if GraphicsCaptureApi::is_cursor_settings_supported().unwrap_or(false) {
            if cursor {
                CursorCaptureSettings::WithCursor
            } else {
                CursorCaptureSettings::WithoutCursor
            }
        } else {
            CursorCaptureSettings::Default
        };
        let interval =
            if GraphicsCaptureApi::is_minimum_update_interval_supported().unwrap_or(false) {
                MinimumUpdateIntervalSettings::Custom(frame_interval(self.max_fps))
            } else {
                MinimumUpdateIntervalSettings::Default
            };
        let settings = Settings::new(
            item,
            cursor,
            border,
            SecondaryWindowSettings::Default,
            interval,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            Flags {
                sink: sink.clone(),
                max_fps: self.max_fps,
            },
        );
        Handler::start_free_threaded(settings).map_err(|e| anyhow::anyhow!("WGC start: {e}"))
    }

    /// Tries without the yellow border first; on any start failure (e.g. the
    /// OS does not allow toggling it) retries once with the default border.
    fn launch_any_border<T>(
        &self,
        item: T,
        cursor: bool,
        sink: &Sink,
    ) -> anyhow::Result<CaptureControl<Handler, Infallible>>
    where
        T: TryIntoCaptureItemWithType + Copy + Send + 'static,
    {
        self.launch(item, cursor, DrawBorderSettings::WithoutBorder, sink)
            .or_else(|_| self.launch(item, cursor, DrawBorderSettings::Default, sink))
    }
}

impl CaptureSource for WgcCapture {
    fn start(
        &mut self,
        target: &CaptureTarget,
        cursor: bool,
        sink: Box<dyn FnMut(CaptureEvent) + Send>,
    ) -> anyhow::Result<()> {
        self.stop();
        let sink: Sink = Arc::new(Mutex::new(sink));
        let control = match target {
            CaptureTarget::Window(id) => {
                let window = Window::from_raw_hwnd(id.0 as *mut std::ffi::c_void);
                self.launch_any_border(window, cursor, &sink)?
            }
            CaptureTarget::Monitor { device_name } | CaptureTarget::Region { device_name, .. } => {
                let monitor = find_monitor(device_name)?;
                self.launch_any_border(monitor, cursor, &sink)?
            }
        };
        self.control = Some(control);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(control) = self.control.take() {
            // The thread ends on its own when the item closes; then only join
            // it (posting WM_QUIT to a dead thread id is pointless).
            // The handler never fails, so errors carry nothing to report.
            let _ = if control.is_finished() {
                control.wait()
            } else {
                control.stop()
            };
        }
    }
}

impl Drop for WgcCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn find_monitor(device_name: &str) -> anyhow::Result<Monitor> {
    Monitor::enumerate()
        .map_err(|e| anyhow::anyhow!("enumerate monitors: {e}"))?
        .into_iter()
        .find(|m| m.device_name().is_ok_and(|n| n == device_name))
        .ok_or_else(|| anyhow::anyhow!("monitor {device_name} not found"))
}

fn frame_interval(max_fps: u32) -> Duration {
    Duration::from_secs(1) / max_fps.max(1)
}

struct Flags {
    sink: Sink,
    max_fps: u32,
}

struct Handler {
    sink: Sink,
    gate: FrameGate,
}

impl Handler {
    fn emit(&self, event: CaptureEvent) {
        let mut sink = self.sink.lock().unwrap_or_else(|p| p.into_inner());
        (*sink)(event);
    }
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Flags;
    type Error = Infallible;

    fn new(ctx: Context<Flags>) -> Result<Self, Infallible> {
        Ok(Self {
            sink: ctx.flags.sink,
            gate: FrameGate::new(ctx.flags.max_fps),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _control: InternalCaptureControl,
    ) -> Result<(), Infallible> {
        if !self.gate.admit(Instant::now()) {
            return Ok(());
        }
        let (width, height) = (frame.width(), frame.height());
        // A frame that cannot be mapped is skipped; the engine repeats the last one.
        let Ok(mut buf) = frame.buffer() else {
            return Ok(());
        };
        let row_pitch = buf.row_pitch();
        let data = copy_unpadded(buf.as_raw_buffer(), width, height, row_pitch);
        self.emit(CaptureEvent::Frame(BgraFrame {
            width,
            height,
            data,
        }));
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Infallible> {
        self.emit(CaptureEvent::Closed);
        Ok(())
    }
}

/// Drops frames that arrive sooner than `1/max_fps` after the last delivered
/// one, with 1/8 of the interval as slack so frames that WGC already paces at
/// that interval are not dropped for being a little early (which would halve
/// the rate).
struct FrameGate {
    min_gap: Duration,
    last: Option<Instant>,
}

impl FrameGate {
    fn new(max_fps: u32) -> Self {
        let interval = frame_interval(max_fps);
        Self {
            min_gap: interval - interval / 8,
            last: None,
        }
    }

    fn admit(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < self.min_gap)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// Copies `height` rows of `width * 4` bytes out of a buffer with `row_pitch`.
fn copy_unpadded(raw: &[u8], width: u32, height: u32, row_pitch: u32) -> Vec<u8> {
    let row = width as usize * 4;
    let pitch = row_pitch as usize;
    let mut data = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        data.extend_from_slice(&raw[y * pitch..y * pitch + row]);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_drops_frames_faster_than_max_fps() {
        let mut g = FrameGate::new(30); // 33.3 ms
        let t0 = Instant::now();
        let ms = |v: u64| t0 + Duration::from_millis(v);
        assert!(g.admit(t0));
        assert!(!g.admit(ms(10)));
        assert!(!g.admit(ms(20)));
        assert!(g.admit(ms(34)));
        assert!(!g.admit(ms(50)));
        assert!(g.admit(ms(70)));
    }

    #[test]
    fn gate_tolerates_small_jitter() {
        // WGC already throttles to ~1/max_fps; a frame a little early must not
        // halve the rate.
        let mut g = FrameGate::new(30);
        let t0 = Instant::now();
        assert!(g.admit(t0));
        assert!(g.admit(t0 + Duration::from_millis(32)));
        // 60 fps source with 30 fps cap: every second frame passes.
        let mut g = FrameGate::new(30);
        let passed = (0..60)
            .filter(|i| g.admit(t0 + Duration::from_micros(i * 16_667)))
            .count();
        assert_eq!(passed, 30);
    }

    #[test]
    fn gate_zero_fps_is_one_fps() {
        let mut g = FrameGate::new(0);
        let t0 = Instant::now();
        assert!(g.admit(t0));
        assert!(!g.admit(t0 + Duration::from_millis(500)));
        assert!(g.admit(t0 + Duration::from_millis(1000)));
    }

    #[test]
    fn copy_unpadded_strips_row_padding() {
        // 2x2 BGRA, row pitch 12 (4 bytes of padding per row).
        let raw = [
            1, 2, 3, 4, 5, 6, 7, 8, 0xAA, 0xAA, 0xAA, 0xAA, //
            9, 10, 11, 12, 13, 14, 15, 16, 0xBB, 0xBB, 0xBB, 0xBB,
        ];
        assert_eq!(copy_unpadded(&raw, 2, 2, 12), (1..=16).collect::<Vec<u8>>());
        // no padding: copied as is
        let raw: Vec<u8> = (0..16).collect();
        assert_eq!(copy_unpadded(&raw, 2, 2, 8), raw);
    }
}
