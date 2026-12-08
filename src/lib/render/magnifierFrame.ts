/**
 * On-demand magnifier frames at paintSize × loupe zoom.
 * Separate LRU/queue from displayEnhance so ZOOM frames never evict page prefetch.
 */
import { isAnimatedImageSkip } from "./animated";
import {
  canDisplayEnhance,
  displayEnhanceKey,
  renderEnhanceBitmap,
  type DisplayEnhanceObjectFit,
  type DisplayEnhanceRequest,
} from "./displayEnhance";
import type { RenderProfile } from "./profile";

const MAX_CACHE_ENTRIES = 4;
/** A few full-page ZOOM frames; keep well under the display pool. */
const MAX_CACHE_BYTES = 96 * 1024 * 1024;
const MAX_PENDING = 2;

export type MagnifierFrameRequest = {
  src: string;
  profile: RenderProfile;
  canvasWidth: number;
  canvasHeight: number;
  objectFit: DisplayEnhanceObjectFit;
  dpr: number;
  layout?: "page" | "scroll";
};

type CacheEntry = {
  bitmap: ImageBitmap;
  bytes: number;
};

type PendingJob = {
  key: string;
  request: MagnifierFrameRequest;
  waiters: Array<{
    resolve: (value: ImageBitmap) => void;
    reject: (reason?: unknown) => void;
  }>;
};

const cache = new Map<string, CacheEntry>();
let cacheBytes = 0;
const pending = new Map<string, PendingJob>();
const cancelledKeys = new Set<string>();
let pumping = false;

export function magnifierFrameKey(request: MagnifierFrameRequest): string {
  return displayEnhanceKey({
    ...request,
    exactSize: true,
  });
}

function estimateBytes(width: number, height: number) {
  return Math.max(1, width) * Math.max(1, height) * 4;
}

function closeBitmap(bitmap: ImageBitmap) {
  try {
    bitmap.close();
  } catch {
    // already closed
  }
}

function touch(key: string, entry: CacheEntry) {
  cache.delete(key);
  cache.set(key, entry);
}

function evictIfNeeded() {
  while (cache.size > MAX_CACHE_ENTRIES || cacheBytes > MAX_CACHE_BYTES) {
    const oldest = cache.keys().next().value;
    if (oldest == null) break;
    const entry = cache.get(oldest);
    cache.delete(oldest);
    if (!entry) continue;
    cacheBytes -= entry.bytes;
    closeBitmap(entry.bitmap);
  }
}

function sizeMatches(bitmap: ImageBitmap, width: number, height: number) {
  return bitmap.width === width && bitmap.height === height;
}

export function getMagnifierFrame(
  key: string,
  width: number,
  height: number,
): ImageBitmap | null {
  const entry = cache.get(key);
  if (!entry) return null;
  if (width >= 16 && height >= 16 && !sizeMatches(entry.bitmap, width, height)) {
    return null;
  }
  touch(key, entry);
  return entry.bitmap;
}

function putMagnifierFrame(key: string, bitmap: ImageBitmap) {
  const existing = cache.get(key);
  if (existing) {
    cacheBytes -= existing.bytes;
    cache.delete(key);
    if (existing.bitmap !== bitmap) closeBitmap(existing.bitmap);
  }
  const bytes = estimateBytes(bitmap.width, bitmap.height);
  cacheBytes += bytes;
  cache.set(key, { bitmap, bytes });
  evictIfNeeded();
}

export function clearMagnifierFrameCache() {
  for (const entry of cache.values()) closeBitmap(entry.bitmap);
  cache.clear();
  cacheBytes = 0;
  for (const [key, job] of [...pending.entries()]) {
    pending.delete(key);
    cancelledKeys.add(key);
    for (const waiter of job.waiters) waiter.reject(new Error("magnifier cache cleared"));
  }
}

function toEnhanceRequest(request: MagnifierFrameRequest): Omit<DisplayEnhanceRequest, "priority"> {
  return {
    src: request.src,
    profile: request.profile,
    canvasWidth: request.canvasWidth,
    canvasHeight: request.canvasHeight,
    objectFit: request.objectFit,
    dpr: request.dpr,
    exactSize: true,
    layout: request.layout,
  };
}

function rejectJob(job: PendingJob, reason: Error) {
  for (const waiter of job.waiters) waiter.reject(reason);
}

function trimPending() {
  while (pending.size > MAX_PENDING) {
    const oldest = pending.keys().next().value;
    if (oldest == null) break;
    const job = pending.get(oldest);
    pending.delete(oldest);
    if (!job) continue;
    rejectJob(job, new Error("magnifier enhance dropped"));
  }
}

async function pump() {
  if (pumping) return;
  pumping = true;
  try {
    while (pending.size) {
      const key = pending.keys().next().value;
      if (key == null) break;
      const job = pending.get(key);
      pending.delete(key);
      if (!job) continue;
      if (cancelledKeys.has(job.key)) {
        cancelledKeys.delete(job.key);
        rejectJob(job, new Error("magnifier enhance dropped"));
        continue;
      }
      try {
        const hit = getMagnifierFrame(
          job.key,
          job.request.canvasWidth,
          job.request.canvasHeight,
        );
        const bitmap = hit ?? (await renderEnhanceBitmap(toEnhanceRequest(job.request)));
        if (!hit) putMagnifierFrame(job.key, bitmap);
        if (cancelledKeys.has(job.key)) {
          cancelledKeys.delete(job.key);
          rejectJob(job, new Error("magnifier enhance dropped"));
          continue;
        }
        for (const waiter of job.waiters) waiter.resolve(bitmap);
      } catch (error) {
        cancelledKeys.delete(job.key);
        for (const waiter of job.waiters) waiter.reject(error);
      }
    }
  } finally {
    pumping = false;
    if (pending.size) void pump();
  }
}

/** On-demand ZOOM frame for the loupe (no neighbor prefetch). */
export function requestMagnifierFrame(request: MagnifierFrameRequest): Promise<ImageBitmap> {
  if (!canDisplayEnhance(request.profile)) {
    return Promise.reject(new Error("profile does not use display enhance"));
  }
  if (request.canvasWidth < 16 || request.canvasHeight < 16) {
    return Promise.reject(new Error("magnifier size too small"));
  }

  const key = magnifierFrameKey(request);
  cancelledKeys.delete(key);
  const cached = getMagnifierFrame(key, request.canvasWidth, request.canvasHeight);
  if (cached) return Promise.resolve(cached);

  const existing = pending.get(key);
  if (existing) {
    return new Promise<ImageBitmap>((resolve, reject) => {
      existing.waiters.push({ resolve, reject });
    });
  }

  return new Promise<ImageBitmap>((resolve, reject) => {
    pending.set(key, {
      key,
      request,
      waiters: [{ resolve, reject }],
    });
    trimPending();
    void pump();
  });
}

/** Fire-and-forget request; swallows cancel/skip errors. */
export function ensureMagnifierFrame(request: MagnifierFrameRequest): void {
  void requestMagnifierFrame(request).catch((error) => {
    if (isAnimatedImageSkip(error)) return;
    if (
      error instanceof Error
      && /dropped|too small|does not use|cleared/.test(error.message)
    ) {
      return;
    }
  });
}
