//! Frame helpers: crop, letterbox (bilinear) and BGRA -> NV12 conversion.
//!
//! Colour conversion is BT.709 limited range (Y 16..=235, UV 16..=240);
//! alpha is ignored. Chroma is taken from the 2x2 average of the (scaled) pixels.

use crate::settings::Rect;

/// Packed BGRA frame, stride = `width * 4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BgraFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// NV12 frame: Y plane (`w*h`) followed by interleaved UV plane (`w*h/2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nv12Frame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Largest output side; hardware H.264 encoders commonly stop at 4096.
const MAX_SIDE: u32 = 4096;
/// Largest output area (4096x2304, the H.264 level 5.1/5.2 frame-size limit).
const MAX_AREA: u64 = 4096 * 2304;

/// Encoder frame size for a `src_w` x `src_h` source: sources larger than
/// [`MAX_SIDE`] per side or [`MAX_AREA`] in total are scaled down keeping the
/// aspect ratio; then rounded down to even, minimum 64 per side.
pub fn output_size(src_w: u32, src_h: u32) -> (u32, u32) {
    let (w, h) = (src_w.max(1) as f64, src_h.max(1) as f64);
    let side = MAX_SIDE as f64;
    let scale = (side / w)
        .min(side / h)
        .min((MAX_AREA as f64 / (w * h)).sqrt())
        .min(1.0);
    // The epsilon keeps exact ratios (e.g. 5120 * 0.8) from rounding to 4095.
    let f = |v: f64| (((v * scale + 1e-6) as u32).min(MAX_SIDE) & !1).max(64);
    (f(w), f(h))
}

/// Crops `src` to `rect`. The rect is clamped to the frame (negative origin or
/// overhang is cut off); an empty intersection yields a 0x0 frame.
pub fn crop(src: &BgraFrame, rect: Rect) -> BgraFrame {
    let x0 = (rect.x as i64).clamp(0, src.width as i64);
    let y0 = (rect.y as i64).clamp(0, src.height as i64);
    let x1 = (rect.x as i64 + rect.w as i64).clamp(0, src.width as i64);
    let y1 = (rect.y as i64 + rect.h as i64).clamp(0, src.height as i64);
    if x1 <= x0 || y1 <= y0 {
        return BgraFrame {
            width: 0,
            height: 0,
            data: Vec::new(),
        };
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let stride = src.width as usize * 4;
    let mut data = Vec::with_capacity(w * h * 4);
    for y in y0 as usize..y1 as usize {
        let start = y * stride + x0 as usize * 4;
        data.extend_from_slice(&src.data[start..start + w * 4]);
    }
    BgraFrame {
        width: w as u32,
        height: h as u32,
        data,
    }
}

#[inline]
fn rgb_to_y(r: i32, g: i32, b: i32) -> u8 {
    (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16).clamp(16, 235) as u8
}

#[inline]
fn rgb_to_u(r: i32, g: i32, b: i32) -> u8 {
    (((-26 * r - 86 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8
}

#[inline]
fn rgb_to_v(r: i32, g: i32, b: i32) -> u8 {
    (((112 * r - 102 * g - 10 * b + 128) >> 8) + 128).clamp(16, 240) as u8
}

/// Per-axis bilinear tap: (index0, index1, weight of index1 in 0..=256).
fn taps(src_len: usize, dst_len: usize) -> Vec<(u32, u32, u32)> {
    (0..dst_len)
        .map(|d| {
            // source position in 1/256 px: ((d + 0.5) * src/dst - 0.5)
            let pos = ((2 * d as i64 + 1) * src_len as i64 * 128) / dst_len as i64 - 128;
            let pos = pos.clamp(0, (src_len as i64 - 1) * 256);
            let i0 = (pos >> 8) as usize;
            let i1 = (i0 + 1).min(src_len - 1);
            (i0 as u32, i1 as u32, (pos & 255) as u32)
        })
        .collect()
}

/// Scales `src` to fit `out_w` x `out_h` keeping aspect ratio, centred, with
/// black bars (Y=16, UV=128), and converts to NV12. Same-size sources are not
/// scaled. `out_w`/`out_h` must be even and >= 2. A 0-sized source gives an
/// all-black frame.
pub fn letterbox_to_nv12(src: &BgraFrame, out_w: u32, out_h: u32) -> Nv12Frame {
    debug_assert!(out_w >= 2 && out_h >= 2 && out_w.is_multiple_of(2) && out_h.is_multiple_of(2));
    let (ow, oh) = (out_w as usize, out_h as usize);
    let mut data = vec![16u8; ow * oh * 3 / 2];
    data[ow * oh..].fill(128);
    let (sw, sh) = (src.width as usize, src.height as usize);
    if sw == 0 || sh == 0 {
        return Nv12Frame {
            width: out_w,
            height: out_h,
            data,
        };
    }

    // Destination image size (even, fits in output), centred on even offsets.
    let (dw, dh) = if sw == ow && sh == oh {
        (ow, oh)
    } else if (sw as u64) * (oh as u64) >= (sh as u64) * (ow as u64) {
        // width-limited
        let h = ((sh as u64 * ow as u64 + sw as u64 / 2) / sw as u64) as usize;
        (ow, (h & !1).clamp(2, oh))
    } else {
        let w = ((sw as u64 * oh as u64 + sh as u64 / 2) / sh as u64) as usize;
        ((w & !1).clamp(2, ow), oh)
    };
    let ox = ((ow - dw) / 2) & !1;
    let oy = ((oh - dh) / 2) & !1;

    let identity = dw == sw && dh == sh;
    let xt = if identity { Vec::new() } else { taps(sw, dw) };
    let yt = if identity { Vec::new() } else { taps(sh, dh) };
    let stride = sw * 4;
    let src_d = &src.data;

    // Sample one destination pixel as (r, g, b).
    let sample = |dx: usize, dy: usize| -> (i32, i32, i32) {
        if identity {
            let i = dy * stride + dx * 4;
            return (src_d[i + 2] as i32, src_d[i + 1] as i32, src_d[i] as i32);
        }
        let (x0, x1, fx) = xt[dx];
        let (y0, y1, fy) = yt[dy];
        let (r0, r1) = (y0 as usize * stride, y1 as usize * stride);
        let (c0, c1) = (x0 as usize * 4, x1 as usize * 4);
        let (fx, fy) = (fx as i32, fy as i32);
        let mut out = [0i32; 3];
        for (k, o) in out.iter_mut().enumerate() {
            let ch = 2 - k; // BGRA -> R, G, B
            let top = src_d[r0 + c0 + ch] as i32 * (256 - fx) + src_d[r0 + c1 + ch] as i32 * fx;
            let bot = src_d[r1 + c0 + ch] as i32 * (256 - fx) + src_d[r1 + c1 + ch] as i32 * fx;
            *o = (top * (256 - fy) + bot * fy + 32768) >> 16;
        }
        (out[0], out[1], out[2])
    };

    let (y_plane, uv_plane) = data.split_at_mut(ow * oh);
    for by in 0..dh / 2 {
        for bx in 0..dw / 2 {
            let (mut sr, mut sg, mut sb) = (0, 0, 0);
            for (ddy, ddx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let (dx, dy) = (bx * 2 + ddx, by * 2 + ddy);
                let (r, g, b) = sample(dx, dy);
                y_plane[(oy + dy) * ow + ox + dx] = rgb_to_y(r, g, b);
                sr += r;
                sg += g;
                sb += b;
            }
            let (r, g, b) = ((sr + 2) >> 2, (sg + 2) >> 2, (sb + 2) >> 2);
            let ui = ((oy / 2 + by) * ow) + ox + bx * 2;
            uv_plane[ui] = rgb_to_u(r, g, b);
            uv_plane[ui + 1] = rgb_to_v(r, g, b);
        }
    }
    Nv12Frame {
        width: out_w,
        height: out_h,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, b: u8, g: u8, r: u8) -> BgraFrame {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            data.extend_from_slice(&[b, g, r, 255]);
        }
        BgraFrame {
            width: w,
            height: h,
            data,
        }
    }

    #[test]
    fn output_size_even_and_min() {
        assert_eq!(output_size(801, 601), (800, 600));
        assert_eq!(output_size(10, 10), (64, 64));
        assert_eq!(output_size(3840, 2160), (3840, 2160));
    }

    #[test]
    fn output_size_clamped_keeping_aspect() {
        assert_eq!(output_size(4096, 2160), (4096, 2160));
        assert_eq!(output_size(5120, 1440), (4096, 1152));
        assert_eq!(output_size(7680, 4320), (4096, 2304));
        assert_eq!(output_size(5120, 2880), (4096, 2304));
        // Tall sources are limited by height and by area.
        assert_eq!(output_size(1080, 8000), (552, 4096));
        assert_eq!(output_size(4000, 4000), (3072, 3072));
        for (w, h) in [(5121, 1441), (6000, 3001), (3, 9000)] {
            let (ow, oh) = output_size(w, h);
            assert!(
                ow <= 4096 && oh <= 4096 && ow * oh <= 4096 * 2304,
                "{w}x{h}"
            );
            assert!(
                ow % 2 == 0 && oh % 2 == 0 && ow >= 64 && oh >= 64,
                "{w}x{h}"
            );
        }
    }

    #[test]
    fn crop_clamps_to_frame() {
        let mut f = solid(10, 10, 0, 0, 0);
        // mark pixel (9, 9)
        let i = (9 * 10 + 9) * 4;
        f.data[i] = 77;
        let c = crop(
            &f,
            Rect {
                x: 5,
                y: 5,
                w: 100,
                h: 100,
            },
        );
        assert_eq!((c.width, c.height), (5, 5));
        assert_eq!(c.data.len(), 5 * 5 * 4);
        assert_eq!(c.data[(4 * 5 + 4) * 4], 77);
        let c = crop(
            &f,
            Rect {
                x: -3,
                y: -3,
                w: 6,
                h: 6,
            },
        );
        assert_eq!((c.width, c.height), (3, 3));
        let c = crop(
            &f,
            Rect {
                x: 20,
                y: 0,
                w: 5,
                h: 5,
            },
        );
        assert_eq!((c.width, c.height, c.data.len()), (0, 0, 0));
        let c = crop(
            &f,
            Rect {
                x: 2,
                y: 2,
                w: 4,
                h: 3,
            },
        );
        assert_eq!((c.width, c.height), (4, 3));
    }

    #[test]
    fn same_size_white_is_white() {
        let f = solid(64, 64, 255, 255, 255);
        let n = letterbox_to_nv12(&f, 64, 64);
        assert!(n.data[..64 * 64].iter().all(|&y| (234..=235).contains(&y)));
        assert!(n.data[64 * 64..]
            .iter()
            .all(|&uv| (127..=129).contains(&uv)));
    }

    #[test]
    fn letterbox_wide_source_has_black_bars_top_bottom() {
        let f = solid(200, 50, 0, 0, 255);
        let n = letterbox_to_nv12(&f, 100, 100);
        for row in 0..24 {
            assert!(n.data[row * 100..(row + 1) * 100].iter().all(|&y| y == 16));
            assert!(n.data[(99 - row) * 100..(100 - row) * 100]
                .iter()
                .all(|&y| y == 16));
        }
        assert_ne!(n.data[50 * 100 + 50], 16);
        // black bar chroma neutral
        assert_eq!(n.data[100 * 100], 128);
        assert_eq!(n.data[100 * 100 + 1], 128);
    }

    #[test]
    fn tiny_source_does_not_panic() {
        let f = solid(1, 1, 10, 20, 30);
        let n = letterbox_to_nv12(&f, 64, 64);
        assert_eq!(n.data.len(), 64 * 64 * 3 / 2);
    }

    #[test]
    fn empty_source_is_black() {
        let f = crop(
            &solid(4, 4, 255, 255, 255),
            Rect {
                x: 50,
                y: 50,
                w: 2,
                h: 2,
            },
        );
        let n = letterbox_to_nv12(&f, 64, 64);
        assert!(n.data[..64 * 64].iter().all(|&y| y == 16));
        assert!(n.data[64 * 64..].iter().all(|&y| y == 128));
    }

    #[test]
    fn nv12_len() {
        let f = solid(30, 20, 1, 2, 3);
        let n = letterbox_to_nv12(&f, 64, 48);
        assert_eq!(n.data.len(), 64 * 48 * 3 / 2);
        assert_eq!((n.width, n.height), (64, 48));
    }
}
