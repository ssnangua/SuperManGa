//! Same algorithms as src/lib/render/resample.ts (box pyramid + separable).
use std::env;
use std::fs;
use std::path::Path;
use std::time::Instant;

#[derive(Clone)]
struct Image {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

fn clamp_byte(v: f32) -> u8 {
    if v < 0.0 {
        0
    } else if v > 255.0 {
        255
    } else {
        v as u8
    }
}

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

fn box_downsample_2x(src: &Image) -> Image {
    let sw = src.width;
    let sh = src.height;
    let tw = (sw / 2).max(1);
    let th = (sh / 2).max(1);
    let mut out = vec![0u8; tw * th * 4];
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
                let sum = src.data[i00 + c] as u16
                    + src.data[i01 + c] as u16
                    + src.data[i10 + c] as u16
                    + src.data[i11 + c] as u16;
                out[o + c] = (sum / 4) as u8;
            }
        }
    }
    Image {
        width: tw,
        height: th,
        data: out,
    }
}

fn box_pyramid_toward(src: &Image, dst_w: usize, dst_h: usize) -> Image {
    let mut cur = src.clone();
    while cur.width >= dst_w * 2 && cur.height >= dst_h * 2 {
        cur = box_downsample_2x(&cur);
    }
    cur
}

fn box_resample_integer(src: &Image, tw: usize, th: usize) -> Image {
    let sw = src.width;
    let sh = src.height;
    if sw == tw && sh == th {
        return src.clone();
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
                r += src.data[i] as u32;
                g += src.data[i + 1] as u32;
                b += src.data[i + 2] as u32;
                a += src.data[i + 3] as u32;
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
        data: out,
    }
}

fn sharpen(src: &Image, amount: f32) -> Image {
    let w = src.width;
    let h = src.height;
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            for c in 0..3 {
                let c0 = src.data[i + c] as f32;
                let n = src.data[(((if y > 0 { y - 1 } else { y }) * w + x) * 4) + c] as f32;
                let s = src.data[(((if y + 1 < h { y + 1 } else { y }) * w + x) * 4) + c] as f32;
                let we = src.data[((y * w + (if x > 0 { x - 1 } else { x })) * 4) + c] as f32;
                let e = src.data[((y * w + (if x + 1 < w { x + 1 } else { x })) * 4) + c] as f32;
                out[i + c] = clamp_byte(c0 * (1.0 + 4.0 * amount) - (n + s + e + we) * amount);
            }
            out[i + 3] = src.data[i + 3];
        }
    }
    Image {
        width: w,
        height: h,
        data: out,
    }
}

type Tap = (usize, f32);

fn build_kernel(dest: usize, src: usize, radius: f32) -> Vec<Vec<Tap>> {
    // Match app bicubic: scale-aware support + Keys a=-1.
    let scale = src as f32 / dest as f32;
    let filter_scale = scale.max(1.0);
    let support = radius * filter_scale;
    let mut kernels = Vec::with_capacity(dest);
    for i in 0..dest {
        let center = (i as f32 + 0.5) * scale - 0.5;
        let left = (center - support + 1e-6).floor() as isize;
        let right = (center + support - 1e-6).ceil() as isize;
        let mut taps = Vec::new();
        let mut sum = 0.0f32;
        for s in left..=right {
            let w = cubic_weight((center - s as f32) / filter_scale);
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

fn separable_cubic(src: &Image, tw: usize, th: usize) -> Image {
    let sw = src.width;
    let sh = src.height;
    let x_kernel = build_kernel(tw, sw, 2.0);
    let y_kernel = build_kernel(th, sh, 2.0);
    let mut temp = vec![0f32; tw * sh * 4];
    for y in 0..sh {
        let row = y * sw * 4;
        for x in 0..tw {
            let mut r = 0.0;
            let mut g = 0.0;
            let mut b = 0.0;
            let mut a = 0.0;
            for &(index, w) in &x_kernel[x] {
                let i = row + index * 4;
                r += src.data[i] as f32 * w;
                g += src.data[i + 1] as f32 * w;
                b += src.data[i + 2] as f32 * w;
                a += src.data[i + 3] as f32 * w;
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
        for x in 0..tw {
            let mut r = 0.0;
            let mut g = 0.0;
            let mut b = 0.0;
            let mut a = 0.0;
            for &(index, w) in &y_kernel[y] {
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
        data: out,
    }
}

fn average_sharp_strong(src: &Image, tw: usize, th: usize) -> Image {
    if tw >= src.width && th >= src.height {
        return sharpen(&separable_cubic(src, tw, th), 0.7);
    }
    let pre = box_pyramid_toward(src, tw, th);
    let averaged = if pre.width == tw && pre.height == th {
        pre
    } else {
        box_resample_integer(&pre, tw, th)
    };
    sharpen(&averaged, 0.7)
}

fn fit_contain(src_w: usize, src_h: usize, box_w: usize, box_h: usize) -> (usize, usize) {
    let scale = (box_w as f64 / src_w as f64).min(box_h as f64 / src_h as f64);
    (
        ((src_w as f64) * scale).round().max(1.0) as usize,
        ((src_h as f64) * scale).round().max(1.0) as usize,
    )
}

fn read_rgba(path: &Path) -> Image {
    let buf = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let width = u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize;
    let height = u32::from_le_bytes(buf[4..8].try_into().unwrap()) as usize;
    let need = width * height * 4;
    assert_eq!(buf.len(), 8 + need);
    Image {
        width,
        height,
        data: buf[8..].to_vec(),
    }
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

fn main() {
    let mut args = env::args().skip(1);
    let path = args
        .next()
        .unwrap_or_else(|| "scripts/.bench-out/sample.rgba".into());
    let box_w: usize = args.next().unwrap_or_else(|| "1920".into()).parse().unwrap();
    let box_h: usize = args.next().unwrap_or_else(|| "1080".into()).parse().unwrap();
    let runs: usize = args.next().unwrap_or_else(|| "30".into()).parse().unwrap();

    let src = read_rgba(Path::new(&path));
    let (tw, th) = fit_contain(src.width, src.height, box_w, box_h);
    println!("Native box-pyramid averageSharpStrong");
    println!("src {}×{}  dst {}×{}  runs {runs}", src.width, src.height, tw, th);

    for _ in 0..3 {
        let _ = average_sharp_strong(&src, tw, th);
    }
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t0 = Instant::now();
        let out = average_sharp_strong(&src, tw, th);
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        if out.data.is_empty() {
            unreachable!();
        }
    }
    let med = median(samples.clone());
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;
    println!("median {med:.2} ms  mean {mean:.2} ms");
}
