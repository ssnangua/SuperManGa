/// <reference lib="webworker" />
import type { ResampleKind } from "./resample";

export type ResampleWorkerRequest = {
  id: number;
  width: number;
  height: number;
  buffer: ArrayBuffer;
  targetWidth: number;
  targetHeight: number;
  kind: ResampleKind;
};

export type ResampleWorkerResponse =
  | {
      id: number;
      ok: true;
      width: number;
      height: number;
      buffer: ArrayBuffer;
    }
  | { id: number; ok: false; error: string };

type WasmApi = {
  default: (module_or_path?: unknown) => Promise<unknown>;
  resample_rgba: (
    src: Uint8Array,
    width: number,
    height: number,
    dst_w: number,
    dst_h: number,
    kind: number,
  ) => Uint8Array;
  kind_from_name: (name: string) => number;
};

let wasmApi: WasmApi | null = null;
let wasmInit: Promise<WasmApi> | null = null;

function ensureWasm(): Promise<WasmApi> {
  if (wasmInit) return wasmInit;
  wasmInit = (async () => {
    const mod = (await import("./resample_wasm/resample_wasm.js")) as unknown as WasmApi;
    await mod.default();
    wasmApi = mod;
    return mod;
  })();
  return wasmInit;
}

function transferBuffer(view: Uint8Array | Uint8ClampedArray): ArrayBuffer {
  const { buffer, byteOffset, byteLength } = view;
  if (byteOffset === 0 && byteLength === buffer.byteLength) {
    return buffer as ArrayBuffer;
  }
  return view.slice().buffer as ArrayBuffer;
}

async function handle(job: ResampleWorkerRequest) {
  try {
    const api = await ensureWasm();
    const srcView = new Uint8Array(job.buffer);
    const tw = Math.max(1, Math.round(job.targetWidth));
    const th = Math.max(1, Math.round(job.targetHeight));
    const kind = api.kind_from_name(job.kind);
    const out = api.resample_rgba(srcView, job.width, job.height, tw, th, kind);
    const buffer = transferBuffer(out);
    const response: ResampleWorkerResponse = {
      id: job.id,
      ok: true,
      width: tw,
      height: th,
      buffer,
    };
    (self as DedicatedWorkerGlobalScope).postMessage(response, [buffer]);
  } catch (error) {
    const response: ResampleWorkerResponse = {
      id: job.id,
      ok: false,
      error: error instanceof Error ? error.message : String(error),
    };
    (self as DedicatedWorkerGlobalScope).postMessage(response);
  }
}

void ensureWasm();

self.onmessage = (event: MessageEvent<ResampleWorkerRequest>) => {
  void handle(event.data);
};
