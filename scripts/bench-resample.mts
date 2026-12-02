/**
 * Benchmark classic "average + sharpen (strong)" kernel (JS), segmented.
 *
 * Usage:
 *   npx tsx scripts/bench-resample.mts [imagePath]
 */
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";
import { performance } from "node:perf_hooks";

const require = createRequire(import.meta.url);

// Minimal ImageData for Node (matches browser ctor overloads used by resample-js).
class NodeImageData {
  data: Uint8ClampedArray;
  width: number;
  height: number;
  constructor(swizzle: Uint8ClampedArray | number, width?: number, height?: number) {
    if (typeof swizzle === "number") {
      this.width = swizzle;
      this.height = width!;
      this.data = new Uint8ClampedArray(this.width * this.height * 4);
    } else {
      this.data = swizzle;
      this.width = width!;
      this.height = height!;
    }
  }
}
(globalThis as unknown as { ImageData: typeof NodeImageData }).ImageData = NodeImageData;

const { resampleImageData } = await import("./lib/resample-js.ts");

type Rgba = { width: number; height: number; data: Uint8ClampedArray };

function median(values: number[]) {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid]! : (sorted[mid - 1]! + sorted[mid]!) / 2;
}

function mean(values: number[]) {
  return values.reduce((a, b) => a + b, 0) / Math.max(1, values.length);
}

function decodeWithGdi(path: string): Rgba {
  // Use PowerShell System.Drawing via a tiny helper is awkward; prefer sharp if present,
  // else fall back to raw dump produced by companion script.
  try {
    const sharp = require("sharp") as typeof import("sharp");
    // sync-ish via deasync not available — use child approach below instead
    void sharp;
  } catch {
    // ignore
  }
  throw new Error(`decodeWithGdi unused for ${path}`);
}

async function decodeImage(path: string): Promise<Rgba> {
  try {
    const sharpMod = await import("sharp");
    const sharp = sharpMod.default;
    const { data, info } = await sharp(path).ensureAlpha().raw().toBuffer({ resolveWithObject: true });
    return {
      width: info.width,
      height: info.height,
      data: new Uint8ClampedArray(data.buffer, data.byteOffset, data.byteLength),
    };
  } catch {
    // Fallback: expect sibling .rgba raw written by dump script (WWWWHHHH + pixels).
    const rawPath = path.replace(/\.[^.]+$/, ".rgba");
    const buf = readFileSync(rawPath);
    const width = buf.readUInt32LE(0);
    const height = buf.readUInt32LE(4);
    return { width, height, data: new Uint8ClampedArray(buf.buffer, buf.byteOffset + 8, width * height * 4) };
  }
}

/** Nearest-neighbor upscale to simulate a larger manga page from a small sample. */
function nearestScale(src: Rgba, tw: number, th: number): Rgba {
  const out = new Uint8ClampedArray(tw * th * 4);
  for (let y = 0; y < th; y++) {
    const sy = Math.min(src.height - 1, Math.floor((y * src.height) / th));
    for (let x = 0; x < tw; x++) {
      const sx = Math.min(src.width - 1, Math.floor((x * src.width) / tw));
      const si = (sy * src.width + sx) * 4;
      const di = (y * tw + x) * 4;
      out[di] = src.data[si]!;
      out[di + 1] = src.data[si + 1]!;
      out[di + 2] = src.data[si + 2]!;
      out[di + 3] = src.data[si + 3]!;
    }
  }
  return { width: tw, height: th, data: out };
}

function fitContain(srcW: number, srcH: number, boxW: number, boxH: number) {
  const scale = Math.min(boxW / srcW, boxH / srcH);
  return {
    width: Math.max(1, Math.round(srcW * scale)),
    height: Math.max(1, Math.round(srcH * scale)),
  };
}

function timeKernel(src: ImageData, tw: number, th: number, runs: number) {
  // Warmup
  for (let i = 0; i < 3; i++) resampleImageData(src, tw, th, "averageSharpStrong");
  const samples: number[] = [];
  for (let i = 0; i < runs; i++) {
    const t0 = performance.now();
    const out = resampleImageData(src, tw, th, "averageSharpStrong");
    samples.push(performance.now() - t0);
    // Keep engine from DCE
    if (out.data[0] === 256) throw new Error("unreachable");
  }
  return { median: median(samples), mean: mean(samples), min: Math.min(...samples), max: Math.max(...samples), samples };
}

function dumpRaw(path: string, rgba: Rgba) {
  const header = Buffer.alloc(8);
  header.writeUInt32LE(rgba.width, 0);
  header.writeUInt32LE(rgba.height, 4);
  writeFileSync(path, Buffer.concat([header, Buffer.from(rgba.data)]));
}

const defaultImage =
  "C:\\Users\\NG\\AppData\\Roaming\\Cursor\\User\\workspaceStorage\\24559deadfd230332160b60ab975834c\\images\\005-fad215bb-9e0c-4b70-90ab-264518004316.jpg";

const imagePath = resolve(process.argv[2] || defaultImage);
const runs = Number(process.argv[3] || 25);
const outDir = resolve(fileURLToPath(new URL(".", import.meta.url)), ".bench-out");
mkdirSync(outDir, { recursive: true });

console.log(`JS resample bench`);
console.log(`image: ${imagePath}`);
console.log(`runs:  ${runs} (median of averageSharpStrong kernel only)`);
console.log("");

const decoded = await decodeImage(imagePath);
console.log(`decoded: ${decoded.width}×${decoded.height}`);

const cases: Array<{ name: string; src: Rgba; boxW: number; boxH: number }> = [
  { name: "sample → 1280×720 contain", src: decoded, boxW: 1280, boxH: 720 },
  { name: "sample → 1920×1080 contain", src: decoded, boxW: 1920, boxH: 1080 },
  { name: "sample → 1920×1080@2x contain", src: decoded, boxW: 3840, boxH: 2160 },
];

// Realistic manga page: large source down to 1080p (area-average path).
const mangaSrc = nearestScale(decoded, 2000, Math.round((2000 * decoded.height) / decoded.width));
cases.push({
  name: `manga-ish ${mangaSrc.width}×${mangaSrc.height} → 1920×1080 contain`,
  src: mangaSrc,
  boxW: 1920,
  boxH: 1080,
});
cases.push({
  name: `manga-ish ${mangaSrc.width}×${mangaSrc.height} → 1920×1080@2x contain`,
  src: mangaSrc,
  boxW: 3840,
  boxH: 2160,
});

const summary: Array<Record<string, unknown>> = [];

for (const c of cases) {
  const dst = fitContain(c.src.width, c.src.height, c.boxW, c.boxH);
  const srcImage = new NodeImageData(c.src.data, c.src.width, c.src.height) as unknown as ImageData;
  const mode =
    dst.width >= c.src.width && dst.height >= c.src.height ? "upscale(cubic)+sharpen" : "area-average+sharpen";
  const result = timeKernel(srcImage, dst.width, dst.height, runs);
  const row = {
    case: c.name,
    src: `${c.src.width}×${c.src.height}`,
    dst: `${dst.width}×${dst.height}`,
    mode,
    medianMs: Number(result.median.toFixed(2)),
    meanMs: Number(result.mean.toFixed(2)),
    minMs: Number(result.min.toFixed(2)),
    maxMs: Number(result.max.toFixed(2)),
  };
  summary.push(row);
  console.log(
    `${c.name}\n  ${row.src} → ${row.dst}  [${mode}]\n  median ${row.medianMs} ms  mean ${row.meanMs} ms  min ${row.minMs} max ${row.maxMs}`,
  );
}

// Dump manga-ish raw for native bench parity.
const mangaRaw = join(outDir, "manga-ish.rgba");
dumpRaw(mangaRaw, mangaSrc);
const sampleRaw = join(outDir, "sample.rgba");
dumpRaw(sampleRaw, decoded);
console.log(`\nwrote ${sampleRaw}`);
console.log(`wrote ${mangaRaw}`);
writeFileSync(join(outDir, "js-summary.json"), JSON.stringify({ imagePath, runs, summary }, null, 2));
console.log(`wrote ${join(outDir, "js-summary.json")}`);
console.log(`\nbaste name: ${basename(imagePath)}`);
