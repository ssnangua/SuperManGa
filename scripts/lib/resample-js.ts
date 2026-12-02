/**
 * JS reference implementation of classic resample (bench / parity only).
 * Production uses WASM via resample.worker.ts.
 */
import type { ResampleKind } from "../../src/lib/render/resample.ts";

function clamp(value: number, min: number, max: number) {
  return Math.min(max, Math.max(min, value));
}

function clampByte(value: number) {
  return value < 0 ? 0 : value > 255 ? 255 : value;
}

type Tap = { index: number; weight: number };

function lanczosWeight(x: number, a: number) {
  const ax = Math.abs(x);
  if (ax < 1e-8) return 1;
  if (ax >= a) return 0;
  const px = Math.PI * x;
  return (a * Math.sin(px) * Math.sin(px / a)) / (px * px);
}

function cubicWeight(t: number) {
  const at = Math.abs(t);
  if (at <= 1) return 1.5 * at * at * at - 2.5 * at * at + 1;
  if (at < 2) return -0.5 * at * at * at + 2.5 * at * at - 4 * at + 2;
  return 0;
}

function buildKernel(
  destSize: number,
  srcSize: number,
  radius: number,
  weightAt: (t: number) => number,
): Tap[][] {
  const scale = srcSize / destSize;
  const kernels: Tap[][] = new Array(destSize);
  for (let i = 0; i < destSize; i += 1) {
    const center = (i + 0.5) * scale - 0.5;
    const left = Math.floor(center - radius + 1e-6);
    const right = Math.ceil(center + radius - 1e-6);
    const taps: Tap[] = [];
    let sum = 0;
    for (let s = left; s <= right; s += 1) {
      const weight = weightAt(center - s);
      if (weight === 0) continue;
      const index = clamp(s, 0, srcSize - 1);
      taps.push({ index, weight });
      sum += weight;
    }
    if (sum !== 0 && sum !== 1) {
      for (const tap of taps) tap.weight /= sum;
    }
    if (taps.length === 0) {
      taps.push({ index: clamp(Math.round(center), 0, srcSize - 1), weight: 1 });
    }
    kernels[i] = taps;
  }
  return kernels;
}

function separableResample(
  source: ImageData,
  targetWidth: number,
  targetHeight: number,
  radius: number,
  weightAt: (t: number) => number,
): ImageData {
  const tw = Math.max(1, Math.round(targetWidth));
  const th = Math.max(1, Math.round(targetHeight));
  const { width, height, data } = source;
  if (width === tw && height === th) return source;

  const xKernel = buildKernel(tw, width, radius, weightAt);
  const yKernel = buildKernel(th, height, radius, weightAt);
  const temp = new Float32Array(tw * height * 4);

  for (let y = 0; y < height; y += 1) {
    const row = y * width * 4;
    for (let x = 0; x < tw; x += 1) {
      const taps = xKernel[x]!;
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let t = 0; t < taps.length; t += 1) {
        const { index, weight } = taps[t]!;
        const i = row + index * 4;
        r += data[i]! * weight;
        g += data[i + 1]! * weight;
        b += data[i + 2]! * weight;
        a += data[i + 3]! * weight;
      }
      const o = (y * tw + x) * 4;
      temp[o] = r;
      temp[o + 1] = g;
      temp[o + 2] = b;
      temp[o + 3] = a;
    }
  }

  const out = new ImageData(tw, th);
  const dst = out.data;
  for (let y = 0; y < th; y += 1) {
    const taps = yKernel[y]!;
    for (let x = 0; x < tw; x += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let t = 0; t < taps.length; t += 1) {
        const { index, weight } = taps[t]!;
        const i = (index * tw + x) * 4;
        r += temp[i]! * weight;
        g += temp[i + 1]! * weight;
        b += temp[i + 2]! * weight;
        a += temp[i + 3]! * weight;
      }
      const o = (y * tw + x) * 4;
      dst[o] = clampByte(r);
      dst[o + 1] = clampByte(g);
      dst[o + 2] = clampByte(b);
      dst[o + 3] = clampByte(a);
    }
  }
  return out;
}

/** Integer 2×2 box downsample (even dims preferred; odd edge clamps). */
function boxDownsample2x(source: ImageData): ImageData {
  const sw = source.width;
  const sh = source.height;
  const tw = Math.max(1, Math.floor(sw / 2));
  const th = Math.max(1, Math.floor(sh / 2));
  if (tw === sw && th === sh) return source;
  const out = new ImageData(tw, th);
  const src = source.data;
  const dst = out.data;
  for (let y = 0; y < th; y += 1) {
    const y0 = y * 2;
    const y1 = Math.min(sh - 1, y0 + 1);
    for (let x = 0; x < tw; x += 1) {
      const x0 = x * 2;
      const x1 = Math.min(sw - 1, x0 + 1);
      const i00 = (y0 * sw + x0) * 4;
      const i01 = (y0 * sw + x1) * 4;
      const i10 = (y1 * sw + x0) * 4;
      const i11 = (y1 * sw + x1) * 4;
      const o = (y * tw + x) * 4;
      dst[o] = (src[i00]! + src[i01]! + src[i10]! + src[i11]!) >> 2;
      dst[o + 1] = (src[i00 + 1]! + src[i01 + 1]! + src[i10 + 1]! + src[i11 + 1]!) >> 2;
      dst[o + 2] = (src[i00 + 2]! + src[i01 + 2]! + src[i10 + 2]! + src[i11 + 2]!) >> 2;
      dst[o + 3] = (src[i00 + 3]! + src[i01 + 3]! + src[i10 + 3]! + src[i11 + 3]!) >> 2;
    }
  }
  return out;
}

/**
 * Repeated 2× box while both axes can still halve toward the destination.
 * Stops when either dimension would drop below 2× the target.
 */
function boxPyramidToward(source: ImageData, dstW: number, dstH: number): ImageData {
  let cur = source;
  while (cur.width >= dstW * 2 && cur.height >= dstH * 2) {
    cur = boxDownsample2x(cur);
  }
  return cur;
}

/** Separable integer-bin box resize (fast 平均画素 final step). */
function boxResampleInteger(source: ImageData, tw: number, th: number): ImageData {
  const sw = source.width;
  const sh = source.height;
  if (sw === tw && sh === th) return source;
  const src = source.data;

  // Horizontal: sw×sh → tw×sh
  const temp = new Uint8ClampedArray(tw * sh * 4);
  for (let y = 0; y < sh; y += 1) {
    const row = y * sw * 4;
    const outRow = y * tw * 4;
    for (let x = 0; x < tw; x += 1) {
      const x0 = Math.floor((x * sw) / tw);
      const x1 = Math.min(sw, Math.max(x0 + 1, Math.floor(((x + 1) * sw) / tw)));
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      const n = x1 - x0;
      for (let sx = x0; sx < x1; sx += 1) {
        const i = row + sx * 4;
        r += src[i]!;
        g += src[i + 1]!;
        b += src[i + 2]!;
        a += src[i + 3]!;
      }
      const o = outRow + x * 4;
      if (n > 0) {
        temp[o] = (r / n) | 0;
        temp[o + 1] = (g / n) | 0;
        temp[o + 2] = (b / n) | 0;
        temp[o + 3] = (a / n) | 0;
      } else {
        temp[o + 3] = 255;
      }
    }
  }

  // Vertical: tw×sh → tw×th
  const out = new ImageData(tw, th);
  const dst = out.data;
  for (let y = 0; y < th; y += 1) {
    const y0 = Math.floor((y * sh) / th);
    const y1 = Math.min(sh, Math.max(y0 + 1, Math.floor(((y + 1) * sh) / th)));
    const n = y1 - y0;
    for (let x = 0; x < tw; x += 1) {
      let r = 0;
      let g = 0;
      let b = 0;
      let a = 0;
      for (let sy = y0; sy < y1; sy += 1) {
        const i = (sy * tw + x) * 4;
        r += temp[i]!;
        g += temp[i + 1]!;
        b += temp[i + 2]!;
        a += temp[i + 3]!;
      }
      const o = (y * tw + x) * 4;
      if (n > 0) {
        dst[o] = (r / n) | 0;
        dst[o + 1] = (g / n) | 0;
        dst[o + 2] = (b / n) | 0;
        dst[o + 3] = (a / n) | 0;
      } else {
        dst[o + 3] = 255;
      }
    }
  }
  return out;
}

function averageResample(source: ImageData, targetWidth: number, targetHeight: number): ImageData {
  const tw = Math.max(1, Math.round(targetWidth));
  const th = Math.max(1, Math.round(targetHeight));
  const { width, height } = source;
  if (width === tw && height === th) return source;

  // Upscale: area-average is undefined — sharp separable cubic.
  if (tw >= width && th >= height) {
    return separableResample(source, tw, th, 2, cubicWeight);
  }

  const pre = boxPyramidToward(source, tw, th);
  if (pre.width === tw && pre.height === th) return pre;
  return boxResampleInteger(pre, tw, th);
}

function separableWithPrepass(
  source: ImageData,
  targetWidth: number,
  targetHeight: number,
  radius: number,
  weightAt: (t: number) => number,
): ImageData {
  const tw = Math.max(1, Math.round(targetWidth));
  const th = Math.max(1, Math.round(targetHeight));
  if (source.width === tw && source.height === th) return source;
  // Large downscale: limited 2× box prepass (anti-alias), then standard separable kernel.
  const pre =
    tw < source.width && th < source.height ? boxPyramidToward(source, tw, th) : source;
  return separableResample(pre, tw, th, radius, weightAt);
}

export function sharpenImageData(source: ImageData, amount: number): ImageData {
  const { width, height, data } = source;
  const out = new ImageData(width, height);
  const dst = out.data;
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const i = (y * width + x) * 4;
      for (let c = 0; c < 3; c += 1) {
        const c0 = data[i + c] ?? 0;
        const n = data[((y > 0 ? y - 1 : y) * width + x) * 4 + c] ?? c0;
        const s = data[((y + 1 < height ? y + 1 : y) * width + x) * 4 + c] ?? c0;
        const w = data[(y * width + (x > 0 ? x - 1 : x)) * 4 + c] ?? c0;
        const e = data[(y * width + (x + 1 < width ? x + 1 : x)) * 4 + c] ?? c0;
        dst[i + c] = clampByte(c0 * (1 + 4 * amount) - (n + s + e + w) * amount);
      }
      dst[i + 3] = data[i + 3] ?? 255;
    }
  }
  return out;
}

export function resampleImageData(
  source: ImageData,
  targetWidth: number,
  targetHeight: number,
  kind: ResampleKind,
): ImageData {
  const tw = Math.max(1, Math.round(targetWidth));
  const th = Math.max(1, Math.round(targetHeight));

  if (kind === "average" || kind === "averageSharpWeak" || kind === "averageSharpStrong") {
    const averaged = averageResample(source, tw, th);
    if (kind === "averageSharpWeak") return sharpenImageData(averaged, 0.35);
    if (kind === "averageSharpStrong") return sharpenImageData(averaged, 0.7);
    return averaged;
  }

  if (kind === "lanczos") {
    return separableWithPrepass(source, tw, th, 3, (t) => lanczosWeight(t, 3));
  }

  return separableWithPrepass(source, tw, th, 2, cubicWeight);
}
