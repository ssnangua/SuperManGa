import { readFileSync, writeFileSync } from "node:fs";
import { performance } from "node:perf_hooks";

class NodeImageData {
  data: Uint8ClampedArray;
  width: number;
  height: number;
  constructor(a: Uint8ClampedArray | number, b?: number, c?: number) {
    if (typeof a === "number") {
      this.width = a;
      this.height = b!;
      this.data = new Uint8ClampedArray(a * b! * 4);
    } else {
      this.data = a;
      this.width = b!;
      this.height = c!;
    }
  }
}
(globalThis as unknown as { ImageData: typeof NodeImageData }).ImageData = NodeImageData;

const { resampleImageData } = await import("./lib/resample-js.ts");
const wasm = await import("../src/lib/render/resample_wasm/resample_wasm.js");
await (wasm as { default: (b?: BufferSource) => Promise<unknown> }).default(
  readFileSync(new URL("../src/lib/render/resample_wasm/resample_wasm_bg.wasm", import.meta.url)),
);
const { resample_rgba, kind_from_name } = wasm as {
  resample_rgba: (
    src: Uint8Array,
    w: number,
    h: number,
    dw: number,
    dh: number,
    kind: number,
  ) => Uint8Array;
  kind_from_name: (n: string) => number;
};

function median(values: number[]) {
  const s = [...values].sort((a, b) => a - b);
  return s[Math.floor(s.length / 2)]!;
}

const buf = readFileSync(new URL("./.bench-out/sample.rgba", import.meta.url));
const w = buf.readUInt32LE(0);
const h = buf.readUInt32LE(4);
const data = new Uint8Array(buf.buffer, buf.byteOffset + 8, w * h * 4);
const tw = 1920;
const th = Math.max(1, Math.round((h * tw) / w));
const runs = 25;

function timeWasm(kindName: string) {
  const kind = kind_from_name(kindName);
  for (let i = 0; i < 3; i++) resample_rgba(data, w, h, tw, th, kind);
  const samples: number[] = [];
  for (let i = 0; i < runs; i++) {
    const t0 = performance.now();
    resample_rgba(data, w, h, tw, th, kind);
    samples.push(performance.now() - t0);
  }
  return median(samples);
}

function timeJs(kindName: "average" | "averageSharpStrong" | "bicubic" | "lanczos") {
  const src = new NodeImageData(new Uint8ClampedArray(data), w, h) as unknown as ImageData;
  for (let i = 0; i < 3; i++) resampleImageData(src, tw, th, kindName);
  const samples: number[] = [];
  for (let i = 0; i < runs; i++) {
    const t0 = performance.now();
    resampleImageData(src, tw, th, kindName);
    samples.push(performance.now() - t0);
  }
  return median(samples);
}

const lines = [
  `${w}x${h} -> ${tw}x${th}`,
  `WASM averageSharpStrong ${timeWasm("averageSharpStrong").toFixed(2)} ms`,
  `WASM average           ${timeWasm("average").toFixed(2)} ms`,
  `WASM bicubic           ${timeWasm("bicubic").toFixed(2)} ms`,
  `WASM lanczos           ${timeWasm("lanczos").toFixed(2)} ms`,
  `JS   averageSharpStrong ${timeJs("averageSharpStrong").toFixed(2)} ms`,
  `JS   average           ${timeJs("average").toFixed(2)} ms`,
  `JS   bicubic           ${timeJs("bicubic").toFixed(2)} ms`,
  `JS   lanczos           ${timeJs("lanczos").toFixed(2)} ms`,
];
const text = lines.join("\n");
writeFileSync(new URL("./.bench-out/wasm-vs-js.txt", import.meta.url), text);
console.log(text);
