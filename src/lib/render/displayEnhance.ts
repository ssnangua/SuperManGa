/**
 * In-memory display frames for classic resample / Anime4K.
 * Priority queue: current → next → prev. Neighbors reuse cache on page turn.
 */
import { Anime4kPresenter, type Anime4kStrength } from "./anime4k";
import { ANIMATED_IMAGE_SKIP, isAnimatedImage, isAnimatedImageSkip } from "./animated";
import {
  isAnime4kProfile,
  needsCanvas2d,
  type Anime4kProfile,
  type RenderProfile,
} from "./profile";
import { imageToImageData, type ResampleKind } from "./resample";
import { cancelQueuedResamples, resampleImageDataAsync } from "./resampleAsync";
import { acquirePageSource, releasePageSource } from "../pageSourceCache";

export const ENHANCE_PRIORITY_CURRENT = 0;
export const ENHANCE_PRIORITY_NEXT = 1;
export const ENHANCE_PRIORITY_PREV = 2;

const MAX_CACHE_ENTRIES = 12;
/** Large enough for current+next+prev at high zoom (e.g. 3× ~50MB upscales). */
const MAX_CACHE_BYTES = 384 * 1024 * 1024;
const MAX_PENDING = 6;

export type DisplayEnhanceObjectFit = "fill" | "contain-top";

export type DisplayEnhanceRequest = {
  src: string;
  profile: RenderProfile;
  /** Device-pixel canvas width (includes split-half 2× when applicable). */
  canvasWidth: number;
  /** Device-pixel canvas height (fill). Ignored in the cache key for contain-top. */
  canvasHeight: number;
  objectFit: DisplayEnhanceObjectFit;
  /** devicePixelRatio used when the canvas was sized (Anime4K upscale threshold). */
  dpr: number;
  priority: number;
  /** When true, use canvasWidth/Height as-is (visible slot). Prefetch may derive height. */
  exactSize?: boolean;
  /** Separates page-stage vs scroll strip frames (different layout boxes). */
  layout?: "page" | "scroll";
};

type CacheEntry = {
  bitmap: ImageBitmap;
  bytes: number;
};

type PendingJob = {
  key: string;
  /** Captured at enqueue; discard result if `jobGeneration` moved on. */
  generation: number;
  priority: number;
  request: DisplayEnhanceRequest;
  waiters: Array<{
    resolve: (value: ImageBitmap) => void;
    reject: (reason?: unknown) => void;
  }>;
};

const cache = new Map<string, CacheEntry>();
let cacheBytes = 0;
const pending = new Map<string, PendingJob>();
/**
 * Per-key generation. `cancel*` bumps it so an in-flight job that finishes after a
 * re-request cannot resolve waiters or poison the LRU with a superseded frame.
 * (A plain cancelledKeys set was cleared on re-enqueue, which re-armed the old job.)
 */
const jobGeneration = new Map<string, number>();
let pumping = false;
let sharedAnime4k: Anime4kPresenter | null = null;
let sharedAnime4kProfile: Anime4kStrength | null = null;

function currentGeneration(key: string): number {
  return jobGeneration.get(key) ?? 0;
}

function bumpGeneration(key: string): number {
  const next = currentGeneration(key) + 1;
  jobGeneration.set(key, next);
  return next;
}

function isJobCurrent(job: PendingJob): boolean {
  return job.generation === currentGeneration(job.key);
}

function classicKind(profile: RenderProfile): ResampleKind {
  if (profile === "bicubic") return "bicubic";
  if (profile === "lanczos") return "lanczos";
  if (profile === "averageSharpWeak") return "averageSharpWeak";
  if (profile === "averageSharpStrong") return "averageSharpStrong";
  return "average";
}

export function canDisplayEnhance(profile: RenderProfile): boolean {
  return needsCanvas2d(profile) || isAnime4kProfile(profile);
}

/**
 * Include device-pixel size so zoom / DPI changes do not reuse a soft stretched frame.
 * Height is always part of the key (including contain-top): scroll layout often starts
 * at a placeholder aspect, and omitting H let a wrong-size frame stick under the same key.
 */
export function displayEnhanceKey(request: Omit<DisplayEnhanceRequest, "priority">): string {
  const w = Math.round(request.canvasWidth);
  const h = Math.round(request.canvasHeight);
  return [
    request.profile,
    request.src,
    request.objectFit,
    request.dpr,
    request.layout ?? "",
    w,
    h,
  ].join("|");
}

/** Exact size only — even 1px stretch softens glyphs after classic resample. */
function sizeCloseEnough(
  bw: number,
  bh: number,
  width: number,
  height: number,
): boolean {
  if (width < 16 || height < 16 || bw < 1 || bh < 1) return false;
  return bw === width && bh === height;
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

export function getDisplayEnhance(
  key: string,
  width?: number,
  height?: number,
): ImageBitmap | null {
  const entry = cache.get(key);
  if (!entry) return null;
  // Closed ImageBitmaps report 0×0 — drop them so we never blit a detached source.
  if (entry.bitmap.width < 1 || entry.bitmap.height < 1) {
    cache.delete(key);
    cacheBytes -= entry.bytes;
    closeBitmap(entry.bitmap);
    return null;
  }
  if (width && height && width >= 16 && height >= 16) {
    if (!sizeCloseEnough(entry.bitmap.width, entry.bitmap.height, width, height)) {
      return null;
    }
  }
  touch(key, entry);
  return entry.bitmap;
}

function putDisplayEnhance(key: string, bitmap: ImageBitmap) {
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

export function clearDisplayEnhanceCache() {
  for (const entry of cache.values()) closeBitmap(entry.bitmap);
  cache.clear();
  cacheBytes = 0;
  for (const [key, job] of [...pending.entries()]) {
    pending.delete(key);
    bumpGeneration(key);
    rejectJob(job, new Error("enhance dropped"));
  }
  jobGeneration.clear();
  cancelQueuedResamples();
  sharedAnime4k?.dispose();
  sharedAnime4k = null;
  sharedAnime4kProfile = null;
}

function trimPending() {
  while (pending.size > MAX_PENDING) {
    let worstKey: string | null = null;
    let worstPriority = -1;
    for (const [key, job] of pending) {
      if (job.priority >= worstPriority) {
        worstPriority = job.priority;
        worstKey = key;
      }
    }
    if (!worstKey) break;
    const job = pending.get(worstKey);
    pending.delete(worstKey);
    if (!job) continue;
    for (const waiter of job.waiters) {
      waiter.reject(new Error("enhance dropped"));
    }
  }
}

async function loadSource(src: string): Promise<HTMLImageElement | ImageBitmap> {
  return acquirePageSource(src, async () => {
    const response = await fetch(src);
    if (!response.ok) throw new Error(`fetch ${response.status}`);
    const blob = await response.blob();
    const bytes = new Uint8Array(await blob.arrayBuffer());
    if (isAnimatedImage(bytes)) throw new Error(ANIMATED_IMAGE_SKIP);
    return createImageBitmap(blob);
  });
}

function sourceSize(image: HTMLImageElement | ImageBitmap) {
  if ("naturalWidth" in image) {
    return { width: image.naturalWidth, height: image.naturalHeight };
  }
  return { width: image.width, height: image.height };
}

function resolveCanvasSize(
  naturalW: number,
  naturalH: number,
  hintW: number,
  hintH: number,
  objectFit: DisplayEnhanceObjectFit,
) {
  if (objectFit === "contain-top") {
    const height = Math.max(1, Math.round((hintW * naturalH) / Math.max(1, naturalW)));
    return { width: Math.max(1, hintW), height };
  }
  // Page-view fill: slots follow source aspect, so fit the page into the current
  // viewport box instead of forcing the previous page's exact pixel size.
  const scale = Math.min(
    hintW / Math.max(1, naturalW),
    hintH / Math.max(1, naturalH),
  );
  return {
    width: Math.max(1, Math.round(naturalW * scale)),
    height: Math.max(1, Math.round(naturalH * scale)),
  };
}

function drawContainTop(
  ctx: CanvasRenderingContext2D,
  image: CanvasImageSource,
  width: number,
  height: number,
  srcW: number,
  srcH: number,
) {
  const scale = Math.min(width / srcW, height / srcH);
  const dw = srcW * scale;
  const dh = srcH * scale;
  const dx = (width - dw) / 2;
  ctx.clearRect(0, 0, width, height);
  ctx.drawImage(image, dx, 0, dw, dh);
}

async function renderClassic(
  image: HTMLImageElement | ImageBitmap,
  profile: RenderProfile,
  canvasW: number,
  canvasH: number,
  objectFit: DisplayEnhanceObjectFit,
): Promise<ImageBitmap> {
  const natural = sourceSize(image);
  const src = await imageToImageData(image, natural.width, natural.height);
  let tw = canvasW;
  let th = canvasH;
  if (objectFit === "contain-top") {
    const scale = Math.min(canvasW / natural.width, canvasH / natural.height);
    tw = Math.max(1, Math.round(natural.width * scale));
    th = Math.max(1, Math.round(natural.height * scale));
  }
  const data = await resampleImageDataAsync(src, tw, th, classicKind(profile));
  const canvas = document.createElement("canvas");
  canvas.width = canvasW;
  canvas.height = canvasH;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("2d context unavailable");
  ctx.clearRect(0, 0, canvasW, canvasH);
  if (objectFit === "contain-top") {
    const dx = Math.round((canvasW - tw) / 2);
    ctx.putImageData(data, dx, 0);
  } else {
    ctx.putImageData(data, 0, 0);
  }
  return createImageBitmap(canvas);
}

function ensureSharedAnime4k(profile: Anime4kProfile) {
  if (sharedAnime4k && sharedAnime4kProfile === profile) return sharedAnime4k;
  sharedAnime4k?.dispose();
  sharedAnime4k = new Anime4kPresenter(profile);
  sharedAnime4kProfile = profile;
  return sharedAnime4k;
}

async function renderAnime4k(
  image: HTMLImageElement | ImageBitmap,
  profile: Anime4kProfile,
  canvasW: number,
  canvasH: number,
  objectFit: DisplayEnhanceObjectFit,
  dpr: number,
): Promise<ImageBitmap> {
  const canvas = document.createElement("canvas");
  canvas.width = canvasW;
  canvas.height = canvasH;
  const presenter = ensureSharedAnime4k(profile);
  presenter.draw(image, canvas, canvasW, canvasH, objectFit, dpr);
  return createImageBitmap(canvas);
}

/**
 * Load + classic/Anime4K (or plain blit) without touching the display cache.
 * Used by the magnifier frame pool so ZOOM frames do not share display LRU.
 */
export async function renderEnhanceBitmap(
  request: Omit<DisplayEnhanceRequest, "priority">,
): Promise<ImageBitmap> {
  if (!canDisplayEnhance(request.profile)) {
    throw new Error("profile does not use display enhance");
  }
  let heldSrc = "";
  try {
    const image = await loadSource(request.src);
    heldSrc = request.src;
    const natural = sourceSize(image);
    const size = request.exactSize
      ? { width: Math.max(1, request.canvasWidth), height: Math.max(1, request.canvasHeight) }
      : resolveCanvasSize(
          natural.width,
          natural.height,
          request.canvasWidth,
          request.canvasHeight,
          request.objectFit,
        );

    if (isAnime4kProfile(request.profile)) {
      return await renderAnime4k(
        image,
        request.profile,
        size.width,
        size.height,
        request.objectFit,
        request.dpr,
      );
    }
    if (needsCanvas2d(request.profile)) {
      return await renderClassic(
        image,
        request.profile,
        size.width,
        size.height,
        request.objectFit,
      );
    }
    const canvas = document.createElement("canvas");
    canvas.width = size.width;
    canvas.height = size.height;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("2d context unavailable");
    if (request.objectFit === "contain-top") {
      drawContainTop(ctx, image, size.width, size.height, natural.width, natural.height);
    } else {
      ctx.drawImage(image, 0, 0, size.width, size.height);
    }
    return await createImageBitmap(canvas);
  } finally {
    if (heldSrc) releasePageSource(heldSrc);
  }
}

async function runJob(job: PendingJob): Promise<ImageBitmap> {
  const bitmap = await renderEnhanceBitmap(job.request);
  if (!isJobCurrent(job)) {
    closeBitmap(bitmap);
    throw new Error("enhance dropped");
  }
  putDisplayEnhance(job.key, bitmap);
  return bitmap;
}

function pickNextJob(): PendingJob | null {
  let best: PendingJob | null = null;
  for (const job of pending.values()) {
    if (!best || job.priority < best.priority) best = job;
  }
  return best;
}

function rejectJob(job: PendingJob, reason: Error) {
  for (const waiter of job.waiters) waiter.reject(reason);
}

async function pump() {
  if (pumping) return;
  pumping = true;
  try {
    while (pending.size) {
      const job = pickNextJob();
      if (!job) break;
      pending.delete(job.key);
      if (!isJobCurrent(job)) {
        rejectJob(job, new Error("enhance dropped"));
        continue;
      }
      try {
        // Must honor the job's exact pixel size — a size-agnostic hit would stick a
        // first-paint (wrong-box) frame forever after layout settles (page→scroll).
        const hit = getDisplayEnhance(
          job.key,
          job.request.exactSize ? job.request.canvasWidth : undefined,
          job.request.exactSize ? job.request.canvasHeight : undefined,
        );
        const bitmap = hit ?? (await runJob(job));
        if (!isJobCurrent(job)) {
          rejectJob(job, new Error("enhance dropped"));
          continue;
        }
        for (const waiter of job.waiters) waiter.resolve(bitmap);
      } catch (error) {
        for (const waiter of job.waiters) waiter.reject(error);
      }
    }
  } finally {
    pumping = false;
    if (pending.size) void pump();
  }
}

function enqueue(request: DisplayEnhanceRequest): Promise<ImageBitmap> {
  if (!canDisplayEnhance(request.profile)) {
    return Promise.reject(new Error("profile does not use display enhance"));
  }
  if (request.canvasWidth < 16 || request.canvasHeight < 16) {
    return Promise.reject(new Error("enhance size too small"));
  }

  const key = displayEnhanceKey(request);
  const cached = getDisplayEnhance(
    key,
    request.exactSize ? request.canvasWidth : undefined,
    request.exactSize ? request.canvasHeight : undefined,
  );
  if (cached) return Promise.resolve(cached);

  const existing = pending.get(key);
  if (existing && isJobCurrent(existing)) {
    existing.priority = Math.min(existing.priority, request.priority);
    return new Promise<ImageBitmap>((resolve, reject) => {
      existing.waiters.push({ resolve, reject });
    });
  }

  const generation = currentGeneration(key);
  return new Promise<ImageBitmap>((resolve, reject) => {
    pending.set(key, {
      key,
      generation,
      priority: request.priority,
      request,
      waiters: [{ resolve, reject }],
    });
    trimPending();
    void pump();
  });
}

/** Await a display frame (coalesced + priority queue). */
export function requestDisplayEnhance(request: DisplayEnhanceRequest): Promise<ImageBitmap> {
  return enqueue(request);
}

/** Fire-and-forget neighbor warm-up. */
export function prefetchDisplayEnhance(request: DisplayEnhanceRequest): void {
  void enqueue(request).catch((error) => {
    if (isAnimatedImageSkip(error)) return;
    if (error instanceof Error && /dropped|too small|does not use/.test(error.message)) return;
  });
}

/** Drop a single pending/in-flight enhance (page turned away / scrubbed past). */
export function cancelDisplayEnhance(key: string) {
  bumpGeneration(key);
  const job = pending.get(key);
  if (job) {
    pending.delete(key);
    rejectJob(job, new Error("enhance dropped"));
  }
  // In-flight WASM still finishes once; generation check discards that result.
}

/** Drop pending neighbor jobs that are no longer in the retain set. */
export function retainDisplayEnhanceJobs(keys: Iterable<string>) {
  const keep = new Set(keys);
  for (const [key, job] of [...pending.entries()]) {
    if (keep.has(key)) continue;
    if (job.priority <= ENHANCE_PRIORITY_CURRENT) continue;
    pending.delete(key);
    bumpGeneration(key);
    rejectJob(job, new Error("enhance dropped"));
  }
}

/**
 * Drop every pending job whose key is not retained (including current).
 * Use when the visible page set changes quickly (progress scrub).
 */
export function retainAllDisplayEnhanceJobs(keys: Iterable<string>) {
  const keep = new Set(keys);
  let dropped = false;
  for (const [key, job] of [...pending.entries()]) {
    if (keep.has(key)) continue;
    pending.delete(key);
    bumpGeneration(key);
    rejectJob(job, new Error("enhance dropped"));
    dropped = true;
  }
  if (dropped) cancelQueuedResamples();
}
