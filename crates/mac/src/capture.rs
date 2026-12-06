//! ScreenCaptureKit capture source on the `screencapturekit` crate.
//!
//! Frames are BGRA8, copied without row padding into [`BgraFrame`]. The rate
//! is capped at `max_fps`: the stream's minimum frame interval is `1/max_fps`,
//! and frames arriving too soon after the last delivered one are dropped (the
//! engine converts every frame, so it must not be flooded). Monitor and Region
//! targets capture the whole display, without this app's windows; the engine
//! crops. A window is captured desktop-independently at its display's scale.
use crate::display::{pixel_size, uuid_of};
use crate::permission::screen_capture_allowed;
use screencapturekit::cm::{CMSampleBufferExt, CMSampleBufferSCExt, CMTime, SCFrameStatus};
use screencapturekit::cv::CVPixelBufferLockFlags;
use screencapturekit::error::SCError;
use screencapturekit::shareable_content::SCShareableContent;
use screencapturekit::stream::configuration::{PixelFormat, SCStreamConfiguration};
use screencapturekit::stream::content_filter::SCContentFilter;
use screencapturekit::stream::delegate_trait::SCStreamDelegateTrait;
use screencapturekit::stream::output_trait::SCStreamOutputTrait;
use screencapturekit::stream::output_type::SCStreamOutputType;
use screencapturekit::stream::sc_stream::SCStream;
use screencapturekit::CMSampleBuffer;
use sr_core::frame::BgraFrame;
use sr_core::platform::{CaptureEvent, CaptureSource, CaptureTarget, PermissionDenied};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Sink = Box<dyn FnMut(CaptureEvent) + Send>;

/// A rectangle in global points (origin at the main display's top-left).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl PointRect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    fn overlap_area(&self, o: &PointRect) -> f64 {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        w.max(0.0) * h.max(0.0)
    }
}

/// A shareable display: its `CGDirectDisplayID`, UUID, bounds in points and
/// size in pixels.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayEntry {
    pub id: u32,
    pub uuid: String,
    pub frame: PointRect,
    pub pixel_width: u32,
    pub pixel_height: u32,
}

impl DisplayEntry {
    /// Pixels per point.
    fn scale(&self) -> f64 {
        if self.frame.w > 0.0 {
            self.pixel_width as f64 / self.frame.w
        } else {
            1.0
        }
    }
}

/// A shareable window: its `CGWindowID` and frame in points.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct WindowEntry {
    pub id: u32,
    pub frame: PointRect,
}

/// What `SCShareableContent` offered, as plain data.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShareableSnapshot {
    pub displays: Vec<DisplayEntry>,
    pub windows: Vec<WindowEntry>,
}

/// The content filter and output size a capture uses.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterSpec {
    /// A desktop-independent window filter; size in pixels.
    Window {
        window_id: u32,
        width: u32,
        height: u32,
    },
    /// A display filter without the windows of the `excluded_pids` apps;
    /// size in display pixels.
    Display {
        display_id: u32,
        excluded_pids: Vec<i32>,
        width: u32,
        height: u32,
    },
}

/// Chooses the filter for `target`: a window filter sized frame × the
/// window's display scale, or a whole-display filter (Monitor and Region)
/// that excludes the app with `own_pid`. Fails if the window or display is
/// not in `content`.
#[doc(hidden)]
pub fn build_filter_spec(
    target: &CaptureTarget,
    own_pid: i32,
    content: &ShareableSnapshot,
) -> anyhow::Result<FilterSpec> {
    match target {
        CaptureTarget::Window(id) => {
            let window = u32::try_from(id.0)
                .ok()
                .and_then(|wid| content.windows.iter().find(|w| w.id == wid))
                .ok_or_else(|| anyhow::anyhow!("window {} not found", id.0))?;
            let scale = scale_at(&window.frame, &content.displays);
            Ok(FilterSpec::Window {
                window_id: window.id,
                width: to_pixels(window.frame.w, scale),
                height: to_pixels(window.frame.h, scale),
            })
        }
        CaptureTarget::Monitor { device_name } | CaptureTarget::Region { device_name, .. } => {
            let display = content
                .displays
                .iter()
                .find(|d| d.uuid.eq_ignore_ascii_case(device_name))
                .ok_or_else(|| anyhow::anyhow!("display {device_name} not found"))?;
            Ok(FilterSpec::Display {
                display_id: display.id,
                excluded_pids: vec![own_pid],
                width: display.pixel_width,
                height: display.pixel_height,
            })
        }
    }
}

/// The scale of the display holding the centre of `r`, else of the display
/// it overlaps most, else 1.
fn scale_at(r: &PointRect, displays: &[DisplayEntry]) -> f64 {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    displays
        .iter()
        .find(|d| d.frame.contains(cx, cy))
        .or_else(|| {
            displays
                .iter()
                .filter(|d| d.frame.overlap_area(r) > 0.0)
                .max_by(|a, b| a.frame.overlap_area(r).total_cmp(&b.frame.overlap_area(r)))
        })
        .map_or(1.0, DisplayEntry::scale)
}

fn to_pixels(points: f64, scale: f64) -> u32 {
    ((points * scale).round() as u32).max(1)
}

/// ScreenCaptureKit capture source. One stream at a time;
/// [`CaptureSource::stop`] (also called by `start` and `Drop`) stops it and
/// returns once no more events can reach the sink.
pub struct SckCapture {
    max_fps: u32,
    running: Option<(SCStream, Arc<Shared>)>,
}

impl SckCapture {
    /// `max_fps` caps the delivered frame rate (0 is treated as 1).
    pub fn new(max_fps: u32) -> Self {
        Self {
            max_fps,
            running: None,
        }
    }

    fn launch(
        &self,
        target: &CaptureTarget,
        cursor: bool,
        shared: &Arc<Shared>,
    ) -> anyhow::Result<SCStream> {
        let content = SCShareableContent::get().map_err(|e| denied_or("shareable content", e))?;
        let snapshot = snapshot_of(&content);
        if snapshot.displays.is_empty() && !screen_capture_allowed() {
            return Err(PermissionDenied.into());
        }
        let own_pid = std::process::id() as i32;
        let spec = build_filter_spec(target, own_pid, &snapshot)?;
        let (filter, width, height) = make_filter(&spec, &content)?;
        let config = SCStreamConfiguration::new()
            .with_width(width)
            .with_height(height)
            .with_pixel_format(PixelFormat::BGRA)
            .with_minimum_frame_interval(&CMTime::new(1, self.max_fps.max(1) as i32))
            .with_shows_cursor(cursor)
            .with_queue_depth(3);
        let mut stream = SCStream::new_with_delegate(&filter, &config, Delegate(shared.clone()))
            .map_err(|e| anyhow::anyhow!("create stream: {e}"))?;
        stream
            .add_output_handler(Output(shared.clone()), SCStreamOutputType::Screen)
            .map_err(|e| anyhow::anyhow!("add stream output: {e}"))?;
        stream
            .start_capture()
            .map_err(|e| denied_or("start capture", e))?;
        Ok(stream)
    }
}

impl CaptureSource for SckCapture {
    fn start(
        &mut self,
        target: &CaptureTarget,
        cursor: bool,
        sink: Box<dyn FnMut(CaptureEvent) + Send>,
    ) -> anyhow::Result<()> {
        self.stop();
        let shared = Arc::new(Shared {
            sink: Mutex::new(Some(sink)),
            done: AtomicBool::new(false),
            gate: Mutex::new(FrameGate::new(self.max_fps)),
        });
        let stream = self.launch(target, cursor, &shared)?;
        self.running = Some((stream, shared));
        Ok(())
    }

    fn stop(&mut self) {
        let Some((stream, shared)) = self.running.take() else {
            return;
        };
        // No `Closed` for a stop we asked for.
        shared.done.store(true, Ordering::Release);
        // Blocks until the stream has stopped; a no-op if the system already
        // stopped it.
        if let Err(e) = stream.stop_capture() {
            log::warn!("stop capture: {e}");
        }
        // Waits for a callback still inside the sink, and keeps any late one
        // from reaching it.
        lock(&shared.sink).take();
    }
}

impl Drop for SckCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// `PermissionDenied` if the process may not record the screen (the usual
/// cause of ScreenCaptureKit failures), else the error itself.
fn denied_or(what: &str, e: SCError) -> anyhow::Error {
    if screen_capture_allowed() {
        anyhow::anyhow!("{what}: {e}")
    } else {
        PermissionDenied.into()
    }
}

fn snapshot_of(content: &SCShareableContent) -> ShareableSnapshot {
    let displays = content
        .displays()
        .iter()
        .filter_map(|d| {
            let id = d.display_id();
            let f = d.frame();
            let (pixel_width, pixel_height) = pixel_size(id).unwrap_or((d.width(), d.height()));
            Some(DisplayEntry {
                id,
                uuid: uuid_of(id)?,
                frame: PointRect::new(f.origin.x, f.origin.y, f.size.width, f.size.height),
                pixel_width,
                pixel_height,
            })
        })
        .collect();
    let windows = content
        .windows()
        .iter()
        .map(|w| {
            let f = w.frame();
            WindowEntry {
                id: w.window_id(),
                frame: PointRect::new(f.origin.x, f.origin.y, f.size.width, f.size.height),
            }
        })
        .collect();
    ShareableSnapshot { displays, windows }
}

/// The live filter for `spec`, and the output size.
fn make_filter(
    spec: &FilterSpec,
    content: &SCShareableContent,
) -> anyhow::Result<(SCContentFilter, u32, u32)> {
    let (filter, width, height) = match spec {
        FilterSpec::Window {
            window_id,
            width,
            height,
        } => {
            let window = content
                .windows()
                .into_iter()
                .find(|w| w.window_id() == *window_id)
                .ok_or_else(|| anyhow::anyhow!("window {window_id} not found"))?;
            let filter = SCContentFilter::create().with_window(&window).build();
            (filter, *width, *height)
        }
        FilterSpec::Display {
            display_id,
            excluded_pids,
            width,
            height,
        } => {
            let display = content
                .displays()
                .into_iter()
                .find(|d| d.display_id() == *display_id)
                .ok_or_else(|| anyhow::anyhow!("display {display_id} not found"))?;
            let apps: Vec<_> = content
                .applications()
                .into_iter()
                .filter(|a| excluded_pids.contains(&a.process_id()))
                .collect();
            let apps: Vec<_> = apps.iter().collect();
            let filter = SCContentFilter::create()
                .with_display(&display)
                .with_excluding_applications(&apps, &[])
                .build();
            (filter, *width, *height)
        }
    };
    let filter = filter.map_err(|e| anyhow::anyhow!("content filter: {e}"))?;
    Ok((filter, width, height))
}

/// State the stream's callbacks share with [`SckCapture`].
struct Shared {
    /// `None` once stopped.
    sink: Mutex<Option<Sink>>,
    /// Set once `Closed` was sent or a stop was asked for; no events follow.
    done: AtomicBool,
    gate: Mutex<FrameGate>,
}

impl Shared {
    fn emit(&self, event: CaptureEvent) {
        if let Some(sink) = lock(&self.sink).as_mut() {
            sink(event);
        }
    }

    /// Sends `Closed` the first time only.
    fn close(&self) {
        if !self.done.swap(true, Ordering::AcqRel) {
            self.emit(CaptureEvent::Closed);
        }
    }

    fn on_frame(&self, sample: &CMSampleBuffer) {
        match sample.frame_status() {
            Some(SCFrameStatus::Complete) => {}
            // The system ended the stream (e.g. the window went away).
            Some(SCFrameStatus::Stopped) => return self.close(),
            _ => return,
        }
        if self.done.load(Ordering::Acquire) || !lock(&self.gate).admit(Instant::now()) {
            return;
        }
        // A frame that cannot be read is skipped; the engine repeats the last one.
        let Some(pixels) = sample.pixel_buffer() else {
            return;
        };
        let Ok(guard) = pixels.lock(CVPixelBufferLockFlags::READ_ONLY) else {
            return;
        };
        let (Ok(width), Ok(height)) = (u32::try_from(guard.width()), u32::try_from(guard.height()))
        else {
            return;
        };
        // SAFETY: the read-only lock maps the buffer until `guard` drops, and
        // `raw` does not outlive it.
        let Some(raw) = (unsafe { guard.as_slice() }) else {
            return;
        };
        let Some(data) = copy_unpadded(raw, width, height, guard.bytes_per_row()) else {
            return;
        };
        drop(guard);
        self.emit(CaptureEvent::Frame(BgraFrame {
            width,
            height,
            data,
        }));
    }
}

struct Output(Arc<Shared>);

impl SCStreamOutputTrait for Output {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, of_type: SCStreamOutputType) {
        if of_type == SCStreamOutputType::Screen {
            self.0.on_frame(&sample);
        }
    }
}

struct Delegate(Arc<Shared>);

impl SCStreamDelegateTrait for Delegate {
    fn did_stop_with_error(&self, error: SCError) {
        log::info!("capture stream stopped: {error}");
        self.0.close();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn frame_interval(max_fps: u32) -> Duration {
    Duration::from_secs(1) / max_fps.max(1)
}

/// Drops frames that arrive sooner than `1/max_fps` after the last delivered
/// one, with 1/8 of the interval as slack so frames that ScreenCaptureKit
/// already paces at that interval are not dropped for being a little early
/// (which would halve the rate). Same rule as `sr-win`'s capture.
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

/// Copies `height` rows of `width * 4` bytes out of a buffer with
/// `row_pitch`. `None` if the buffer is too short for that.
fn copy_unpadded(raw: &[u8], width: u32, height: u32, row_pitch: usize) -> Option<Vec<u8>> {
    let row = width as usize * 4;
    let height = height as usize;
    if height == 0 || row_pitch < row || raw.len() < (height - 1) * row_pitch + row {
        return None;
    }
    let mut data = Vec::with_capacity(row * height);
    for y in 0..height {
        data.extend_from_slice(&raw[y * row_pitch..y * row_pitch + row]);
    }
    Some(data)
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
        assert!(g.admit(ms(34)));
        assert!(!g.admit(ms(50)));
        assert!(g.admit(ms(70)));
    }

    #[test]
    fn gate_halves_a_60fps_source_at_30() {
        let mut g = FrameGate::new(30);
        let t0 = Instant::now();
        let passed = (0..60)
            .filter(|i| g.admit(t0 + Duration::from_micros(i * 16_667)))
            .count();
        assert_eq!(passed, 30);
    }

    #[test]
    fn copy_unpadded_strips_row_padding() {
        // 2x2 BGRA, row pitch 12 (4 bytes of padding per row).
        let raw = [
            1, 2, 3, 4, 5, 6, 7, 8, 0xAA, 0xAA, 0xAA, 0xAA, //
            9, 10, 11, 12, 13, 14, 15, 16, 0xBB, 0xBB, 0xBB, 0xBB,
        ];
        assert_eq!(
            copy_unpadded(&raw, 2, 2, 12),
            Some((1..=16).collect::<Vec<u8>>())
        );
        // The last row's padding may be missing.
        assert_eq!(
            copy_unpadded(&raw[..20], 2, 2, 12),
            Some((1..=16).collect())
        );
        // Too short, or a pitch narrower than a row: rejected.
        assert_eq!(copy_unpadded(&raw[..19], 2, 2, 12), None);
        assert_eq!(copy_unpadded(&raw, 2, 2, 4), None);
    }

    #[test]
    fn window_off_every_display_uses_scale_one() {
        let displays = [DisplayEntry {
            id: 1,
            uuid: "U".into(),
            frame: PointRect::new(0.0, 0.0, 100.0, 100.0),
            pixel_width: 200,
            pixel_height: 200,
        }];
        let off = PointRect::new(500.0, 500.0, 10.0, 10.0);
        assert_eq!(scale_at(&off, &displays), 1.0);
        // Centre off-screen but overlapping: that display's scale.
        let partly = PointRect::new(-50.0, -50.0, 80.0, 80.0);
        assert_eq!(scale_at(&partly, &displays), 2.0);
    }
}
