//! Fragmented MP4 (ISO BMFF) writer for a single H.264 video track.
//!
//! Layout: `ftyp` + `moov` (init segment with empty sample tables and `mvex`),
//! then one `moof` + `mdat` pair per GOP. Each fragment is self-contained and
//! flushed to the output as soon as the next GOP starts, so a file cut short by
//! a crash still plays up to the last complete fragment. [`Fmp4Writer::finish`]
//! appends an `mfra` index (fragment start times and offsets): without it Media
//! Foundation (Movies & TV, Media Player) reports no duration. A crashed file
//! has no index and still plays, just without a known length.
use std::io::{self, Write};
use std::time::Duration;

use crate::h264::{AvcConfig, EncodedSample};

/// Movie (mvhd) timescale; the media timescale is passed to [`Fmp4Writer::new`].
const MOVIE_TIMESCALE: u32 = 1000;
const TRACK_ID: u32 = 1;
const SAMPLE_FLAGS_SYNC: u32 = 0x0200_0000;
const SAMPLE_FLAGS_NON_SYNC: u32 = 0x0101_0000;
/// trun: data-offset | sample-duration | sample-size | sample-flags.
const TRUN_FLAGS: u32 = 0x0000_0701;
/// tfhd: default-base-is-moof.
const TFHD_FLAGS: u32 = 0x0002_0000;
const UNITY_MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

/// Streams H.264 samples into a fragmented MP4, one fragment per GOP.
///
/// Samples arriving before the first keyframe are dropped (they cannot be
/// decoded). Timestamps are rebased so the first kept sample starts at 0.
pub struct Fmp4Writer<W: Write> {
    out: W,
    timescale: u32,
    base_pts: Option<Duration>,
    gop: Vec<EncodedSample>,
    sequence: u32,
    /// Bytes written to `out` so far.
    written: u64,
    /// (start time in media ticks, `moof` offset) per written fragment, for `mfra`.
    index: Vec<(u64, u64)>,
}

impl<W: Write> Fmp4Writer<W> {
    /// Writes the init segment (`ftyp` + `moov`). `timescale` is the media timescale (e.g. 90000).
    pub fn new(mut out: W, cfg: &AvcConfig, timescale: u32) -> io::Result<Self> {
        if cfg.sps.len() < 4 || cfg.pps.is_empty() || timescale == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fmp4: SPS must be at least 4 bytes, PPS non-empty, timescale > 0",
            ));
        }
        let init = [ftyp(), moov(cfg, timescale)?].concat();
        out.write_all(&init)?;
        out.flush()?;
        Ok(Self {
            out,
            timescale,
            base_pts: None,
            gop: Vec::new(),
            sequence: 0,
            written: init.len() as u64,
            index: Vec::new(),
        })
    }

    /// Buffers a sample; when a keyframe starts a new GOP, the previous GOP is
    /// written as a fragment and the output is flushed.
    pub fn write_sample(&mut self, s: &EncodedSample) -> io::Result<()> {
        if self.base_pts.is_none() {
            if !s.keyframe {
                return Ok(()); // undecodable without a preceding keyframe
            }
            self.base_pts = Some(s.pts);
        }
        if s.keyframe && !self.gop.is_empty() {
            let next = self.ticks(s.pts);
            self.write_fragment(Some(next))?;
        }
        self.gop.push(s.clone());
        Ok(())
    }

    /// The underlying writer (everything written so far, excluding the buffered GOP).
    pub fn get_ref(&self) -> &W {
        &self.out
    }

    /// The underlying writer, e.g. to sync it after a fragment.
    pub fn get_mut(&mut self) -> &mut W {
        &mut self.out
    }

    /// Number of fragments written so far.
    pub fn fragments(&self) -> u32 {
        self.sequence
    }

    /// Writes the buffered GOP (its last sample uses its own `duration`), then
    /// the `mfra` index if any fragment was written, and returns the writer.
    pub fn finish(mut self) -> io::Result<W> {
        if !self.gop.is_empty() {
            self.write_fragment(None)?;
        }
        if !self.index.is_empty() {
            self.out.write_all(&mfra(&self.index))?;
        }
        self.out.flush()?;
        Ok(self.out)
    }

    /// Rebased pts in media timescale ticks (rounded to nearest).
    fn ticks(&self, pts: Duration) -> u64 {
        let rel = pts.saturating_sub(self.base_pts.unwrap_or_default());
        to_ticks(rel, self.timescale)
    }

    fn write_fragment(&mut self, next_ticks: Option<u64>) -> io::Result<()> {
        let gop = std::mem::take(&mut self.gop);
        let starts: Vec<u64> = gop.iter().map(|s| self.ticks(s.pts)).collect();
        let mut entries = Vec::with_capacity(gop.len());
        let mut payload_len: usize = 0;
        for (i, s) in gop.iter().enumerate() {
            let end = match (starts.get(i + 1), next_ticks) {
                (Some(&n), _) => n,
                (None, Some(n)) => n,
                (None, None) => self.ticks(s.pts + s.duration),
            };
            let duration = u32::try_from(end.saturating_sub(starts[i])).unwrap_or(u32::MAX);
            let flags = if s.keyframe {
                SAMPLE_FLAGS_SYNC
            } else {
                SAMPLE_FLAGS_NON_SYNC
            };
            entries.push((duration, s.data.len() as u32, flags));
            payload_len += s.data.len();
        }
        let mdat_size = u32::try_from(payload_len + 8)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "fmp4: GOP exceeds 4 GiB"))?;

        self.sequence += 1;
        let moof = moof(self.sequence, starts[0], &entries);
        self.out.write_all(&moof)?;
        self.out.write_all(&mdat_size.to_be_bytes())?;
        self.out.write_all(b"mdat")?;
        for s in &gop {
            self.out.write_all(&s.data)?;
        }
        self.out.flush()?;
        self.index.push((starts[0], self.written));
        self.written += (moof.len() + 8 + payload_len) as u64;
        Ok(())
    }
}

fn to_ticks(d: Duration, timescale: u32) -> u64 {
    ((d.as_nanos() * timescale as u128 + 500_000_000) / 1_000_000_000) as u64
}

// ---------- box building ----------

fn mp4_box(ty: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(body.len() + 8);
    b.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
    b.extend_from_slice(ty);
    b.extend_from_slice(body);
    b
}

fn full_box(ty: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(body.len() + 4);
    b.extend_from_slice(&((u32::from(version) << 24) | (flags & 0xFF_FFFF)).to_be_bytes());
    b.extend_from_slice(body);
    mp4_box(ty, &b)
}

fn container(ty: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
    mp4_box(ty, &children.concat())
}

#[derive(Default)]
struct Buf(Vec<u8>);

impl Buf {
    fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.0.extend_from_slice(v);
        self
    }
    fn zeros(&mut self, n: usize) -> &mut Self {
        self.0.resize(self.0.len() + n, 0);
        self
    }
    fn matrix(&mut self) -> &mut Self {
        for v in UNITY_MATRIX {
            self.u32(v);
        }
        self
    }
}

fn ftyp() -> Vec<u8> {
    let mut b = Buf::default();
    b.bytes(b"isom").u32(0x200).bytes(b"isomiso6avc1mp41");
    mp4_box(b"ftyp", &b.0)
}

fn moov(cfg: &AvcConfig, timescale: u32) -> io::Result<Vec<u8>> {
    let (w16, h16) = match (u16::try_from(cfg.width), u16::try_from(cfg.height)) {
        (Ok(w), Ok(h)) => (w, h),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fmp4: frame size exceeds 65535",
            ))
        }
    };

    let mut mvhd = Buf::default();
    mvhd.u32(0).u32(0).u32(MOVIE_TIMESCALE).u32(0); // creation, modification, timescale, duration
    mvhd.u32(0x0001_0000).u16(0x0100).zeros(10); // rate 1.0, volume 1.0, reserved
    mvhd.matrix().zeros(24).u32(TRACK_ID + 1); // pre_defined, next_track_ID

    let mut tkhd = Buf::default();
    tkhd.u32(0).u32(0).u32(TRACK_ID).u32(0).u32(0); // creation, modification, id, reserved, duration
    tkhd.zeros(8).u16(0).u16(0).u16(0).u16(0); // reserved, layer, alt group, volume, reserved
    tkhd.matrix().u32(cfg.width << 16).u32(cfg.height << 16);

    let mut mdhd = Buf::default();
    mdhd.u32(0).u32(0).u32(timescale).u32(0).u16(0x55C4).u16(0); // language "und"

    let mut hdlr = Buf::default();
    hdlr.u32(0)
        .bytes(b"vide")
        .zeros(12)
        .bytes(b"VideoHandler\0");

    let mut vmhd = Buf::default();
    vmhd.u16(0).zeros(6); // graphicsmode, opcolor

    let url = full_box(b"url ", 0, 1, &[]);
    let mut dref = Buf::default();
    dref.u32(1).bytes(&url);

    let mut avcc = Buf::default();
    avcc.u8(1).bytes(&cfg.sps[1..4]).u8(0xFF); // version, profile/compat/level, lengthSizeMinusOne=3
    avcc.u8(0xE1).u16(cfg.sps.len() as u16).bytes(&cfg.sps);
    avcc.u8(1).u16(cfg.pps.len() as u16).bytes(&cfg.pps);

    let mut avc1 = Buf::default();
    avc1.zeros(6).u16(1); // reserved, data_reference_index
    avc1.zeros(16).u16(w16).u16(h16); // pre_defined/reserved, width, height
    avc1.u32(0x0048_0000).u32(0x0048_0000).u32(0).u16(1); // 72 dpi, reserved, frame_count
    avc1.zeros(32).u16(0x0018).u16(0xFFFF); // compressorname, depth, pre_defined -1
    avc1.bytes(&mp4_box(b"avcC", &avcc.0));

    let mut stsd = Buf::default();
    stsd.u32(1).bytes(&mp4_box(b"avc1", &avc1.0));

    let stbl = container(
        b"stbl",
        &[
            full_box(b"stsd", 0, 0, &stsd.0),
            full_box(b"stts", 0, 0, &0u32.to_be_bytes()),
            full_box(b"stsc", 0, 0, &0u32.to_be_bytes()),
            full_box(b"stsz", 0, 0, &[0; 8]),
            full_box(b"stco", 0, 0, &0u32.to_be_bytes()),
        ],
    );
    let minf = container(
        b"minf",
        &[
            full_box(b"vmhd", 0, 1, &vmhd.0),
            container(b"dinf", &[full_box(b"dref", 0, 0, &dref.0)]),
            stbl,
        ],
    );
    let mdia = container(
        b"mdia",
        &[
            full_box(b"mdhd", 0, 0, &mdhd.0),
            full_box(b"hdlr", 0, 0, &hdlr.0),
            minf,
        ],
    );
    let trak = container(b"trak", &[full_box(b"tkhd", 0, 3, &tkhd.0), mdia]);

    let mut trex = Buf::default();
    trex.u32(TRACK_ID).u32(1).u32(0).u32(0).u32(0); // track, sdi, duration, size, flags
    let mvex = container(b"mvex", &[full_box(b"trex", 0, 0, &trex.0)]);

    Ok(container(
        b"moov",
        &[full_box(b"mvhd", 0, 0, &mvhd.0), trak, mvex],
    ))
}

/// `entries`: (duration, size, flags) per sample.
fn moof(sequence: u32, base_decode_time: u64, entries: &[(u32, u32, u32)]) -> Vec<u8> {
    let mfhd = full_box(b"mfhd", 0, 0, &sequence.to_be_bytes());
    let tfhd = full_box(b"tfhd", 0, TFHD_FLAGS, &TRACK_ID.to_be_bytes());
    let tfdt = full_box(b"tfdt", 1, 0, &base_decode_time.to_be_bytes());

    // Size of moof is fixed by the entry count, so data_offset is known up front.
    let trun_size = 8 + 4 + 4 + 4 + 12 * entries.len();
    let traf_size = 8 + tfhd.len() + tfdt.len() + trun_size;
    let moof_size = 8 + mfhd.len() + traf_size;
    let data_offset = (moof_size + 8) as u32; // + mdat header

    let mut trun = Buf::default();
    trun.u32(entries.len() as u32).u32(data_offset);
    for &(d, s, f) in entries {
        trun.u32(d).u32(s).u32(f);
    }
    let traf = container(
        b"traf",
        &[tfhd, tfdt, full_box(b"trun", 0, TRUN_FLAGS, &trun.0)],
    );
    let moof = container(b"moof", &[mfhd, traf]);
    debug_assert_eq!(moof.len(), moof_size);
    moof
}

/// `mfra` with one `tfra` (version 1: 64-bit time and offset; every fragment
/// starts with a sync sample, so traf/trun/sample numbers are 1) and `mfro`.
/// `index`: (start time in media ticks, `moof` offset) per fragment.
fn mfra(index: &[(u64, u64)]) -> Vec<u8> {
    let mut tfra = Buf::default();
    tfra.u32(TRACK_ID).u32(0).u32(index.len() as u32); // track, 1-byte number fields, count
    for &(time, offset) in index {
        tfra.bytes(&time.to_be_bytes()).bytes(&offset.to_be_bytes());
        tfra.u8(1).u8(1).u8(1); // traf, trun, sample number
    }
    let tfra = full_box(b"tfra", 1, 0, &tfra.0);
    let mfro_size = 16;
    let mfra_size = (8 + tfra.len() + mfro_size) as u32;
    let mfro = full_box(b"mfro", 0, 0, &mfra_size.to_be_bytes());
    container(b"mfra", &[tfra, mfro])
}

// ---------- inspection ----------

/// Shape of a fragmented MP4 as written by [`Fmp4Writer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fmp4Summary {
    /// Complete `moof` + `mdat` pairs.
    pub fragments: usize,
    pub sample_count: usize,
    pub total_duration: Duration,
    pub width: u32,
    pub height: u32,
}

/// Inspects a (possibly truncated) fragmented MP4. Counts only fragments whose
/// `moof` and `mdat` are both complete. Returns `None` without `ftyp` and `moov`.
pub fn summarize(bytes: &[u8]) -> Option<Fmp4Summary> {
    let top = boxes(bytes);
    if !top.iter().any(|(t, _)| t == b"ftyp") {
        return None;
    }
    let moov = top.iter().find(|(t, _)| t == b"moov")?.1;
    let trak = find(moov, b"trak")?;
    let tkhd = find(trak, b"tkhd")?;
    if tkhd.len() < 8 {
        return None;
    }
    let width = be32(tkhd, tkhd.len() - 8)? >> 16;
    let height = be32(tkhd, tkhd.len() - 4)? >> 16;
    let mdhd = find(find(trak, b"mdia")?, b"mdhd")?;
    let timescale = if mdhd.first() == Some(&1) {
        be32(mdhd, 20)?
    } else {
        be32(mdhd, 12)?
    };

    let mut fragments = 0;
    let mut sample_count = 0;
    let mut ticks: u64 = 0;
    for pair in top.windows(2) {
        if &pair[0].0 != b"moof" || &pair[1].0 != b"mdat" {
            continue;
        }
        let (count, dur) = fragment_totals(pair[0].1)?;
        fragments += 1;
        sample_count += count;
        ticks += dur;
    }
    let total_duration = if timescale == 0 {
        Duration::ZERO
    } else {
        Duration::from_nanos((ticks as u128 * 1_000_000_000 / timescale as u128) as u64)
    };
    Some(Fmp4Summary {
        fragments,
        sample_count,
        total_duration,
        width,
        height,
    })
}

/// (sample count, summed sample durations) over all trafs/truns of a moof.
fn fragment_totals(moof: &[u8]) -> Option<(usize, u64)> {
    let mut count = 0;
    let mut dur = 0u64;
    for (t, traf) in boxes(moof) {
        if &t != b"traf" {
            continue;
        }
        let tfhd = find(traf, b"tfhd")?;
        let tfhd_flags = be32(tfhd, 0)? & 0xFF_FFFF;
        // Optional tfhd fields precede default-sample-duration (0x08).
        let mut off = 8;
        if tfhd_flags & 0x01 != 0 {
            off += 8;
        }
        if tfhd_flags & 0x02 != 0 {
            off += 4;
        }
        let default_dur = if tfhd_flags & 0x08 != 0 {
            be32(tfhd, off)?
        } else {
            0
        };
        for (t, trun) in boxes(traf) {
            if &t != b"trun" {
                continue;
            }
            let flags = be32(trun, 0)? & 0xFF_FFFF;
            let n = be32(trun, 4)? as usize;
            let mut pos = 8;
            if flags & 0x01 != 0 {
                pos += 4;
            }
            if flags & 0x04 != 0 {
                pos += 4;
            }
            let per = [0x100, 0x200, 0x400, 0x800]
                .iter()
                .filter(|&&f| flags & f != 0)
                .count()
                * 4;
            for i in 0..n {
                dur += u64::from(if flags & 0x100 != 0 {
                    be32(trun, pos + i * per)?
                } else {
                    default_dur
                });
            }
            count += n;
        }
    }
    Some((count, dur))
}

/// Complete boxes in `data` as (type, payload); stops at the first truncated box.
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let size = be32(data, pos).unwrap_or(0) as u64;
        let ty: [u8; 4] = data[pos + 4..pos + 8].try_into().unwrap_or_default();
        let (header, size) = match size {
            0 => (8, (data.len() - pos) as u64),
            1 => match data.get(pos + 8..pos + 16) {
                Some(b) => (16, u64::from_be_bytes(b.try_into().unwrap_or_default())),
                None => break,
            },
            s => (8, s),
        };
        if size < header || pos as u64 + size > data.len() as u64 {
            break;
        }
        let end = pos + size as usize;
        out.push((ty, &data[pos + header as usize..end]));
        pos = end;
    }
    out
}

fn find<'a>(data: &'a [u8], ty: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data)
        .into_iter()
        .find(|(t, _)| t == ty)
        .map(|(_, p)| p)
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: &[u8] = &[0x67, 0x64, 0x00, 0x1F, 0xAC, 0xD9, 0x40];
    const PPS: &[u8] = &[0x68, 0xEB, 0xE3, 0xCB];

    fn cfg() -> AvcConfig {
        AvcConfig {
            sps: SPS.to_vec(),
            pps: PPS.to_vec(),
            width: 1280,
            height: 720,
        }
    }

    /// Minimal test-only box walker: (type, payload) of each box in `data`.
    fn walk(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut out = Vec::new();
        let mut pos = 0;
        while pos + 8 <= data.len() {
            let size = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
            let ty: [u8; 4] = data[pos + 4..pos + 8].try_into().unwrap();
            if size < 8 || pos + size > data.len() {
                break;
            }
            out.push((ty, &data[pos + 8..pos + size]));
            pos += size;
        }
        out
    }

    /// Payload of the first child box of type `ty`.
    fn child<'a>(data: &'a [u8], ty: &[u8; 4]) -> &'a [u8] {
        walk(data)
            .into_iter()
            .find(|(t, _)| t == ty)
            .unwrap_or_else(|| panic!("no box {}", String::from_utf8_lossy(ty)))
            .1
    }

    fn sample(pts_ms: u64, key: bool, len: usize) -> EncodedSample {
        EncodedSample {
            pts: Duration::from_millis(pts_ms),
            duration: Duration::from_nanos(1_000_000_000 / 30),
            keyframe: key,
            data: vec![0xAB; len],
        }
    }

    /// 3 GOPs of 30 frames at 30 fps (pts derived exactly from frame index), starting at `start`.
    fn three_gops(start: Duration) -> Vec<u8> {
        let mut w = Fmp4Writer::new(Vec::new(), &cfg(), 90000).unwrap();
        for i in 0..90u64 {
            let s = EncodedSample {
                pts: start + Duration::from_nanos(i * 1_000_000_000 / 30),
                duration: Duration::from_nanos(1_000_000_000 / 30),
                keyframe: i % 30 == 0,
                data: vec![i as u8; 100 + i as usize],
            };
            w.write_sample(&s).unwrap();
        }
        w.finish().unwrap()
    }

    /// (sample_count, sum of durations, sum of sizes) of a traf's trun.
    fn trun_totals_of(traf: &[u8]) -> (u32, u64, u64) {
        let trun = child(traf, b"trun");
        let flags = u32::from_be_bytes(trun[0..4].try_into().unwrap()) & 0xFF_FFFF;
        assert_eq!(flags, 0x000701);
        let count = u32::from_be_bytes(trun[4..8].try_into().unwrap());
        let mut dur = 0u64;
        let mut size = 0u64;
        for i in 0..count as usize {
            let e = &trun[12 + i * 12..24 + i * 12];
            dur += u32::from_be_bytes(e[0..4].try_into().unwrap()) as u64;
            size += u32::from_be_bytes(e[4..8].try_into().unwrap()) as u64;
        }
        (count, dur, size)
    }

    fn tfdt_of(traf: &[u8]) -> u64 {
        let tfdt = child(traf, b"tfdt");
        assert_eq!(tfdt[0], 1, "tfdt version 1");
        u64::from_be_bytes(tfdt[4..12].try_into().unwrap())
    }

    #[test]
    fn init_segment_structure() {
        let bytes = Fmp4Writer::new(Vec::new(), &cfg(), 90000)
            .unwrap()
            .finish()
            .unwrap();
        let top = walk(&bytes);
        let types: Vec<&[u8; 4]> = top.iter().map(|(t, _)| t).collect();
        assert_eq!(types, vec![b"ftyp", b"moov"]);
        let ftyp = top[0].1;
        assert_eq!(&ftyp[0..4], b"isom");
        assert_eq!(&ftyp[8..], b"isomiso6avc1mp41");

        let moov = top[1].1;
        let trex = child(child(moov, b"mvex"), b"trex");
        assert_eq!(&trex[4..12], &[0, 0, 0, 1, 0, 0, 0, 1]); // track 1, sdi 1
        let mdia = child(child(moov, b"trak"), b"mdia");
        let mdhd = child(mdia, b"mdhd");
        assert_eq!(u32::from_be_bytes(mdhd[12..16].try_into().unwrap()), 90000);
        assert_eq!(&child(mdia, b"hdlr")[8..12], b"vide");
        let stbl = child(child(mdia, b"minf"), b"stbl");
        let stsd = child(stbl, b"stsd");
        let avc1 = child(&stsd[8..], b"avc1");
        assert_eq!(u16::from_be_bytes(avc1[24..26].try_into().unwrap()), 1280);
        assert_eq!(u16::from_be_bytes(avc1[26..28].try_into().unwrap()), 720);
        let avcc = child(&avc1[78..], b"avcC");
        let mut expected = vec![1, 0x64, 0x00, 0x1F, 0xFF, 0xE1, 0, SPS.len() as u8];
        expected.extend_from_slice(SPS);
        expected.extend_from_slice(&[1, 0, PPS.len() as u8]);
        expected.extend_from_slice(PPS);
        assert_eq!(avcc, &expected[..]);

        let summary = summarize(&bytes).unwrap();
        assert_eq!(
            summary,
            Fmp4Summary {
                fragments: 0,
                sample_count: 0,
                total_duration: Duration::ZERO,
                width: 1280,
                height: 720,
            }
        );
    }

    #[test]
    fn fragments_per_gop() {
        let bytes = three_gops(Duration::ZERO);
        let types: Vec<[u8; 4]> = walk(&bytes).iter().map(|(t, _)| *t).collect();
        assert_eq!(
            types,
            vec![
                *b"ftyp", *b"moov", *b"moof", *b"mdat", *b"moof", *b"mdat", *b"moof", *b"mdat",
                *b"mfra"
            ]
        );
        let s = summarize(&bytes).unwrap();
        assert_eq!(s.fragments, 3);
        assert_eq!(s.sample_count, 90);
        // mfhd sequence numbers 1, 2, 3.
        let seqs: Vec<u32> = walk(&bytes)
            .iter()
            .filter(|(t, _)| t == b"moof")
            .map(|(_, p)| u32::from_be_bytes(child(p, b"mfhd")[4..8].try_into().unwrap()))
            .collect();
        assert_eq!(seqs, vec![1, 2, 3]);
    }

    #[test]
    fn trun_totals() {
        let bytes = three_gops(Duration::ZERO);
        let top = walk(&bytes);
        let mut total_dur = 0;
        let mut pos = 0usize;
        let mut prev_end_tfdt = 0;
        for i in 0..top.len() {
            if &top[i].0 != b"moof" {
                pos += top[i].1.len() + 8;
                continue;
            }
            let moof = top[i].1;
            let traf = child(moof, b"traf");
            let (count, dur, size) = trun_totals_of(traf);
            assert_eq!(count, 30);
            assert_eq!(&top[i + 1].0, b"mdat");
            assert_eq!(
                size,
                top[i + 1].1.len() as u64,
                "trun sizes == mdat payload"
            );
            // data_offset points at the mdat payload (moof + mdat header).
            let trun = child(traf, b"trun");
            let off = i32::from_be_bytes(trun[8..12].try_into().unwrap());
            assert_eq!(off as usize, moof.len() + 8 + 8);
            let payload_start = pos + off as usize;
            assert_eq!(bytes[payload_start], (i as u8 / 2 - 1) * 30); // first sample byte
                                                                      // Sample flags: first sync, rest non-sync.
            assert_eq!(&trun[20..24], &[0x02, 0, 0, 0]);
            assert_eq!(&trun[32..36], &[0x01, 0x01, 0, 0]);
            // No drift: each tfdt continues where the previous fragment ended.
            assert_eq!(tfdt_of(traf), prev_end_tfdt);
            prev_end_tfdt += dur;
            total_dur += dur;
            pos += moof.len() + 8;
        }
        assert_eq!(total_dur, 3 * 90000);
        assert_eq!(
            summarize(&bytes).unwrap().total_duration,
            Duration::from_secs(3)
        );
    }

    #[test]
    fn rebases_pts() {
        let bytes = three_gops(Duration::from_secs(17));
        let first_moof = walk(&bytes)
            .into_iter()
            .find(|(t, _)| t == b"moof")
            .unwrap()
            .1;
        assert_eq!(tfdt_of(child(first_moof, b"traf")), 0);
    }

    #[test]
    fn drops_samples_before_first_keyframe() {
        let mut w = Fmp4Writer::new(Vec::new(), &cfg(), 90000).unwrap();
        w.write_sample(&sample(0, false, 10)).unwrap();
        w.write_sample(&sample(33, false, 10)).unwrap();
        w.write_sample(&sample(1000, true, 10)).unwrap();
        w.write_sample(&sample(1033, false, 10)).unwrap();
        let bytes = w.finish().unwrap();
        let s = summarize(&bytes).unwrap();
        assert_eq!((s.fragments, s.sample_count), (1, 2));
        let moof = walk(&bytes)
            .into_iter()
            .find(|(t, _)| t == b"moof")
            .unwrap()
            .1;
        assert_eq!(tfdt_of(child(moof, b"traf")), 0);
    }

    #[test]
    fn fragment_written_when_next_keyframe_arrives() {
        let mut w = Fmp4Writer::new(Vec::new(), &cfg(), 90000).unwrap();
        w.write_sample(&sample(0, true, 10)).unwrap();
        w.write_sample(&sample(33, false, 10)).unwrap();
        w.write_sample(&sample(66, true, 10)).unwrap();
        // GOP 1 is on "disk" before finish(); GOP 2 is still buffered.
        let s = summarize(w.get_ref()).unwrap();
        assert_eq!((s.fragments, s.sample_count), (1, 2));
        assert_eq!(s.total_duration, Duration::from_millis(66));
    }

    #[test]
    fn truncated_file_keeps_complete_fragments() {
        // Crash resilience: a file cut anywhere inside fragment 3 still yields
        // fragments 1 and 2 intact, because each GOP is self-contained.
        let bytes = three_gops(Duration::ZERO);
        let top = walk(&bytes);
        let end_of_two: usize = top[..6].iter().map(|(_, p)| p.len() + 8).sum();
        let end_of_three: usize = top[..8].iter().map(|(_, p)| p.len() + 8).sum();
        for cut in [
            end_of_two,
            end_of_two + 5,
            end_of_two + 200,
            end_of_three - 1,
        ] {
            let s = summarize(&bytes[..cut]).unwrap();
            assert_eq!(s.fragments, 2, "cut at {cut}");
            assert_eq!(s.sample_count, 60);
            assert_eq!(s.total_duration, Duration::from_secs(2));
        }
        assert_eq!(summarize(&bytes[..10]), None);
    }

    #[test]
    fn finish_appends_mfra_index() {
        // Media Foundation reports no duration for a fragmented file without
        // an index; `mfra` (appended last, so fragments stay self-contained)
        // gives it the fragment start times and offsets.
        let bytes = three_gops(Duration::ZERO);
        let top = walk(&bytes);
        let (ty, mfra) = top.last().unwrap();
        assert_eq!(ty, b"mfra");

        let mut moofs = Vec::new(); // (absolute offset, tfdt)
        let mut pos = 0u64;
        for (t, p) in &top {
            if t == b"moof" {
                moofs.push((pos, tfdt_of(child(p, b"traf"))));
            }
            pos += p.len() as u64 + 8;
        }
        assert_eq!(moofs.len(), 3);

        let tfra = child(mfra, b"tfra");
        assert_eq!(tfra[0], 1, "tfra version 1");
        assert_eq!(&tfra[4..8], &TRACK_ID.to_be_bytes());
        assert_eq!(&tfra[8..12], &[0, 0, 0, 0]); // 1-byte traf/trun/sample numbers
        assert_eq!(u32::from_be_bytes(tfra[12..16].try_into().unwrap()), 3);
        for (i, &(offset, time)) in moofs.iter().enumerate() {
            let e = &tfra[16 + i * 19..16 + (i + 1) * 19];
            assert_eq!(u64::from_be_bytes(e[0..8].try_into().unwrap()), time);
            assert_eq!(u64::from_be_bytes(e[8..16].try_into().unwrap()), offset);
            assert_eq!(&e[16..19], &[1, 1, 1]);
        }
        assert_eq!(tfra.len(), 16 + 3 * 19);
        // mfro (last 16 bytes of the file) holds the size of the whole mfra.
        let mfro = child(mfra, b"mfro");
        assert_eq!(
            u32::from_be_bytes(mfro[4..8].try_into().unwrap()) as usize,
            mfra.len() + 8
        );
        assert_eq!(&bytes[bytes.len() - 12..bytes.len() - 8], b"mfro");
        assert_eq!(summarize(&bytes).unwrap().fragments, 3);
    }
}
