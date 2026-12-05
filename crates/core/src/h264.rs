//! H.264 helpers: Annex B -> AVCC conversion and shared sample types.
use std::time::Duration;

/// One encoded video sample. `data` is AVCC (4-byte NAL lengths), without SPS/PPS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedSample {
    pub pts: Duration,
    pub duration: Duration,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

/// H.264 stream parameters (raw SPS/PPS NAL bytes, no start code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvcConfig {
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Converts an Annex B stream to AVCC. Returns (data without SPS/PPS/AUD, sps, pps).
pub fn annexb_to_avcc(annexb: &[u8]) -> (Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>) {
    // Positions of every 3-byte start code (00 00 01); a 4-byte one is the same
    // plus a leading zero, which is stripped as trailing zeros of the previous NAL.
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= annexb.len() {
        if annexb[i] == 0 && annexb[i + 1] == 0 && annexb[i + 2] == 1 {
            starts.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }

    let mut data = Vec::with_capacity(annexb.len());
    let mut sps = None;
    let mut pps = None;
    for (n, &s) in starts.iter().enumerate() {
        let begin = s + 3;
        let mut end = starts.get(n + 1).copied().unwrap_or(annexb.len());
        while end > begin && annexb[end - 1] == 0 {
            end -= 1;
        }
        if end <= begin {
            continue;
        }
        let nal = &annexb[begin..end];
        match nal[0] & 0x1F {
            7 => sps = Some(nal.to_vec()),
            8 => pps = Some(nal.to_vec()),
            9 => {}
            _ => {
                data.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                data.extend_from_slice(nal);
            }
        }
    }
    (data, sps, pps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annexb_splits_sps_pps() {
        let stream = [
            0, 0, 0, 1, 0x67, 0xAA, 0xBB, //
            0, 0, 1, 0x68, 0xCC, //
            0, 0, 0, 1, 0x65, 1, 2, 3, 4,
        ];
        let (data, sps, pps) = annexb_to_avcc(&stream);
        assert_eq!(sps.unwrap(), vec![0x67, 0xAA, 0xBB]);
        assert_eq!(pps.unwrap(), vec![0x68, 0xCC]);
        assert_eq!(data, vec![0, 0, 0, 5, 0x65, 1, 2, 3, 4]);
    }

    #[test]
    fn annexb_drops_aud() {
        let stream = [
            0, 0, 0, 1, 0x09, 0x10, //
            0, 0, 0, 1, 0x41, 9, 9,
        ];
        let (data, sps, pps) = annexb_to_avcc(&stream);
        assert!(sps.is_none() && pps.is_none());
        assert_eq!(data, vec![0, 0, 0, 3, 0x41, 9, 9]);
    }

    #[test]
    fn annexb_keeps_sei_and_trims_trailing_zeros() {
        let stream = [
            0, 0, 1, 0x06,
            7, // SEI; the leading zero of the next 4-byte start code is not NAL data
            0, 0, 0, 1, 0x41, 5,
        ];
        let (data, _, _) = annexb_to_avcc(&stream);
        assert_eq!(data, vec![0, 0, 0, 2, 0x06, 7, 0, 0, 0, 2, 0x41, 5]);
    }

    #[test]
    fn annexb_empty() {
        assert_eq!(annexb_to_avcc(&[]), (vec![], None, None));
    }
}
