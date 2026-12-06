#![cfg(target_os = "macos")]
//! VideoToolbox H.264 encoder: default (hardware first) and forced software
//! paths. Each test prints which encoder kind it exercised.
use sr_core::fmp4::Fmp4Writer;
use sr_core::frame::Nv12Frame;
use sr_core::h264::EncodedSample;
use sr_core::platform::{EncoderParams, VideoEncoder};
use sr_mac::{create_encoder, create_software_encoder, VtEncoder};
use std::time::Duration;

fn params(width: u32, height: u32, fps: u32, keyframe_secs: u64) -> EncoderParams {
    EncoderParams {
        width,
        height,
        fps,
        bitrate: (width * height * fps / 10).clamp(2_000_000, 40_000_000),
        keyframe_interval: Duration::from_secs(keyframe_secs),
    }
}

/// Mid-gray (limited range) frame.
fn gray(w: u32, h: u32) -> Nv12Frame {
    let (wu, hu) = (w as usize, h as usize);
    let mut data = vec![126u8; wu * hu];
    data.resize(wu * hu * 3 / 2, 128);
    Nv12Frame {
        width: w,
        height: h,
        data,
    }
}

/// Moving diagonal gradient, so every frame differs.
fn gradient(w: u32, h: u32, i: u32) -> Nv12Frame {
    let (wu, hu) = (w as usize, h as usize);
    let mut data = vec![0u8; wu * hu * 3 / 2];
    for y in 0..hu {
        for x in 0..wu {
            data[y * wu + x] = 16 + ((x + y + i as usize * 8) % 220) as u8;
        }
    }
    for (k, v) in data[wu * hu..].iter_mut().enumerate() {
        *v = 128u8.wrapping_add(((k / 2 + i as usize) % 32) as u8);
    }
    Nv12Frame {
        width: w,
        height: h,
        data,
    }
}

/// Frame `i` at `fps`.
fn pts(i: u32, fps: u32) -> Duration {
    Duration::from_secs(i as u64) / fps
}

/// Encodes `n` frames from `frame`; checks `config()` is Some by the time the
/// first sample is returned. Calls `request_keyframe` before frame `kf_at`.
fn run(
    enc: &mut dyn VideoEncoder,
    n: u32,
    fps: u32,
    kf_at: Option<u32>,
    frame: impl Fn(u32) -> Nv12Frame,
) -> Vec<EncodedSample> {
    let mut out = Vec::new();
    for i in 0..n {
        if kf_at == Some(i) {
            enc.request_keyframe();
        }
        let s = enc.encode(&frame(i), pts(i, fps)).expect("encode");
        if !s.is_empty() {
            assert!(
                enc.config().is_some(),
                "config must be known with the first sample"
            );
        } else if out.is_empty() {
            assert!(enc.config().is_none(), "config before the first sample");
        }
        out.extend(s);
    }
    out
}

fn keyframe_indices(samples: &[EncodedSample]) -> Vec<usize> {
    samples
        .iter()
        .enumerate()
        .filter(|(_, s)| s.keyframe)
        .map(|(i, _)| i)
        .collect()
}

fn default_encoder(p: &EncoderParams) -> VtEncoder {
    let e = VtEncoder::new(p).expect("create encoder");
    eprintln!("exercised encoder kind: {}", e.encoder_kind());
    e
}

#[test]
fn first_sample_is_keyframe_with_config() {
    let p = params(1280, 720, 30, 1);
    let mut e = default_encoder(&p);
    let samples = run(&mut e, 30, 30, None, |_| gray(1280, 720));
    assert!(!samples.is_empty(), "no samples from 30 frames");
    assert!(samples[0].keyframe, "first sample must be a keyframe");
    assert_eq!(samples[0].pts, Duration::ZERO);
    let cfg = e.config().expect("config");
    assert_eq!(cfg.sps[0] & 0x1f, 7);
    assert_eq!(cfg.pps[0] & 0x1f, 8);
    assert_eq!((cfg.width, cfg.height), (1280, 720));
    // The boxed factory works too.
    let mut b = create_encoder(&p).expect("create_encoder");
    let samples = run(b.as_mut(), 30, 30, None, |_| gray(1280, 720));
    assert!(samples[0].keyframe);
    assert_eq!(b.config().expect("config").sps[0] & 0x1f, 7);
}

#[test]
fn samples_are_avcc() {
    let mut e = default_encoder(&params(1280, 720, 30, 1));
    let samples = run(&mut e, 30, 30, None, |i| gradient(1280, 720, i));
    assert!(samples.len() >= 25, "only {} samples", samples.len());
    let inputs: Vec<Duration> = (0..30).map(|i| pts(i, 30)).collect();
    for pair in samples.windows(2) {
        assert!(pair[1].pts > pair[0].pts, "pts not increasing");
    }
    for s in &samples {
        assert!(s.data.len() > 4);
        let len = u32::from_be_bytes(s.data[..4].try_into().unwrap()) as usize;
        assert!(
            len > 0 && len <= s.data.len() - 4,
            "first NAL length {len} vs sample {}",
            s.data.len()
        );
        assert!(inputs.contains(&s.pts), "pts {:?} is not an input", s.pts);
        assert_eq!(s.duration, Duration::from_secs(1) / 30);
    }
}

#[test]
fn keyframe_interval_respected() {
    let mut e = default_encoder(&params(640, 360, 10, 2));
    let samples = run(&mut e, 50, 10, None, |i| gradient(640, 360, i));
    assert!(samples.len() >= 45, "only {} samples", samples.len());
    let kf = keyframe_indices(&samples);
    eprintln!("keyframe indices: {kf:?}");
    assert_eq!(kf.len(), 3, "keyframes at {kf:?}");
    for (k, want) in kf.iter().zip([0usize, 20, 40]) {
        assert!(k.abs_diff(want) <= 2, "keyframes at {kf:?}");
    }
}

fn check_forced_keyframe(enc: &mut dyn VideoEncoder) {
    // GOP is 30 frames; a keyframe requested before frame 10 must show up
    // within a few frames instead of at frame 30.
    let samples = run(enc, 20, 30, Some(10), |i| gradient(640, 360, i));
    let kf: Vec<Duration> = samples
        .iter()
        .filter(|s| s.keyframe)
        .map(|s| s.pts)
        .collect();
    let forced = kf.iter().any(|&t| t >= pts(10, 30) && t <= pts(13, 30));
    assert!(forced, "no keyframe in frames 10..=13; keyframes at {kf:?}");
}

#[test]
fn request_keyframe_forces_idr() {
    let mut e = default_encoder(&params(640, 360, 30, 1));
    check_forced_keyframe(&mut e);
}

#[test]
fn encodes_min_and_max_sizes() {
    for (w, h) in [(64, 64), (4096, 2304)] {
        let p = params(w, h, 30, 1);
        let mut e = default_encoder(&p);
        let samples = run(&mut e, 8, 30, None, |i| gradient(w, h, i));
        assert!(!samples.is_empty(), "{w}x{h}: no samples from 8 frames");
        assert_eq!(e.config().map(|c| (c.width, c.height)), Some((w, h)));
    }
}

#[test]
fn software_encoder_works() {
    let s = VtEncoder::new_software(&params(1280, 720, 30, 1)).expect("software encoder");
    assert_eq!(s.encoder_kind(), "software");
    drop(s);
    let mut b = create_software_encoder(&params(1280, 720, 30, 1)).expect("software encoder");
    let samples = run(b.as_mut(), 30, 30, None, |i| gradient(1280, 720, i));
    assert!(samples.len() >= 25, "only {} samples", samples.len());
    assert!(samples[0].keyframe);
    assert_eq!(b.config().expect("config").sps[0] & 0x1f, 7);
    let mut b = create_software_encoder(&params(640, 360, 30, 1)).expect("software encoder");
    check_forced_keyframe(b.as_mut());
}

#[test]
fn rejects_wrong_frame_size() {
    let mut e = create_encoder(&params(640, 360, 30, 1)).expect("encoder");
    assert!(e.encode(&gray(320, 180), Duration::ZERO).is_err());
}

#[test]
fn output_plays_in_fmp4() {
    let mut e = default_encoder(&params(640, 360, 30, 1));
    let samples = run(&mut e, 75, 30, None, |i| gradient(640, 360, i));
    assert!(samples.len() >= 70, "only {} samples", samples.len());
    let cfg = e.config().expect("config");
    let mut w = Fmp4Writer::new(Vec::new(), &cfg, 90_000).expect("writer");
    for s in &samples {
        w.write_sample(s).expect("write");
    }
    let bytes = w.finish().expect("finish");
    let sum = sr_core::summarize(&bytes).expect("summary");
    assert_eq!(sum.sample_count, samples.len());
    assert_eq!((sum.width, sum.height), (640, 360));
    assert!(sum.fragments >= 2, "{sum:?}");
}
