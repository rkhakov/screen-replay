//! VideoToolbox H.264 encoder (`VTCompressionSession`): hardware when VT
//! provides it, otherwise Apple's software encoder.
//!
//! Settings: real time, average bitrate `bitrate` with a 1.5x one-second
//! data-rate cap, GOP = `fps * keyframe_interval`, no frame reordering (the
//! fMP4 writer has no composition offsets and uses pts as decode time),
//! profile High with a fallback to Main. Input frames are copied into NV12
//! (video range) pixel buffers from the session's pool and tagged BT.709.
//!
//! Output arrives on a VideoToolbox thread through [`on_output`], which
//! queues AVCC samples (VT already writes 4-byte NAL lengths) for `encode`
//! to drain. `encode` forces completion only when more than
//! [`MAX_PENDING`] frames are in flight, so output may lag input by a few
//! frames; there is no flush (the trait has none), so the last few frames of
//! a stream are dropped with the encoder. SPS/PPS come from the first
//! keyframe's format description; `config()` is None until the first sample
//! is returned and never changes afterwards (a later keyframe with other
//! parameter sets fails `encode`).
use anyhow::{anyhow, bail, Context};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_core_media::{
    kCMSampleAttachmentKey_NotSync, kCMTimeInvalid, kCMVideoCodecType_H264, CMFormatDescription,
    CMSampleBuffer, CMTime, CMTimeFlags, CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
};
use objc2_core_video::{
    kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2,
    kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVPixelBufferHeightKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, kCVReturnSuccess, CVAttachmentMode,
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool,
    CVPixelBufferUnlockBaseAddress,
};
use objc2_video_toolbox::{
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ColorPrimaries, kVTCompressionPropertyKey_DataRateLimits,
    kVTCompressionPropertyKey_ExpectedFrameRate, kVTCompressionPropertyKey_MaxKeyFrameInterval,
    kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTCompressionPropertyKey_TransferFunction,
    kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
    kVTCompressionPropertyKey_YCbCrMatrix, kVTEncodeFrameOptionKey_ForceKeyFrame,
    kVTProfileLevel_H264_High_AutoLevel, kVTProfileLevel_H264_Main_AutoLevel,
    kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder, VTCompressionSession,
    VTEncodeInfoFlags, VTSessionCopyProperty, VTSessionSetProperty,
};
use sr_core::frame::Nv12Frame;
use sr_core::h264::{AvcConfig, EncodedSample};
use sr_core::platform::{EncoderParams, VideoEncoder};
use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// `encode` forces completion when more frames than this are in flight.
const MAX_PENDING: u64 = 4;

/// Timescale of the CMTimes handed to VT: nanoseconds, so a `Duration` pts
/// round-trips exactly.
const NANOS_PER_SEC: i32 = 1_000_000_000;

/// Set once a hardware encoder failed inside `encode`: from then on this
/// process creates software encoders only (otherwise the engine's
/// recreate-on-failure would pick the same failing encoder again forever).
static HW_FAILED: AtomicBool = AtomicBool::new(false);

fn hardware_failed() -> bool {
    HW_FAILED.load(Ordering::Relaxed)
}

/// Records an `encode` result: a hardware error makes software sticky.
fn note_encode_result<T>(kind: &str, r: &anyhow::Result<T>) {
    if let (Err(e), "hardware") = (r, kind) {
        if !HW_FAILED.swap(true, Ordering::Relaxed) {
            log::warn!("hardware H.264 encoder failed ({e:#}); software from now on");
        }
    }
}

/// SPS and PPS NAL units (no start code, no length prefix).
type ParameterSets = (Vec<u8>, Vec<u8>);

/// State shared with the output callback. Owned by the encoder through an
/// `Arc`, which outlives the session (it is dropped after `invalidate`).
struct Shared {
    out: Mutex<Output>,
    /// Output callbacks so far (samples, dropped frames and errors alike).
    emitted: AtomicU64,
    /// Used when VT reports no valid sample duration.
    frame_dur: Duration,
}

#[derive(Default)]
struct Output {
    samples: VecDeque<EncodedSample>,
    /// Parameter sets of the first keyframe.
    sets: Option<ParameterSets>,
    /// First error reported by the callback; makes every later `encode` fail.
    error: Option<String>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Output> {
        self.out.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A VideoToolbox H.264 compression session behind [`VideoEncoder`].
pub struct VtEncoder {
    session: CFRetained<VTCompressionSession>,
    shared: Arc<Shared>,
    params: EncoderParams,
    kind: &'static str,
    /// Frames handed to VT so far.
    submitted: u64,
    keyframe_requested: bool,
    /// Set when the first sample is returned; never changes afterwards.
    config: Option<AvcConfig>,
    last_out_pts: Option<Duration>,
}

// SAFETY: a VTCompressionSession may be used from any thread (one call at a
// time, which `&mut self` guarantees); `Shared` is Sync. The CF wrapper types
// just don't declare it.
unsafe impl Send for VtEncoder {}

impl VtEncoder {
    /// Hardware encoder if VideoToolbox provides one for these settings, else software.
    pub fn new(p: &EncoderParams) -> anyhow::Result<Self> {
        if hardware_failed() {
            log::info!("hardware H.264 encoder failed earlier; using software");
            return Self::new_software(p);
        }
        match Self::create(p, true) {
            Ok(e) => Ok(e),
            Err(e) => {
                log::warn!("hardware H.264 encoder unavailable ({e:#}); using software");
                Self::new_software(p)
            }
        }
    }

    /// Apple's software H.264 encoder (hardware acceleration disabled).
    pub fn new_software(p: &EncoderParams) -> anyhow::Result<Self> {
        Self::create(p, false)
    }

    /// "hardware" or "software".
    pub fn encoder_kind(&self) -> &'static str {
        self.kind
    }

    fn create(p: &EncoderParams, hardware: bool) -> anyhow::Result<Self> {
        if p.width == 0 || p.height == 0 || p.fps == 0 {
            bail!("invalid encoder parameters {p:?}");
        }
        let width = i32::try_from(p.width).context("width")?;
        let height = i32::try_from(p.height).context("height")?;
        // SAFETY: the extern statics are immutable CFStrings.
        let spec = unsafe {
            CFDictionary::<CFString, CFType>::from_slices(
                &[kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder],
                &[CFBoolean::new(hardware)],
            )
        };
        let format = CFNumber::new_i32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange as i32);
        let (w, h) = (CFNumber::new_i32(width), CFNumber::new_i32(height));
        // SAFETY: as above.
        let attrs = unsafe {
            CFDictionary::<CFString, CFType>::from_slices(
                &[
                    kCVPixelBufferPixelFormatTypeKey,
                    kCVPixelBufferWidthKey,
                    kCVPixelBufferHeightKey,
                ],
                &[&format, &w, &h],
            )
        };
        let shared = Arc::new(Shared {
            out: Mutex::new(Output::default()),
            emitted: AtomicU64::new(0),
            frame_dur: Duration::from_secs(1) / p.fps,
        });
        let mut raw: *mut VTCompressionSession = ptr::null_mut();
        // SAFETY: valid dictionaries and out pointer; `on_output` matches the
        // callback prototype; the refcon points into `shared`, which the
        // returned encoder keeps alive until after the session is invalidated.
        let status = unsafe {
            VTCompressionSession::create(
                None,
                width,
                height,
                kCMVideoCodecType_H264,
                Some(spec.as_opaque()),
                Some(attrs.as_opaque()),
                None,
                Some(on_output),
                Arc::as_ptr(&shared).cast_mut().cast(),
                NonNull::from(&mut raw),
            )
        };
        let raw = NonNull::new(raw)
            .filter(|_| status == 0)
            .ok_or_else(|| anyhow!("VTCompressionSessionCreate failed (OSStatus {status})"))?;
        // SAFETY: a Create function returns a +1 reference.
        let session = unsafe { CFRetained::from_raw(raw) };
        let enc = Self {
            session,
            shared,
            params: p.clone(),
            kind: if hardware { "hardware" } else { "software" },
            submitted: 0,
            keyframe_requested: false,
            config: None,
            last_out_pts: None,
        };
        enc.configure()?;
        if hardware && !enc.using_hardware() {
            bail!("VideoToolbox picked a software encoder");
        }
        log::info!(
            "using {} H.264 encoder (VideoToolbox) {}x{} @{} fps",
            enc.kind,
            p.width,
            p.height,
            p.fps
        );
        Ok(enc)
    }

    fn set(&self, key: &CFString, value: &CFType) -> Result<(), i32> {
        // SAFETY: a valid session, key and value.
        match unsafe { VTSessionSetProperty(&self.session, key, Some(value)) } {
            0 => Ok(()),
            status => Err(status),
        }
    }

    /// Applies the session properties, then prepares the session.
    fn configure(&self) -> anyhow::Result<()> {
        let p = &self.params;
        let secs = p.keyframe_interval.as_secs_f64();
        let gop = ((p.fps as f64 * secs).round() as i32).max(1);
        let rate_bytes = CFNumber::new_i64(p.bitrate as i64 * 3 / 16); // bitrate * 1.5 / 8
        let one_sec = CFNumber::new_f64(1.0);
        let limits = CFArray::<CFType>::from_objects(&[&rate_bytes, &one_sec]);
        // SAFETY: the extern statics are immutable CFStrings.
        unsafe {
            let required: [(&CFString, &CFType, &str); 2] = [
                (
                    kVTCompressionPropertyKey_RealTime,
                    CFBoolean::new(true),
                    "RealTime",
                ),
                (
                    kVTCompressionPropertyKey_AllowFrameReordering,
                    CFBoolean::new(false),
                    "AllowFrameReordering",
                ),
            ];
            for (key, value, name) in required {
                self.set(key, value)
                    .map_err(|s| anyhow!("setting {name} failed (OSStatus {s})"))?;
            }
            if let Err(s) = self.set(
                kVTCompressionPropertyKey_ProfileLevel,
                kVTProfileLevel_H264_High_AutoLevel,
            ) {
                log::warn!("H.264 High profile rejected (OSStatus {s}); trying Main");
                if let Err(s) = self.set(
                    kVTCompressionPropertyKey_ProfileLevel,
                    kVTProfileLevel_H264_Main_AutoLevel,
                ) {
                    log::warn!("H.264 Main profile rejected (OSStatus {s})");
                }
            }
            // Best effort: a rejected rate setting is logged, not fatal.
            // The colour properties make VT write a BT.709 colour description
            // into the SPS VUI: the fMP4 has no `colr` box, so the SPS is all
            // a player sees (pixel-buffer attachments alone leave no VUI).
            let optional: [(&CFString, &CFType, &str); 8] = [
                (
                    kVTCompressionPropertyKey_AverageBitRate,
                    &CFNumber::new_i64(p.bitrate as i64),
                    "AverageBitRate",
                ),
                (
                    kVTCompressionPropertyKey_DataRateLimits,
                    &limits,
                    "DataRateLimits",
                ),
                (
                    kVTCompressionPropertyKey_MaxKeyFrameInterval,
                    &CFNumber::new_i32(gop),
                    "MaxKeyFrameInterval",
                ),
                (
                    kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration,
                    &CFNumber::new_f64(secs),
                    "MaxKeyFrameIntervalDuration",
                ),
                (
                    kVTCompressionPropertyKey_ExpectedFrameRate,
                    &CFNumber::new_i32(p.fps as i32),
                    "ExpectedFrameRate",
                ),
                (
                    kVTCompressionPropertyKey_ColorPrimaries,
                    kCVImageBufferColorPrimaries_ITU_R_709_2,
                    "ColorPrimaries",
                ),
                (
                    kVTCompressionPropertyKey_TransferFunction,
                    kCVImageBufferTransferFunction_ITU_R_709_2,
                    "TransferFunction",
                ),
                (
                    kVTCompressionPropertyKey_YCbCrMatrix,
                    kCVImageBufferYCbCrMatrix_ITU_R_709_2,
                    "YCbCrMatrix",
                ),
            ];
            for (key, value, name) in optional {
                if let Err(s) = self.set(key, value) {
                    log::warn!("encoder setting {name} rejected (OSStatus {s})");
                }
            }
            match self.session.prepare_to_encode_frames() {
                0 => Ok(()),
                s => Err(anyhow!(
                    "VTCompressionSessionPrepareToEncodeFrames failed (OSStatus {s})"
                )),
            }
        }
    }

    /// Whether VT actually runs this session on the hardware encoder.
    fn using_hardware(&self) -> bool {
        let mut value: *const CFType = ptr::null();
        // SAFETY: a valid session and key; the out value is a +1 reference.
        let status = unsafe {
            VTSessionCopyProperty(
                &self.session,
                kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
                None,
                (&mut value as *mut *const CFType).cast(),
            )
        };
        let Some(value) = NonNull::new(value.cast_mut()).filter(|_| status == 0) else {
            return false;
        };
        // SAFETY: Copy functions return a +1 reference.
        let value = unsafe { CFRetained::from_raw(value) };
        value.downcast::<CFBoolean>().is_ok_and(|b| b.as_bool())
    }

    /// A pool pixel buffer holding `f`, tagged BT.709.
    fn pixel_buffer(&self, f: &Nv12Frame) -> anyhow::Result<CFRetained<CVPixelBuffer>> {
        // SAFETY: a valid session.
        let pool = unsafe { self.session.pixel_buffer_pool() }
            .ok_or_else(|| anyhow!("VideoToolbox session has no pixel buffer pool"))?;
        let mut raw: *mut CVPixelBuffer = ptr::null_mut();
        // SAFETY: a valid pool and out pointer.
        let status =
            unsafe { CVPixelBufferPool::create_pixel_buffer(None, &pool, NonNull::from(&mut raw)) };
        let raw = NonNull::new(raw)
            .filter(|_| status == kCVReturnSuccess)
            .ok_or_else(|| anyhow!("CVPixelBufferPoolCreatePixelBuffer failed ({status})"))?;
        // SAFETY: a Create function returns a +1 reference.
        let pb = unsafe { CFRetained::from_raw(raw) };

        let (w, h) = (f.width as usize, f.height as usize);
        let lock = CVPixelBufferLockFlags::empty();
        // SAFETY: a valid pixel buffer.
        let status = unsafe { CVPixelBufferLockBaseAddress(&pb, lock) };
        if status != kCVReturnSuccess {
            bail!("CVPixelBufferLockBaseAddress failed ({status})");
        }
        let (y, uv) = f.data.split_at(w * h);
        for (plane, src, rows) in [(0, y, h), (1, uv, h / 2)] {
            let dst = CVPixelBufferGetBaseAddressOfPlane(&pb, plane).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRowOfPlane(&pb, plane);
            if dst.is_null() || stride < w {
                // SAFETY: locked above with the same flags.
                unsafe { CVPixelBufferUnlockBaseAddress(&pb, lock) };
                bail!("pixel buffer plane {plane} unusable (stride {stride} for width {w})");
            }
            for (r, row) in src.chunks_exact(w).take(rows).enumerate() {
                // SAFETY: the pool makes buffers of the session size, so the
                // plane has `rows` rows of `stride >= w` bytes; locked above.
                unsafe { ptr::copy_nonoverlapping(row.as_ptr(), dst.add(r * stride), w) };
            }
        }
        // SAFETY: locked above with the same flags.
        unsafe { CVPixelBufferUnlockBaseAddress(&pb, lock) };

        // SAFETY: the extern statics are immutable CFStrings.
        unsafe {
            for (key, value) in [
                (
                    kCVImageBufferColorPrimariesKey,
                    kCVImageBufferColorPrimaries_ITU_R_709_2,
                ),
                (
                    kCVImageBufferTransferFunctionKey,
                    kCVImageBufferTransferFunction_ITU_R_709_2,
                ),
                (
                    kCVImageBufferYCbCrMatrixKey,
                    kCVImageBufferYCbCrMatrix_ITU_R_709_2,
                ),
            ] {
                pb.set_attachment(key, value, CVAttachmentMode::ShouldPropagate);
            }
        }
        Ok(pb)
    }

    fn encode_frame(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>> {
        if let Some(e) = &self.shared.lock().error {
            bail!("{e}"); // an earlier asynchronous error
        }
        let pb = self.pixel_buffer(f)?;
        let force = self.keyframe_requested.then(|| {
            // SAFETY: the extern static is an immutable CFString.
            unsafe {
                CFDictionary::<CFString, CFType>::from_slices(
                    &[kVTEncodeFrameOptionKey_ForceKeyFrame],
                    &[CFBoolean::new(true)],
                )
            }
        });
        let cm_pts = cm_time(pts);
        // SAFETY: a valid session, pixel buffer and options dictionary.
        let status = unsafe {
            self.session.encode_frame(
                &pb,
                cm_pts,
                cm_time(self.shared.frame_dur),
                force.as_deref().map(|d| d.as_opaque()),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if status != 0 {
            bail!("VTCompressionSessionEncodeFrame failed (OSStatus {status})");
        }
        self.keyframe_requested = false;
        self.submitted += 1;
        let emitted = self.shared.emitted.load(Ordering::Acquire);
        let pending = self.submitted.saturating_sub(emitted);
        if pending > MAX_PENDING {
            // SAFETY: a valid session.
            let status = unsafe { self.session.complete_frames(cm_pts) };
            if status != 0 {
                bail!("VTCompressionSessionCompleteFrames failed (OSStatus {status})");
            }
        }
        self.take_output()
    }

    /// Drains the samples the callback queued; fails on a callback error.
    fn take_output(&mut self) -> anyhow::Result<Vec<EncodedSample>> {
        let (samples, sets) = {
            let mut out = self.shared.lock();
            if let Some(e) = &out.error {
                bail!("{e}");
            }
            let samples: Vec<EncodedSample> = out.samples.drain(..).collect();
            (samples, out.sets.clone())
        };
        let Some(first) = samples.first() else {
            return Ok(samples);
        };
        if self.config.is_none() {
            let (Some((sps, pps)), true) = (sets, first.keyframe) else {
                bail!("first encoded sample is not a keyframe with parameter sets");
            };
            self.config = Some(AvcConfig {
                sps,
                pps,
                width: self.params.width,
                height: self.params.height,
            });
        }
        for s in &samples {
            if self.last_out_pts.is_some_and(|last| s.pts <= last) {
                bail!("encoder output out of order (pts {:?})", s.pts);
            }
            self.last_out_pts = Some(s.pts);
        }
        Ok(samples)
    }
}

impl VideoEncoder for VtEncoder {
    fn encode(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>> {
        let (w, h) = (self.params.width, self.params.height);
        if f.width != w || f.height != h || f.data.len() != (w * h * 3 / 2) as usize {
            bail!(
                "frame {}x{} ({} bytes) does not match encoder {w}x{h}",
                f.width,
                f.height,
                f.data.len()
            );
        }
        let r = self.encode_frame(f, pts);
        note_encode_result(self.kind, &r);
        r
    }

    fn config(&self) -> Option<AvcConfig> {
        self.config.clone()
    }

    fn request_keyframe(&mut self) {
        self.keyframe_requested = true;
    }
}

impl Drop for VtEncoder {
    fn drop(&mut self) {
        // SAFETY: a valid session. After CompleteFrames and Invalidate no
        // callback runs, so `shared` may be dropped afterwards.
        unsafe {
            let _ = self.session.complete_frames(kCMTimeInvalid);
            self.session.invalidate();
        }
    }
}

/// Hardware encoder if available, else the software one.
pub fn create_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(VtEncoder::new(p)?))
}

/// Always Apple's software encoder.
pub fn create_software_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(VtEncoder::new_software(p)?))
}

/// `d` in nanoseconds.
fn cm_time(d: Duration) -> CMTime {
    // SAFETY: plain value constructor.
    unsafe { CMTime::new(d.as_nanos() as i64, NANOS_PER_SEC) }
}

fn duration_of(t: CMTime) -> Option<Duration> {
    if !t.flags.contains(CMTimeFlags::Valid) || t.timescale <= 0 || t.value < 0 {
        return None;
    }
    let nanos = t.value as u128 * 1_000_000_000 / t.timescale as u128;
    Some(Duration::from_nanos(nanos as u64))
}

/// VT output callback (runs on a VideoToolbox thread).
unsafe extern "C-unwind" fn on_output(
    refcon: *mut c_void,
    _frame_refcon: *mut c_void,
    status: i32,
    _flags: VTEncodeInfoFlags,
    sbuf: *mut CMSampleBuffer,
) {
    // SAFETY: `refcon` is `Arc::as_ptr` of the encoder's `Shared`, which
    // outlives the session (see `VtEncoder::drop`).
    let shared = unsafe { &*refcon.cast::<Shared>() };
    let result = catch_unwind(AssertUnwindSafe(|| {
        if status != 0 {
            return Err(format!("VideoToolbox encode failed (OSStatus {status})"));
        }
        // NULL: the frame was dropped.
        // SAFETY: VT passes a valid sample buffer for the duration of the call.
        NonNull::new(sbuf)
            .map(|sb| unsafe { read_sample(sb.as_ref(), shared.frame_dur) })
            .transpose()
    }))
    .unwrap_or_else(|_| Err("panic in the encoder output callback".to_owned()));
    let mut out = shared.lock();
    match result {
        Ok(Some((sample, sets))) => match (&out.sets, sets) {
            (_, None) => out.samples.push_back(sample),
            (None, Some(sets)) => {
                out.sets = Some(sets);
                out.samples.push_back(sample);
            }
            (Some(old), Some(new)) if *old == new => out.samples.push_back(sample),
            (Some(_), Some(_)) => {
                out.error
                    .get_or_insert_with(|| "H.264 parameter sets changed mid-stream".to_owned());
            }
        },
        Ok(None) => {}
        Err(e) => {
            out.error.get_or_insert(e);
        }
    }
    drop(out);
    shared.emitted.fetch_add(1, Ordering::Release);
}

/// The sample, plus its parameter sets when it is a keyframe.
///
/// # Safety
/// `sb` must be a valid sample buffer from the compression session.
unsafe fn read_sample(
    sb: &CMSampleBuffer,
    default_dur: Duration,
) -> Result<(EncodedSample, Option<ParameterSets>), String> {
    // SAFETY (whole body): CoreMedia getters on a valid sample buffer.
    unsafe {
        let block = sb.data_buffer().ok_or("encoded sample has no data")?;
        let len = block.data_length();
        let mut data = vec![0u8; len];
        if len > 0 {
            let s = block.copy_data_bytes(0, len, NonNull::from(&mut data[..]).cast());
            if s != 0 {
                return Err(format!("CMBlockBufferCopyDataBytes failed (OSStatus {s})"));
            }
        }
        let keyframe = !not_sync(sb);
        let pts = duration_of(sb.presentation_time_stamp())
            .ok_or("encoded sample has no valid timestamp")?;
        let duration = duration_of(sb.duration())
            .filter(|d| !d.is_zero())
            .unwrap_or(default_dur);
        let sets = if keyframe {
            let fd = sb
                .format_description()
                .ok_or("keyframe has no format description")?;
            Some(parameter_sets(&fd)?)
        } else {
            None
        };
        let sample = EncodedSample {
            pts,
            duration,
            keyframe,
            data,
        };
        Ok((sample, sets))
    }
}

/// Whether the sample carries `NotSync = true` (no attachment: a sync sample).
///
/// # Safety
/// `sb` must be a valid sample buffer.
unsafe fn not_sync(sb: &CMSampleBuffer) -> bool {
    // SAFETY: the attachments array holds one CFDictionary<CFString, CFType>
    // per sample; the key is an immutable CFString.
    unsafe {
        let Some(arr) = sb.sample_attachments_array(false) else {
            return false;
        };
        let arr: &CFArray<CFDictionary<CFString, CFType>> = arr.cast_unchecked();
        let Some(dict) = arr.get(0) else {
            return false;
        };
        dict.get(kCMSampleAttachmentKey_NotSync)
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .is_some_and(|b| b.as_bool())
    }
}

/// SPS and PPS from an H.264 format description; requires 4-byte NAL lengths.
fn parameter_sets(fd: &CMFormatDescription) -> Result<ParameterSets, String> {
    let get = |index: usize| -> Result<(Vec<u8>, c_int), String> {
        let mut p: *const u8 = ptr::null();
        let mut n = 0usize;
        let mut nal_len: c_int = 0;
        // SAFETY: a valid H.264 format description and out pointers; the
        // returned bytes live as long as `fd` and are copied right away.
        let s = unsafe {
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                fd,
                index,
                &mut p,
                &mut n,
                ptr::null_mut(),
                &mut nal_len,
            )
        };
        if s != 0 || p.is_null() || n == 0 {
            return Err(format!("no H.264 parameter set {index} (OSStatus {s})"));
        }
        // SAFETY: VT returned `n` readable bytes at `p`.
        Ok((
            unsafe { std::slice::from_raw_parts(p, n) }.to_vec(),
            nal_len,
        ))
    };
    let (sps, nal_len) = get(0)?;
    let (pps, _) = get(1)?;
    if nal_len != 4 {
        return Err(format!("unexpected NAL length size {nal_len}"));
    }
    if sps[0] & 0x1f != 7 || pps[0] & 0x1f != 8 {
        return Err("parameter sets are not SPS + PPS".to_owned());
    }
    Ok((sps, pps))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> EncoderParams {
        EncoderParams {
            width: 320,
            height: 240,
            fps: 30,
            bitrate: 2_000_000,
            keyframe_interval: Duration::from_secs(1),
        }
    }

    /// The only test in this binary touching `HW_FAILED`, so no races.
    #[test]
    fn hardware_failure_makes_software_sticky() {
        HW_FAILED.store(false, Ordering::Relaxed);
        note_encode_result::<()>("software", &Err(anyhow!("boom")));
        assert!(
            !hardware_failed(),
            "software errors do not disable hardware"
        );
        note_encode_result("hardware", &Ok(()));
        assert!(!hardware_failed());
        note_encode_result::<()>("hardware", &Err(anyhow!("boom")));
        assert!(hardware_failed());
        let e = VtEncoder::new(&params()).expect("encoder");
        assert_eq!(e.encoder_kind(), "software");
        drop(e);
        HW_FAILED.store(false, Ordering::Relaxed);
    }

    #[test]
    fn cm_time_round_trips_durations() {
        for d in [
            Duration::ZERO,
            Duration::from_secs(1) / 30,
            Duration::from_secs(3600) + Duration::from_nanos(7),
        ] {
            assert_eq!(duration_of(cm_time(d)), Some(d));
        }
        // SAFETY: reading an immutable extern static.
        assert_eq!(duration_of(unsafe { kCMTimeInvalid }), None);
    }
}
