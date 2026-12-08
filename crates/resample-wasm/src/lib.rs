//! Classic resample for SuperManGa (box-pyramid average; separable bicubic/lanczos).
//! Bicubic: Keys a=-1.0 with scale-aware support (sharper than CSS “bilinear” on text).
//! Lanczos: scale-aware support when downscaling.
//! Built with `simd128` so LLVM can vectorize hot loops.
#![allow(clippy::too_many_arguments)]

use std::borrow::Cow;
use wasm_bindgen::prelude::*;

const KIND_AVERAGE: u8 = 0;
const KIND_BICUBIC: u8 = 1;
const KIND_LANCZOS: u8 = 2;
const KIND_AVERAGE_SHARP_WEAK: u8 = 3;
const KIND_AVERAGE_SHARP_STRONG: u8 = 4;

#[inline(always)]
fn clamp_byte(v: f32) -> u8 {
    if v < 0.0 {
        0
    } else if v > 255.0 {
        255
    } else {
        v as u8
    }
}

/// Keys cubic with a = -1.0 (stronger negative lobes than Catmull–Rom / a=-0.75).
fn cubic_weight(t: f32) -> f32 {
    let at = t.abs();
    if at <= 1.0 {
        at * at * at - 2.0 * at * at + 1.0
    } else if at < 2.0 {
        -at * at * at + 5.0 * at * at - 8.0 * at + 4.0
    } else {
        0.0
    }
}

fn lanczos_weight(x: f32, a: f32) -> f32 {
    let ax = x.abs();
    if ax < 1e-8 {
        return 1.0;
    }
    if ax >= a {
        return 0.0;
    }
    let px = std::f32::consts::PI * x;
    (a * px.sin() * (px / a).sin()) / (px * px)
}

struct Image<'a> {
    width: usize,
    height: usize,
    data: Cow<'a, [u8]>,
}

fn box_downsample_2x(src: &Image<'_>) -> Image<'static> {
    let sw = src.width;
    let sh = src.height;
    let tw = (sw / 2).max(1);
    let th = (sh / 2).max(1);
    let mut out = vec![0u8; tw * th * 4];
    let s = src.data.as_ref();
    for y in 0..th {
        let y0 = y * 2;
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..tw {
            let x0 = x * 2;
            let x1 = (x0 + 1).min(sw - 1);
            let i00 = (y0 * sw + x0) * 4;
            let i01 = (y0 * sw + x1) * 4;
            let i10 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let o = (y * tw + x) * 4;
            for c in 0..4 {
                let sum = s[i00 + c] as u16
                    + s[i01 + c] as u16
                    + s[i10 + c] as u16
                    + s[i11 + c] as u16;
                out[o + c] = (sum / 4) as u8;
            }
        }
    }
    Image {
        width: tw,
        height: th,
        data: Cow::Owned(out),
    }
}

fn box_pyramid_toward(src: &Image<'_>, dst_w: usize, dst_h: usize) -> Image<'static> {
    let mut cur: Image<'static> = if src.width >= dst_w * 2 && src.height >= dst_h * 2 {
        box_downsample_2x(src)
    } else {
        Image {
            width: src.width,
            height: src.height,
            data: Cow::Owned(src.data.as_ref().to_vec()),
        }
    };
    while cur.width >= dst_w * 2 && cur.height >= dst_h * 2 {
        cur = box_downsample_2x(&cur);
    }
    cur
}

fn box_resample_integer(src: &Image<'_>, tw: usize, th: usize) -> Image<'static> {
    let sw = src.width;
    let sh = src.height;
    let s = src.data.as_ref();
    if sw == tw && sh == th {
        return Image {
            width: sw,
            height: sh,
            data: Cow::Owned(s.to_vec()),
        };
    }
    let mut temp = vec![0u8; tw * sh * 4];
    for y in 0..sh {
        let row = y * sw * 4;
        let out_row = y * tw * 4;
        for x in 0..tw {
            let x0 = (x * sw) / tw;
            let x1 = (((x + 1) * sw) / tw).max(x0 + 1).min(sw);
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut a = 0u32;
            let n = (x1 - x0) as u32;
            for sx in x0..x1 {
                let i = row + sx * 4;
                r += s[i] as u32;
                g += s[i + 1] as u32;
                b += s[i + 2] as u32;
                a += s[i + 3] as u32;
            }
            let o = out_row + x * 4;
            if n > 0 {
                temp[o] = (r / n) as u8;
                temp[o + 1] = (g / n) as u8;
                temp[o + 2] = (b / n) as u8;
                temp[o + 3] = (a / n) as u8;
            } else {
                temp[o + 3] = 255;
            }
        }
    }
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        let y0 = (y * sh) / th;
        let y1 = (((y + 1) * sh) / th).max(y0 + 1).min(sh);
        let n = (y1 - y0) as u32;
        for x in 0..tw {
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut a = 0u32;
            for sy in y0..y1 {
                let i = (sy * tw + x) * 4;
                r += temp[i] as u32;
                g += temp[i + 1] as u32;
                b += temp[i + 2] as u32;
                a += temp[i + 3] as u32;
            }
            let o = (y * tw + x) * 4;
            if n > 0 {
                out[o] = (r / n) as u8;
                out[o + 1] = (g / n) as u8;
                out[o + 2] = (b / n) as u8;
                out[o + 3] = (a / n) as u8;
            } else {
                out[o + 3] = 255;
            }
        }
    }
    Image {
        width: tw,
        height: th,
        data: Cow::Owned(out),
    }
}

type Tap = (usize, f32);

fn build_kernel(
    dest: usize,
    src: usize,
    radius: f32,
    weight_at: fn(f32) -> f32,
    // When true, stretch support by downscale ratio (anti-alias). False = classic fixed neighborhood.
    scale_support: bool,
) -> Vec<Vec<Tap>> {
    let scale = src as f32 / dest as f32;
    let filter_scale = if scale_support { scale.max(1.0) } else { 1.0 };
    let support = radius * filter_scale;
    let mut kernels = Vec::with_capacity(dest);
    for i in 0..dest {
        let center = (i as f32 + 0.5) * scale - 0.5;
        let left = (center - support + 1e-6).floor() as isize;
        let right = (center + support - 1e-6).ceil() as isize;
        let mut taps = Vec::new();
        let mut sum = 0.0f32;
        for s in left..=right {
            let w = weight_at((center - s as f32) / filter_scale);
            if w == 0.0 {
                continue;
            }
            let index = s.clamp(0, src as isize - 1) as usize;
            taps.push((index, w));
            sum += w;
        }
        if sum != 0.0 && (sum - 1.0).abs() > 1e-6 {
            for t in &mut taps {
                t.1 /= sum;
            }
        }
        if taps.is_empty() {
            let index = center.round().clamp(0.0, (src - 1) as f32) as usize;
            taps.push((index, 1.0));
        }
        kernels.push(taps);
    }
    kernels
}

fn separable_resample(
    src: &Image<'_>,
    tw: usize,
    th: usize,
    radius: f32,
    weight_at: fn(f32) -> f32,
    scale_support: bool,
) -> Image<'static> {
    let sw = src.width;
    let sh = src.height;
    let s = src.data.as_ref();
    if sw == tw && sh == th {
        return Image {
            width: sw,
            height: sh,
            data: Cow::Owned(s.to_vec()),
        };
    }
    let x_kernel = build_kernel(tw, sw, radius, weight_at, scale_support);
    let y_kernel = build_kernel(th, sh, radius, weight_at, scale_support);
    let mut temp = vec![0f32; tw * sh * 4];
    for y in 0..sh {
        let row = y * sw * 4;
        for x in 0..tw {
            let taps = &x_kernel[x];
            let mut r = 0.0;
            let mut g = 0.0;
            let mut b = 0.0;
            let mut a = 0.0;
            for &(index, w) in taps {
                let i = row + index * 4;
                r += s[i] as f32 * w;
                g += s[i + 1] as f32 * w;
                b += s[i + 2] as f32 * w;
                a += s[i + 3] as f32 * w;
            }
            let o = (y * tw + x) * 4;
            temp[o] = r;
            temp[o + 1] = g;
            temp[o + 2] = b;
            temp[o + 3] = a;
        }
    }
    let mut out = vec![0u8; tw * th * 4];
    for y in 0..th {
        let taps = &y_kernel[y];
        for x in 0..tw {
            let mut r = 0.0;
            let mut g = 0.0;
            let mut b = 0.0;
            let mut a = 0.0;
            for &(index, w) in taps {
                let i = (index * tw + x) * 4;
                r += temp[i] * w;
                g += temp[i + 1] * w;
                b += temp[i + 2] * w;
                a += temp[i + 3] * w;
            }
            let o = (y * tw + x) * 4;
            out[o] = clamp_byte(r);
            out[o + 1] = clamp_byte(g);
            out[o + 2] = clamp_byte(b);
            out[o + 3] = clamp_byte(a);
        }
    }
    Image {
        width: tw,
        height: th,
        data: Cow::Owned(out),
    }
}

fn sharpen(src: &Image<'_>, amount: f32) -> Image<'static> {
    let w = src.width;
    let h = src.height;
    let s = src.data.as_ref();
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            for c in 0..3 {
                let c0 = s[i + c] as f32;
                let n = s[(((if y > 0 { y - 1 } else { y }) * w + x) * 4) + c] as f32;
                let sv = s[(((if y + 1 < h { y + 1 } else { y }) * w + x) * 4) + c] as f32;
                let we = s[((y * w + (if x > 0 { x - 1 } else { x })) * 4) + c] as f32;
                let e = s[((y * w + (if x + 1 < w { x + 1 } else { x })) * 4) + c] as f32;
                out[i + c] = clamp_byte(c0 * (1.0 + 4.0 * amount) - (n + sv + e + we) * amount);
            }
            out[i + 3] = s[i + 3];
        }
    }
    Image {
        width: w,
        height: h,
        data: Cow::Owned(out),
    }
}

fn average_resample(src: &Image<'_>, tw: usize, th: usize) -> Image<'static> {
    if src.width == tw && src.height == th {
        return Image {
            width: src.width,
            height: src.height,
            data: Cow::Owned(src.data.as_ref().to_vec()),
        };
    }
    if tw >= src.width && th >= src.height {
        return separable_resample(src, tw, th, 2.0, cubic_weight, true);
    }
    let pre = box_pyramid_toward(src, tw, th);
    if pre.width == tw && pre.height == th {
        return pre;
    }
    box_resample_integer(&pre, tw, th)
}

fn resample_inner(src: &Image<'_>, tw: usize, th: usize, kind: u8) -> Image<'static> {
    match kind {
        KIND_AVERAGE => average_resample(src, tw, th),
        KIND_AVERAGE_SHARP_WEAK => sharpen(&average_resample(src, tw, th), 0.35),
        KIND_AVERAGE_SHARP_STRONG => sharpen(&average_resample(src, tw, th), 0.7),
        KIND_LANCZOS => separable_resample(src, tw, th, 3.0, |t| lanczos_weight(t, 3.0), true),
        // Scale-aware Keys a=-1: edge overshoot keeps glyphs sharper than CSS auto downscale.
        _ => separable_resample(src, tw, th, 2.0, cubic_weight, true),
    }
}

/// kind: 0 average, 1 bicubic, 2 lanczos, 3 averageSharpWeak, 4 averageSharpStrong
#[wasm_bindgen]
pub fn resample_rgba(
    src: &[u8],
    width: u32,
    height: u32,
    dst_w: u32,
    dst_h: u32,
    kind: u8,
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let tw = dst_w.max(1) as usize;
    let th = dst_h.max(1) as usize;
    assert_eq!(src.len(), w * h * 4, "src len mismatch");
    let image = Image {
        width: w,
        height: h,
        data: Cow::Borrowed(src),
    };
    resample_inner(&image, tw, th, kind).data.into_owned()
}

#[wasm_bindgen]
pub fn kind_from_name(name: &str) -> u8 {
    match name {
        "average" => KIND_AVERAGE,
        "bicubic" => KIND_BICUBIC,
        "lanczos" => KIND_LANCZOS,
        "averageSharpWeak" => KIND_AVERAGE_SHARP_WEAK,
        "averageSharpStrong" => KIND_AVERAGE_SHARP_STRONG,
        _ => KIND_BICUBIC,
    }
}
