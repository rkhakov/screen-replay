#![cfg(windows)]
//! Media Foundation H.264 encoder: default (hardware, else software) and
//! forced software paths. Each test prints which encoder kind it exercised.
use sr_core::frame::Nv12Frame;
use sr_core::h264::EncodedSample;
use sr_core::platform::{EncoderParams, VideoEncoder};
use sr_win::{create_encoder, create_software_encoder, MfEncoder};
use std::time::Duration;

fn params(width: u32, height: u32, fps: u32) -> EncoderParams {
    EncoderParams {
        width,
        height,
        fps,
        bitrate: (width * height * fps / 10).clamp(2_000_000, 40_000_000),
        keyframe_interval: Duration::from_secs(1),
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

/// Frame `i` at `fps`, deliberately not a multiple of 100 ns (1/30 s).
fn pts(i: u32, fps: u32) -> Duration {
    Duration::from_secs(i as u64) / fps
}

/// Encodes `n` frames; checks `config()` is Some by the time the first sample
/// is returned. Calls `request_keyframe` before frame `kf_at` (if any).
fn run(
    enc: &mut dyn VideoEncoder,
    n: u32,
    w: u32,
    h: u32,
    fps: u32,
    kf_at: Option<u32>,
) -> Vec<EncodedSample> {
    let mut out = Vec::new();
    for i in 0..n {
        if kf_at == Some(i) {
            enc.request_keyframe();
        }
        let s = enc.encode(&gradient(w, h, i), pts(i, fps)).expect("encode");
        if !s.is_empty() {
            assert!(
                enc.config().is_some(),
                "config must be known with the first sample"
            );
        }
        out.extend(s);
    }
    out
}

/// The full set of checks for a 1280x720 30 fps, 90-frame run.
fn check_synthetic(enc: &mut dyn VideoEncoder) {
    let p = params(1280, 720, 30);
    let samples = run(enc, 90, p.width, p.height, p.fps, None);
    assert!(
        samples.len() >= 85,
        "only {} samples from 90 frames",
        samples.len()
    );
    assert!(samples[0].keyframe, "first sample must be a keyframe");
    assert_eq!(samples[0].pts, Duration::ZERO);
    let kf: Vec<usize> = samples
        .iter()
        .enumerate()
        .filter(|(_, s)| s.keyframe)
        .map(|(i, _)| i)
        .collect();
    eprintln!("keyframe indices: {kf:?}");
    assert!((3..=4).contains(&kf.len()), "keyframes at {kf:?}");
    for pair in kf.windows(2) {
        let gap = pair[1] - pair[0];
        assert!((27..=33).contains(&gap), "keyframe gap {gap} in {kf:?}");
    }
    for s in &samples {
        assert!(!s.data.is_empty());
        assert_eq!(s.duration, Duration::from_secs(1) / 30);
        // AVCC: the first 4-byte length covers a NAL inside the sample.
        let len = u32::from_be_bytes(s.data[..4].try_into().unwrap()) as usize;
        assert!(len > 0 && len + 4 <= s.data.len());
    }
    let cfg = enc.config().expect("config");
    assert_eq!(cfg.sps[0] & 0x1f, 7);
    assert_eq!(cfg.pps[0] & 0x1f, 8);
    assert_eq!((cfg.width, cfg.height), (1280, 720));
}

fn check_pts(enc: &mut dyn VideoEncoder) {
    let samples = run(enc, 60, 640, 360, 30, None);
    assert!(samples.len() >= 55);
    let inputs: Vec<Duration> = (0..60).map(|i| pts(i, 30)).collect();
    for pair in samples.windows(2) {
        assert!(
            pair[1].pts > pair[0].pts,
            "pts not increasing: {:?} then {:?}",
            pair[0].pts,
            pair[1].pts
        );
    }
    for s in &samples {
        assert!(
            inputs.contains(&s.pts),
            "output pts {:?} is not an input pts",
            s.pts
        );
    }
}

fn check_forced_keyframe(enc: &mut dyn VideoEncoder) {
    // GOP is 30 frames; a keyframe requested before frame 10 must show up
    // within a few frames instead of at frame 30.
    let samples = run(enc, 20, 640, 360, 30, Some(10));
    let forced = samples
        .iter()
        .any(|s| s.keyframe && s.pts >= pts(10, 30) && s.pts <= pts(13, 30));
    let kf: Vec<Duration> = samples
        .iter()
        .filter(|s| s.keyframe)
        .map(|s| s.pts)
        .collect();
    assert!(forced, "no keyframe in frames 10..=13; keyframes at {kf:?}");
}

fn default_encoder(p: &EncoderParams) -> MfEncoder {
    let e = MfEncoder::new(p).expect("create encoder");
    eprintln!("exercised encoder kind: {}", e.encoder_kind());
    e
}

#[test]
fn encodes_synthetic_frames() {
    let mut e = default_encoder(&params(1280, 720, 30));
    check_synthetic(&mut e);
    // The boxed factory works too.
    let mut b = create_encoder(&params(1280, 720, 30)).expect("create_encoder");
    check_synthetic(b.as_mut());
}

#[test]
fn pts_monotonic() {
    let mut e = default_encoder(&params(640, 360, 30));
    check_pts(&mut e);
}

#[test]
fn request_keyframe_forces_keyframe() {
    let mut e = default_encoder(&params(640, 360, 30));
    check_forced_keyframe(&mut e);
}

#[test]
fn software_fallback_works() {
    let s = MfEncoder::new_software(&params(1280, 720, 30)).expect("software encoder");
    assert_eq!(s.encoder_kind(), "software");
    let mut b = create_software_encoder(&params(1280, 720, 30)).expect("software encoder");
    check_synthetic(b.as_mut());
    let mut b = create_software_encoder(&params(640, 360, 30)).expect("software encoder");
    check_pts(b.as_mut());
    let mut b = create_software_encoder(&params(640, 360, 30)).expect("software encoder");
    check_forced_keyframe(b.as_mut());
}

#[test]
fn odd_free_sizes() {
    for (w, h) in [(64, 64), (3840, 2160)] {
        let p = params(w, h, 30);
        let mut e = default_encoder(&p);
        let samples = run(&mut e, 5, w, h, 30, None);
        assert!(!samples.is_empty(), "{w}x{h}: no samples from 5 frames");
        assert_eq!(e.config().map(|c| (c.width, c.height)), Some((w, h)));
        let mut s = create_software_encoder(&p).expect("software encoder");
        assert!(
            !run(s.as_mut(), 5, w, h, 30, None).is_empty(),
            "{w}x{h} software"
        );
    }
}

#[test]
fn rejects_wrong_frame_size() {
    let mut e = create_software_encoder(&params(640, 360, 30)).expect("software encoder");
    let bad = gradient(320, 180, 0);
    assert!(e.encode(&bad, Duration::ZERO).is_err());
}

/// The engine opens the MP4 as soon as `config()` is Some, so it must not
/// expose a header-only config that in-band parameter sets could replace.
fn check_config_after_first_sample(enc: &mut dyn VideoEncoder) {
    assert!(enc.config().is_none(), "config before any sample");
    for i in 0..10 {
        let s = enc
            .encode(&gradient(640, 360, i), pts(i, 30))
            .expect("encode");
        if s.is_empty() {
            assert!(
                enc.config().is_none(),
                "config before the first sample (frame {i})"
            );
            continue;
        }
        let cfg = enc.config().expect("config with the first sample");
        assert_eq!(cfg.sps[0] & 0x1f, 7);
        assert_eq!(cfg.pps[0] & 0x1f, 8);
        assert_eq!((cfg.width, cfg.height), (640, 360));
        return;
    }
    panic!("no sample from 10 frames");
}

#[test]
fn config_only_after_first_sample() {
    let mut b = create_encoder(&params(640, 360, 30)).expect("create_encoder");
    check_config_after_first_sample(b.as_mut());
    let mut b = create_software_encoder(&params(640, 360, 30)).expect("software encoder");
    check_config_after_first_sample(b.as_mut());
}
