import type { ResampleKind } from "./resample";
import type { ResampleWorkerRequest, ResampleWorkerResponse } from "./resample.worker";

type Job = {
  id: number;
  source: ImageData;
  targetWidth: number;
  targetHeight: number;
  kind: ResampleKind;
  resolve: (value: ImageData) => void;
  reject: (reason?: unknown) => void;
};

let worker: Worker | null = null;
let workerFailed = false;
let nextId = 1;
const pending = new Map<number, Job>();
const queue: Job[] = [];
let busy = false;
/** In-flight / queued ids that should discard their result. */
const cancelled = new Set<number>();

function rejectAll(reason: unknown) {
  const stuck = [...pending.values(), ...queue];
  pending.clear();
  queue.length = 0;
  busy = false;
  for (const job of stuck) job.reject(reason);
}

/**
 * Drop queued (not yet running) resample jobs. The in-flight WASM call still
 * finishes, but its result is discarded so scrubbing does not drain a backlog.
 */
export function cancelQueuedResamples() {
  if (!queue.length && !pending.size) return;
  const dropped = queue.splice(0, queue.length);
  for (const job of dropped) {
    cancelled.add(job.id);
    job.reject(new Error("resample cancelled"));
  }
  for (const id of pending.keys()) cancelled.add(id);
}

function ensureWorker(): Worker | null {
  if (workerFailed) return null;
  if (worker) return worker;
  try {
    worker = new Worker(new URL("./resample.worker.ts", import.meta.url), {
      type: "module",
    });
    worker.onmessage = (event: MessageEvent<ResampleWorkerResponse>) => {
      const response = event.data;
      const job = pending.get(response.id);
      pending.delete(response.id);
      busy = false;
      const wasCancelled = cancelled.delete(response.id);
      if (!job) {
        pump();
        return;
      }
      if (wasCancelled) {
        job.reject(new Error("resample cancelled"));
        pump();
        return;
      }
      if (!response.ok) {
        job.reject(new Error(response.error || "resample worker failed"));
        pump();
        return;
      }
      job.resolve(
        new ImageData(
          new Uint8ClampedArray(response.buffer),
          response.width,
          response.height,
        ),
      );
      pump();
    };
    worker.onerror = (event) => {
      workerFailed = true;
      worker?.terminate();
      worker = null;
      rejectAll(event.error ?? new Error("resample worker crashed"));
    };
    return worker;
  } catch {
    workerFailed = true;
    return null;
  }
}

function pump() {
  if (busy) return;
  // Skip jobs cancelled while waiting.
  while (queue.length && cancelled.has(queue[0]!.id)) {
    const skipped = queue.shift()!;
    cancelled.delete(skipped.id);
    skipped.reject(new Error("resample cancelled"));
  }
  const job = queue.shift();
  if (!job) return;
  const w = ensureWorker();
  if (!w) {
    job.reject(new Error("resample worker unavailable"));
    pump();
    return;
  }
  busy = true;
  pending.set(job.id, job);
  // Copy so the caller's ImageData stays valid; transfer the copy into the worker.
  const copy = job.source.data.slice();
  const message: ResampleWorkerRequest = {
    id: job.id,
    width: job.source.width,
    height: job.source.height,
    buffer: copy.buffer as ArrayBuffer,
    targetWidth: job.targetWidth,
    targetHeight: job.targetHeight,
    kind: job.kind,
  };
  w.postMessage(message, [copy.buffer as ArrayBuffer]);
}

/**
 * Classic canvas resampling off the UI thread (WASM in a single worker queue).
 */
export function resampleImageDataAsync(
  source: ImageData,
  targetWidth: number,
  targetHeight: number,
  kind: ResampleKind,
): Promise<ImageData> {
  if (workerFailed) {
    return Promise.reject(new Error("resample worker unavailable"));
  }
  return new Promise<ImageData>((resolve, reject) => {
    queue.push({
      id: nextId++,
      source,
      targetWidth,
      targetHeight,
      kind,
      resolve,
      reject,
    });
    ensureWorker();
    pump();
  });
}
