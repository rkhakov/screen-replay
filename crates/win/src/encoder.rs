//! Media Foundation H.264 encoder: a hardware MFT (asynchronous) when one is
//! available and accepts the settings, otherwise the Microsoft software
//! encoder (`CLSID_MSH264EncoderMFT`, synchronous).
//!
//! Settings: CBR at `bitrate`, GOP = `fps * keyframe_interval`, low latency,
//! no B-frames (the fMP4 writer has no composition offsets and uses pts as
//! decode time), profile High with a fallback to Main.
//!
//! Output is Annex B, converted to AVCC with [`annexb_to_avcc`]; SPS/PPS come
//! from the first keyframe's in-band parameter sets, else from
//! `MF_MT_MPEG_SEQUENCE_HEADER` of the output type. `config()` is None until
//! the first sample is returned, so it never changes once visible. Output samples may lag input by a few frames; there is
//! no flush (the trait has none), so the last few frames of a stream are
//! dropped with the encoder.
//!
//! Threading: the encoder is created and used on one thread (the engine
//! thread), which is put into the COM MTA by [`MfEncoder::new`]. COM is never
//! uninitialised on that thread (the init lives as long as the thread).
use anyhow::{anyhow, bail, Context};
use sr_core::frame::Nv12Frame;
use sr_core::h264::{annexb_to_avcc, AvcConfig, EncodedSample};
use sr_core::platform::{EncoderParams, VideoEncoder};
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};
use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::VARIANT;

/// How long `encode` waits for an async MFT to ask for input.
const NEED_INPUT_TIMEOUT: Duration = Duration::from_secs(2);

/// 100-ns units per second (MF sample time).
const HNS_PER_SEC: i64 = 10_000_000;

/// Set once a hardware encoder failed inside `encode`: from then on this
/// process creates software encoders only (otherwise the engine's
/// recreate-on-failure would pick the same failing MFT again forever).
static HW_FAILED: AtomicBool = AtomicBool::new(false);

fn hardware_failed() -> bool {
    HW_FAILED.load(Ordering::Relaxed)
}

/// Records an `encode` result: a hardware error makes software sticky.
fn note_encode_result<T>(kind: &str, r: &anyhow::Result<T>) {
    if let (Err(e), "hardware") = (r, kind) {
        if !HW_FAILED.swap(true, Ordering::Relaxed) {
            eprintln!("sr-win: hardware H.264 encoder failed ({e:#}); software from now on");
        }
    }
}

fn to_hns(d: Duration) -> i64 {
    (d.as_nanos() / 100) as i64
}

/// Joins the calling thread to the MTA (once per thread is enough; repeated
/// calls are cheap) and starts Media Foundation once per process.
fn init_com_and_mf() -> anyhow::Result<()> {
    // SAFETY: plain COM/MF initialisation calls.
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        if hr == RPC_E_CHANGED_MODE {
            // The thread is already STA. MFTs work from an STA too; carry on.
            eprintln!("sr-win: encoder thread is STA (RPC_E_CHANGED_MODE), continuing");
        } else if hr.is_err() {
            return Err(anyhow!(windows::core::Error::from(hr))).context("CoInitializeEx");
        }
    }
    static MF: OnceLock<Result<(), String>> = OnceLock::new();
    MF.get_or_init(|| {
        // SAFETY: MFStartup has no preconditions; never paired with MFShutdown
        // (MF stays up for the life of the process).
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(|e| e.to_string())
    })
    .clone()
    .map_err(|e| anyhow!("MFStartup: {e}"))
}

/// H.264 encoder on a Media Foundation transform. See the module docs.
pub struct MfEncoder {
    mft: IMFTransform,
    codec: Option<ICodecAPI>,
    /// Some for an async (hardware) MFT.
    events: Option<IMFMediaEventGenerator>,
    /// Some when the MFT came from `MFTEnumEx`; shut down on drop.
    activate: Option<IMFActivate>,
    kind: &'static str,
    in_id: u32,
    out_id: u32,
    /// The MFT allocates output samples itself.
    provides_samples: bool,
    out_buf_size: u32,
    params: EncoderParams,
    frame_hns: i64,
    frame_dur: Duration,
    config: Option<AvcConfig>,
    /// Input (sample time, exact pts) not yet matched by an output sample.
    pending: VecDeque<(i64, Duration)>,
    last_out_pts: Option<Duration>,
    /// Async MFT: `METransformNeedInput` events not yet answered.
    need_input: u32,
    keyframe_requested: bool,
    force_keyframe_warned: bool,
    thread: ThreadId,
}

// SAFETY: the windows-rs COM interfaces are not `Send`. An `MfEncoder` is
// created on the engine thread (joined to the MTA in `new`) and used only
// there; `VideoEncoder: Send` is needed so the engine can own it in a boxed
// factory result, not to use it from several threads. Each call
// debug-asserts it runs on the creating thread.
unsafe impl Send for MfEncoder {}

impl MfEncoder {
    /// Hardware encoder if one is available and accepts the settings, else software.
    pub fn new(p: &EncoderParams) -> anyhow::Result<Self> {
        init_com_and_mf()?;
        if hardware_failed() {
            eprintln!("sr-win: hardware H.264 encoder failed earlier; using software");
            return Self::new_software(p);
        }
        match Self::new_hardware(p) {
            Ok(e) => Ok(e),
            Err(e) => {
                eprintln!("sr-win: hardware H.264 encoder unavailable ({e:#}); using software");
                Self::new_software(p)
            }
        }
    }

    /// The Microsoft software encoder (synchronous MFT).
    pub fn new_software(p: &EncoderParams) -> anyhow::Result<Self> {
        init_com_and_mf()?;
        // SAFETY: COM is initialised on this thread.
        let mft: IMFTransform =
            unsafe { CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER) }
                .context("create MS H.264 encoder MFT")?;
        let e = Self::configure(mft, None, None, "software", p)?;
        eprintln!("sr-win: using software H.264 encoder (Microsoft H.264 Encoder MFT)");
        Ok(e)
    }

    /// "hardware" or "software".
    pub fn encoder_kind(&self) -> &'static str {
        self.kind
    }

    fn new_hardware(p: &EncoderParams) -> anyhow::Result<Self> {
        let input = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };
        let output = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        // SAFETY: out-pointers are valid; the array is CoTaskMem-allocated and
        // freed below after its entries are moved out.
        let activates: Vec<IMFActivate> = unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&input),
                Some(&output),
                &mut list,
                &mut count,
            )
            .context("MFTEnumEx")?;
            if list.is_null() {
                Vec::new()
            } else {
                let v = std::slice::from_raw_parts_mut(list, count as usize)
                    .iter_mut()
                    .filter_map(Option::take)
                    .collect();
                CoTaskMemFree(Some(list as *const _));
                v
            }
        };
        if activates.is_empty() {
            bail!("no hardware H.264 encoder MFT");
        }
        let mut last_err = None;
        for act in activates {
            let name = friendly_name(&act);
            match Self::activate_hardware(&act, p) {
                Ok(e) => {
                    eprintln!("sr-win: using hardware H.264 encoder ({name})");
                    return Ok(e);
                }
                Err(e) => {
                    // SAFETY: valid activation object; the MFT is not used further.
                    let _ = unsafe { act.ShutdownObject() };
                    last_err = Some(e.context(name));
                }
            }
        }
        Err(last_err.expect("at least one activate was tried"))
    }

    fn activate_hardware(act: &IMFActivate, p: &EncoderParams) -> anyhow::Result<Self> {
        // SAFETY: COM calls on valid interfaces on this (MTA) thread.
        unsafe {
            let mft: IMFTransform = act.ActivateObject().context("ActivateObject")?;
            let attrs = mft.GetAttributes().context("GetAttributes")?;
            let events = if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
                attrs
                    .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                    .context("MF_TRANSFORM_ASYNC_UNLOCK")?;
                Some(
                    mft.cast::<IMFMediaEventGenerator>()
                        .context("async MFT without events")?,
                )
            } else {
                None
            };
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
            Self::configure(mft, events, Some(act.clone()), "hardware", p)
        }
    }

    /// Applies codec settings and media types and starts streaming.
    fn configure(
        mft: IMFTransform,
        events: Option<IMFMediaEventGenerator>,
        activate: Option<IMFActivate>,
        kind: &'static str,
        p: &EncoderParams,
    ) -> anyhow::Result<Self> {
        if p.fps == 0 || p.width == 0 || p.height == 0 {
            bail!("invalid encoder params {p:?}");
        }
        let codec = mft.cast::<ICodecAPI>().ok();
        let gop = ((p.fps as f64 * p.keyframe_interval.as_secs_f64()).round() as u32).max(1);
        if let Some(c) = &codec {
            set_codec(
                c,
                &CODECAPI_AVEncCommonRateControlMode,
                (eAVEncCommonRateControlMode_CBR.0 as u32).into(),
            );
            set_codec(c, &CODECAPI_AVEncCommonMeanBitRate, p.bitrate.into());
            set_codec(c, &CODECAPI_AVEncMPVGOPSize, gop.into());
            set_codec(c, &CODECAPI_AVEncMPVDefaultBPictureCount, 0u32.into());
            set_codec(c, &CODECAPI_AVLowLatencyMode, true.into());
        }

        let (mut in_id, mut out_id) = (0u32, 0u32);
        // SAFETY: COM calls on a valid MFT; E_NOTIMPL means ids are 0.
        unsafe {
            let _ = mft.GetStreamIDs(
                std::slice::from_mut(&mut in_id),
                std::slice::from_mut(&mut out_id),
            );
        }

        // Output type first (encoders need it before the input type).
        let set_out = |profile: eAVEncH264VProfile| -> windows::core::Result<()> {
            // SAFETY: COM calls on valid objects.
            unsafe {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                t.SetUINT32(&MF_MT_AVG_BITRATE, p.bitrate)?;
                set_video_common(&t, p)?;
                t.SetUINT32(&MF_MT_MPEG2_PROFILE, profile.0 as u32)?;
                mft.SetOutputType(out_id, &t, 0)
            }
        };
        if let Err(e) = set_out(eAVEncH264VProfile_High) {
            eprintln!("sr-win: {kind} encoder rejected High profile ({e}); trying Main");
            set_out(eAVEncH264VProfile_Main).context("SetOutputType (H.264 Main)")?;
        }
        set_input_type(&mft, in_id, p).context("SetInputType (NV12)")?;

        let frame_hns = HNS_PER_SEC / p.fps as i64;
        let mut enc = Self {
            mft,
            codec,
            events,
            activate,
            kind,
            in_id,
            out_id,
            provides_samples: false,
            out_buf_size: 0,
            params: p.clone(),
            frame_hns,
            frame_dur: Duration::from_secs(1) / p.fps,
            config: None,
            pending: VecDeque::new(),
            last_out_pts: None,
            need_input: 0,
            keyframe_requested: false,
            force_keyframe_warned: false,
            thread: thread::current().id(),
        };
        enc.refresh_output_info()?;
        // SAFETY: COM calls on a valid MFT.
        unsafe {
            enc.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .context("BEGIN_STREAMING")?;
            enc.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .context("START_OF_STREAM")?;
        }
        Ok(enc)
    }

    /// Re-reads output stream info and the sequence header of the output type.
    fn refresh_output_info(&mut self) -> anyhow::Result<()> {
        // SAFETY: COM calls on a valid MFT.
        unsafe {
            let info = self
                .mft
                .GetOutputStreamInfo(self.out_id)
                .context("GetOutputStreamInfo")?;
            let flags = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0
                | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
            self.provides_samples = info.dwFlags & flags != 0;
            // Software encoder reports 0 sometimes; a raw frame always fits.
            let raw = self.params.width * self.params.height * 3 / 2;
            self.out_buf_size = info.cbSize.max(raw);
        }
        self.read_sequence_header()
    }

    /// Applies `MF_MT_MPEG_SEQUENCE_HEADER` of the current output type, if any.
    fn read_sequence_header(&mut self) -> anyhow::Result<()> {
        // SAFETY: COM calls on a valid MFT.
        let hdr = unsafe { self.mft.GetOutputCurrentType(self.out_id) }
            .ok()
            .and_then(|t| blob(&t, &MF_MT_MPEG_SEQUENCE_HEADER));
        if let Some(hdr) = hdr {
            let (_, sps, pps) = annexb_to_avcc(&hdr);
            self.update_config(sps, pps)?;
        }
        Ok(())
    }

    /// Takes SPS/PPS from the sequence header or in-band. A missing one keeps
    /// the stored value. New parameter sets replace the stored ones until the
    /// first sample is returned (so the first keyframe's in-band sets win over
    /// the header); after that a change is an error, since the muxer has only
    /// the first config and the file would not decode.
    fn update_config(&mut self, sps: Option<Vec<u8>>, pps: Option<Vec<u8>>) -> anyhow::Result<()> {
        let old = self.config.as_ref();
        let (Some(sps), Some(pps)) = (
            sps.or_else(|| old.map(|c| c.sps.clone())),
            pps.or_else(|| old.map(|c| c.pps.clone())),
        ) else {
            return Ok(()); // still incomplete
        };
        if old.is_some_and(|c| c.sps == sps && c.pps == pps) {
            return Ok(());
        }
        if old.is_some() && self.last_out_pts.is_some() {
            bail!("{} encoder changed SPS/PPS mid-stream", self.kind);
        }
        self.config = Some(AvcConfig {
            sps,
            pps,
            width: self.params.width,
            height: self.params.height,
        });
        Ok(())
    }

    fn input_sample(&self, f: &Nv12Frame, hns: i64) -> anyhow::Result<IMFSample> {
        let len = f.data.len() as u32;
        // SAFETY: the locked buffer is at least `len` bytes (MFCreateMemoryBuffer(len)).
        unsafe {
            let buf = MFCreateMemoryBuffer(len)?;
            let mut ptr = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(f.data.as_ptr(), ptr, f.data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(len)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buf)?;
            s.SetSampleTime(hns)?;
            s.SetSampleDuration(self.frame_hns)?;
            Ok(s)
        }
    }

    fn apply_keyframe_request(&mut self) {
        if !self.keyframe_requested {
            return;
        }
        self.keyframe_requested = false;
        let ok = self.codec.as_ref().is_some_and(|c| {
            // SAFETY: COM call on a valid ICodecAPI.
            unsafe { c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32)) }.is_ok()
        });
        if !ok && !self.force_keyframe_warned {
            // Unsupported by this encoder: request_keyframe is a no-op.
            eprintln!(
                "sr-win: {} encoder cannot force a keyframe; ignoring",
                self.kind
            );
            self.force_keyframe_warned = true;
        }
    }

    fn encode_sync(
        &mut self,
        sample: &IMFSample,
        out: &mut Vec<EncodedSample>,
    ) -> anyhow::Result<()> {
        // SAFETY: COM call on a valid MFT.
        let mut r = unsafe { self.mft.ProcessInput(self.in_id, sample, 0) };
        if matches!(&r, Err(e) if e.code() == MF_E_NOTACCEPTING) {
            while self.process_output(out)? {}
            // SAFETY: as above.
            r = unsafe { self.mft.ProcessInput(self.in_id, sample, 0) };
        }
        r.context("ProcessInput")?;
        while self.process_output(out)? {}
        Ok(())
    }

    fn encode_async(
        &mut self,
        sample: &IMFSample,
        out: &mut Vec<EncodedSample>,
    ) -> anyhow::Result<()> {
        let deadline = Instant::now() + NEED_INPUT_TIMEOUT;
        while self.need_input == 0 {
            match self.next_event(Some(deadline))? {
                Some(ev) => self.handle_event(ev, out)?,
                None => bail!(
                    "{} encoder did not ask for input within {NEED_INPUT_TIMEOUT:?}",
                    self.kind
                ),
            }
        }
        self.need_input -= 1;
        // SAFETY: COM call on a valid MFT.
        unsafe { self.mft.ProcessInput(self.in_id, sample, 0) }.context("ProcessInput")?;
        // Collect whatever is ready now; the rest comes with later calls.
        while let Some(ev) = self.next_event(None)? {
            self.handle_event(ev, out)?;
        }
        Ok(())
    }

    /// Next async event; polls until `deadline` (None: only what is queued now).
    fn next_event(&self, deadline: Option<Instant>) -> anyhow::Result<Option<u32>> {
        let gen = self.events.as_ref().expect("async MFT");
        loop {
            // SAFETY: COM call on a valid event generator; NO_WAIT never blocks.
            match unsafe { gen.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(ev) => {
                    // SAFETY: valid event.
                    let (ty, status) = unsafe { (ev.GetType()?, ev.GetStatus()?) };
                    status.ok().context("encoder event failed")?;
                    return Ok(Some(ty));
                }
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => match deadline {
                    Some(d) if Instant::now() < d => thread::sleep(Duration::from_micros(250)),
                    _ => return Ok(None),
                },
                Err(e) => return Err(e).context("GetEvent"),
            }
        }
    }

    fn handle_event(&mut self, ty: u32, out: &mut Vec<EncodedSample>) -> anyhow::Result<()> {
        if ty == METransformNeedInput.0 as u32 {
            self.need_input += 1;
        } else if ty == METransformHaveOutput.0 as u32 {
            self.process_output(out)?;
        }
        Ok(())
    }

    /// One `ProcessOutput`. Ok(false) when the MFT needs more input.
    fn process_output(&mut self, out: &mut Vec<EncodedSample>) -> anyhow::Result<bool> {
        loop {
            let sample = if self.provides_samples {
                None
            } else {
                // SAFETY: plain MF allocations.
                unsafe {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(self.out_buf_size)?)?;
                    Some(s)
                }
            };
            let mut buf = MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: self.out_id,
                pSample: ManuallyDrop::new(sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            };
            let mut status = 0u32;
            // SAFETY: COM call on a valid MFT; the buffer's sample/events are
            // taken back below so their references are released exactly once.
            let r = unsafe {
                self.mft
                    .ProcessOutput(0, std::slice::from_mut(&mut buf), &mut status)
            };
            let sample = unsafe { ManuallyDrop::take(&mut buf.pSample) };
            drop(unsafe { ManuallyDrop::take(&mut buf.pEvents) });
            match r {
                Ok(()) => {
                    if let Some(s) = sample {
                        self.take_output(&s, out)?;
                    }
                    return Ok(true);
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    // SAFETY: COM calls on a valid MFT.
                    unsafe {
                        let t = self
                            .mft
                            .GetOutputAvailableType(self.out_id, 0)
                            .context("stream change")?;
                        self.mft
                            .SetOutputType(self.out_id, &t, 0)
                            .context("stream change")?;
                    }
                    self.refresh_output_info()?;
                }
                Err(e) => return Err(e).context("ProcessOutput"),
            }
        }
    }

    fn take_output(&mut self, s: &IMFSample, out: &mut Vec<EncodedSample>) -> anyhow::Result<()> {
        // SAFETY: COM calls on a valid sample; the locked range is `len` bytes.
        let (bytes, time, clean) = unsafe {
            let buf = s.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut ptr, None, Some(&mut len))?;
            let bytes = if len == 0 || ptr.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(ptr, len as usize).to_vec()
            };
            buf.Unlock()?;
            let clean = s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            (bytes, s.GetSampleTime()?, clean)
        };
        if bytes.is_empty() {
            return Ok(());
        }
        let (data, sps, pps) = annexb_to_avcc(&bytes);
        let had_headers = sps.is_some() || pps.is_some();
        self.update_config(sps, pps)?;
        if data.is_empty() {
            if had_headers {
                return Ok(()); // headers-only output; the frame follows
            }
            bail!("{} encoder output is not Annex B H.264", self.kind);
        }
        let keyframe = clean || has_idr(&data);
        if self.config.is_none() {
            // Some encoders publish the header only after the first output.
            self.read_sequence_header()?;
        }
        if self.config.is_none() {
            bail!("{} encoder produced a sample before SPS/PPS", self.kind);
        }
        let pts = self.match_pts(time);
        if self.last_out_pts.is_some_and(|last| pts <= last) {
            bail!("{} encoder output out of order (pts {pts:?})", self.kind);
        }
        self.last_out_pts = Some(pts);
        out.push(EncodedSample {
            pts,
            duration: self.frame_dur,
            keyframe,
            data,
        });
        Ok(())
    }

    fn encode_frame(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>> {
        let hns = to_hns(pts);
        let sample = self.input_sample(f, hns)?;
        self.apply_keyframe_request();
        self.pending.push_back((hns, pts));
        let mut out = Vec::new();
        if self.events.is_some() {
            self.encode_async(&sample, &mut out)?;
        } else {
            self.encode_sync(&sample, &mut out)?;
        }
        Ok(out)
    }

    /// The exact input pts for an output sample time (inputs the encoder
    /// dropped are skipped); falls back to the 100-ns time itself.
    fn match_pts(&mut self, hns: i64) -> Duration {
        while let Some(&(t, pts)) = self.pending.front() {
            if t > hns {
                break;
            }
            self.pending.pop_front();
            if t == hns {
                return pts;
            }
        }
        Duration::from_nanos(hns.max(0) as u64 * 100)
    }
}

impl VideoEncoder for MfEncoder {
    fn encode(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>> {
        debug_assert_eq!(
            thread::current().id(),
            self.thread,
            "MfEncoder used off its thread"
        );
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
        debug_assert_eq!(
            thread::current().id(),
            self.thread,
            "MfEncoder used off its thread"
        );
        // Hidden until the first sample is returned: until then in-band
        // parameter sets may still replace the header's (see `update_config`),
        // and the engine opens the file as soon as this is Some.
        self.last_out_pts.as_ref()?;
        self.config.clone()
    }

    fn request_keyframe(&mut self) {
        debug_assert_eq!(
            thread::current().id(),
            self.thread,
            "MfEncoder used off its thread"
        );
        self.keyframe_requested = true;
    }
}

impl Drop for MfEncoder {
    fn drop(&mut self) {
        // SAFETY: COM calls on valid objects; errors are irrelevant at teardown.
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Some(a) = &self.activate {
                let _ = a.ShutdownObject();
            }
        }
    }
}

/// Hardware encoder if available, else the software one.
pub fn create_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(MfEncoder::new(p)?))
}

/// Always the Microsoft software encoder.
pub fn create_software_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(MfEncoder::new_software(p)?))
}

/// Best effort: a rejected setting is logged, not fatal (encoders differ in
/// what they support). B-frames are still guarded: out-of-order output fails
/// `encode`.
fn set_codec(c: &ICodecAPI, api: &GUID, v: VARIANT) {
    // SAFETY: COM call on a valid ICodecAPI.
    if let Err(e) = unsafe { c.SetValue(api, &v) } {
        eprintln!("sr-win: encoder setting {api:?} rejected: {e}");
    }
}

/// Frame size, rate, square pixels, progressive.
fn set_video_common(t: &IMFMediaType, p: &EncoderParams) -> windows::core::Result<()> {
    // SAFETY: COM calls on a valid media type.
    unsafe {
        t.SetUINT64(
            &MF_MT_FRAME_SIZE,
            ((p.width as u64) << 32) | p.height as u64,
        )?;
        t.SetUINT64(&MF_MT_FRAME_RATE, ((p.fps as u64) << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
    }
}

/// NV12, stride = width. Tries a fresh type, then the MFT's own NV12 types.
fn set_input_type(mft: &IMFTransform, in_id: u32, p: &EncoderParams) -> windows::core::Result<()> {
    // SAFETY: COM calls on valid objects.
    unsafe {
        let fill = |t: &IMFMediaType| -> windows::core::Result<()> {
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            t.SetUINT32(&MF_MT_DEFAULT_STRIDE, p.width)?;
            set_video_common(t, p)
        };
        let t = MFCreateMediaType()?;
        fill(&t)?;
        let first = match mft.SetInputType(in_id, &t, 0) {
            Ok(()) => return Ok(()),
            Err(e) => e,
        };
        let mut i = 0;
        while let Ok(t) = mft.GetInputAvailableType(in_id, i) {
            i += 1;
            if t.GetGUID(&MF_MT_SUBTYPE).ok() != Some(MFVideoFormat_NV12) {
                continue;
            }
            fill(&t)?;
            if mft.SetInputType(in_id, &t, 0).is_ok() {
                return Ok(());
            }
        }
        Err(first)
    }
}

fn blob(attrs: &IMFAttributes, key: &GUID) -> Option<Vec<u8>> {
    // SAFETY: the buffer is exactly the reported blob size.
    unsafe {
        let n = attrs.GetBlobSize(key).ok()?;
        let mut v = vec![0u8; n as usize];
        attrs.GetBlob(key, &mut v, None).ok()?;
        Some(v).filter(|v| !v.is_empty())
    }
}

fn friendly_name(act: &IMFActivate) -> String {
    // SAFETY: the string is CoTaskMem-allocated by MF and freed here.
    unsafe {
        let mut s = PWSTR::null();
        let mut n = 0u32;
        if act
            .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut s, &mut n)
            .is_err()
        {
            return "unnamed MFT".into();
        }
        let name = s.to_string().unwrap_or_default();
        CoTaskMemFree(Some(s.0 as *const _));
        name
    }
}

/// Whether AVCC `data` contains an IDR slice (NAL type 5).
fn has_idr(data: &[u8]) -> bool {
    let mut i = 0;
    while i + 4 < data.len() {
        let len = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        if data[i + 4] & 0x1f == 5 {
            return true;
        }
        i += 4 + len;
    }
    false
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
        let e = MfEncoder::new(&params()).expect("encoder");
        assert_eq!(e.encoder_kind(), "software");
        drop(e);
        HW_FAILED.store(false, Ordering::Relaxed);
    }

    fn sw_encoder() -> MfEncoder {
        MfEncoder::new_software(&params()).expect("software encoder")
    }

    #[test]
    fn in_band_parameter_sets_replace_header_before_first_sample() {
        let mut e = sw_encoder();
        e.config = None;
        e.update_config(Some(vec![0x67, 1]), Some(vec![0x68, 1]))
            .unwrap();
        e.update_config(Some(vec![0x67, 2]), None).unwrap();
        let c = e.config.clone().unwrap();
        assert_eq!((c.sps, c.pps), (vec![0x67, 2], vec![0x68, 1]));
        assert_eq!((c.width, c.height), (320, 240));
    }

    #[test]
    fn parameter_set_change_after_first_sample_is_an_error() {
        let mut e = sw_encoder();
        e.config = None;
        e.update_config(Some(vec![0x67, 1]), Some(vec![0x68, 1]))
            .unwrap();
        e.last_out_pts = Some(Duration::ZERO);
        // Same sets again: fine.
        e.update_config(Some(vec![0x67, 1]), Some(vec![0x68, 1]))
            .unwrap();
        assert!(e.update_config(None, Some(vec![0x68, 9])).is_err());
    }

    #[test]
    fn config_hidden_until_first_sample() {
        let mut e = sw_encoder();
        e.config = None;
        e.update_config(Some(vec![0x67, 1]), Some(vec![0x68, 1]))
            .unwrap(); // header
        assert_eq!(VideoEncoder::config(&e), None);
        e.update_config(Some(vec![0x67, 2]), Some(vec![0x68, 2]))
            .unwrap(); // in-band
        e.last_out_pts = Some(Duration::ZERO); // first sample returned
        let c = VideoEncoder::config(&e).expect("config after first sample");
        assert_eq!((c.sps, c.pps), (vec![0x67, 2], vec![0x68, 2]));
    }

    #[test]
    fn incomplete_parameter_sets_leave_config_unset() {
        let mut e = sw_encoder();
        e.config = None;
        e.update_config(Some(vec![0x67, 1]), None).unwrap();
        assert!(e.config.is_none());
    }
}
