<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  cssImageRendering,
  isAnime4kProfile,
  isNeuralProfile,
  needsCanvas2d,
  neuralAssetId,
  usesCssImage,
  type Anime4kProfile,
  type RenderProfile,
} from "../lib/render/profile";
import { Anime4kPresenter } from "../lib/render/anime4k";
import {
  ENHANCE_PRIORITY_CURRENT,
  ENHANCE_PRIORITY_NEXT,
  ENHANCE_PRIORITY_PREV,
  canDisplayEnhance,
  cancelDisplayEnhance,
  displayEnhanceKey,
  getDisplayEnhance,
  prefetchDisplayEnhance,
  requestDisplayEnhance,
} from "../lib/render/displayEnhance";
import {
  NEURAL_PRIORITY_CURRENT,
  NEURAL_PRIORITY_NEXT,
  NEURAL_PRIORITY_PREV,
  applyNeuralSkip,
  bookFolderName,
  isDetachedImageError,
  isNeuralCancelled,
  neuralDiskKey,
  neuralDoneFlags,
  neuralResultUrl,
  neuralSkipFlags,
  prefetchNeuralUpscale,
  resolveNeuralOutputSize,
  runNeuralUpscale,
} from "../lib/render/neural";
import { neuralPageContentTag } from "../lib/render/neuralBook";
import { comic, halfOf, logicalToPhysical, scrollResampleReady, settings } from "../reader";
import { ANIMATED_IMAGE_SKIP, isAnimatedImage, isAnimatedImageSkip } from "../lib/render/animated";
import { notifyError } from "../lib/appToast";
import { acquirePageSource, releasePageSource } from "../lib/pageSourceCache";
import type { PageHalf } from "../lib/pageSplit";

/** Settle window-resize redraws before expensive classic/neural work. */
const RESIZE_DEBOUNCE_MS = 160;

const props = defineProps<{
  src: string;
  profile: RenderProfile;
  /** Logical page index (layout / emit). */
  index: number;
  /** Physical source index for neural / disk keys. Defaults from split mapping. */
  physicalIndex?: number;
  /** Which horizontal half to show (`full` = whole page). */
  half?: PageHalf;
  alt?: string;
  /** page-stage fill vs scroll contain-top */
  objectFit?: "fill" | "contain-top";
  pending?: boolean;
  /** Neighbor page URLs for neural / classic / Anime4K prefetch (current → next → prev). */
  prefetchNextSrc?: string;
  prefetchPrevSrc?: string;
  /** Explicit neighbor physical indexes (double-page spreads may skip ±1). */
  prefetchNextIndex?: number;
  prefetchPrevIndex?: number;
  /** Predicted device-pixel paint size for neighbor enhance (from PageView layout math). */
  prefetchNextPaint?: { width: number; height: number };
  prefetchPrevPaint?: { width: number; height: number };
  /** False while warm / off-layout — cancel pending enhance so scrubbing does not backlog WASM. */
  active?: boolean;
}>();

const emit = defineEmits<{
  load: [payload: { index: number; width: number; height: number }];
  error: [payload: { index: number }];
}>();

const root = ref<HTMLElement | null>(null);
const canvasEl = ref<HTMLCanvasElement | null>(null);
/** Natural page size for OCR plane alignment under object-fit contain. */
const naturalW = ref(0);
const naturalH = ref(0);
const mediaBox = ref({ width: 0, height: 0 });
/** Base <img> (and layout) ready. */
const ready = ref(false);
/** Canvas overlay has a drawn frame; until then the base <img> shows through. */
const overlayReady = ref(false);
/** Neural upscale in flight for this slot (per-image loading veil). */
const neuralBusy = ref(false);
const neuralUrlFailed = ref(false);
const upscaledReady = ref(false);
/** Animated GIF / WebP / APNG: keep native <img> playback instead of freezing a frame. */
const skipAlgorithm = ref(false);
let source: HTMLImageElement | ImageBitmap | null = null;
let sourceKey = "";
let anime4k: Anime4kPresenter | null = null;
let drawGen = 0;
let observer: ResizeObserver | null = null;
let retryTimer = 0;
let resizeTimer = 0;
/** Debounced neighbor re-warm after window resize / zoom (independent of current enhance). */
let prefetchResizeTimer = 0;
/** True when the last classic paint skipped kernels due to scroll motion. */
let deferredClassicPreview = false;
/** True when Anime4K was skipped for a cheap drawImage during scroll. */
let deferredAnime4kPreview = false;
/** True when neural upscale was deferred until scroll settle. */
let deferredNeural = false;
/**
 * Jump-hold mounts the target as a warm ~2×2 slot (PageView paintedIndex lag).
 * syncNeuralJob bails while tiny; re-run once the slot becomes visible.
 */
let neuralSlotTiny = true;

function scrollDefersHeavy(): boolean {
  return settings.readingMode === "scroll" && !scrollResampleReady.value;
}

const mode = computed(() => {
  if (usesCssImage(props.profile) || skipAlgorithm.value) return "img" as const;
  if (isAnime4kProfile(props.profile)) return "anime4k" as const;
  return "canvas2d" as const;
});

const useOverlay = computed(() => mode.value !== "img");

const pageHalf = computed<PageHalf>(
  () => props.half ?? halfOf(props.index),
);

const physIndex = computed(() =>
  props.physicalIndex ?? logicalToPhysical(props.index),
);

const splitHalf = computed(() => pageHalf.value !== "full");

const imgStyle = computed(() => ({
  // Fallback under canvas stays smooth; pixelated only when img mode is selected.
  imageRendering: (mode.value === "img"
    ? cssImageRendering(usesCssImage(props.profile) ? props.profile : "bilinear")
    : "auto") as "auto" | "pixelated",
}));

/** Map normalized OCR boxes onto the painted bitmap (Saber: coords vs scaled display). */
const ocrPlaneStyle = computed(() => {
  const nw = naturalW.value;
  const nh = naturalH.value;
  const cw = mediaBox.value.width;
  const ch = mediaBox.value.height;
  if (nw < 1 || nh < 1 || cw < 1 || ch < 1 || props.objectFit !== "contain-top") {
    return { left: "0", top: "0", width: "100%", height: "100%" };
  }
  const scale = Math.min(cw / nw, ch / nh);
  const dw = nw * scale;
  const dh = nh * scale;
  const dx = (cw - dw) / 2;
  return {
    left: `${dx}px`,
    top: "0px",
    width: `${dw}px`,
    height: `${dh}px`,
  };
});

function syncMediaBox() {
  const el = root.value;
  if (!el) return;
  const width = el.clientWidth;
  const height = el.clientHeight;
  if (mediaBox.value.width === width && mediaBox.value.height === height) return;
  mediaBox.value = { width, height };
}

const upscaledSrc = computed(() => {
  if (skipAlgorithm.value || neuralUrlFailed.value) return "";
  if (!isNeuralProfile(props.profile)) return "";
  const physical = physIndex.value;
  if (neuralSkipFlags.value[physical]) return "";
  if (!neuralDoneFlags.value[physical]) return "";
  const assetId = neuralAssetId(props.profile);
  const key = pageDiskKey(physical, assetId);
  return key ? neuralResultUrl(key) : "";
});

function sourceSize(image: HTMLImageElement | ImageBitmap) {
  if ("naturalWidth" in image) {
    return { width: image.naturalWidth, height: image.naturalHeight };
  }
  return { width: image.width, height: image.height };
}

/**
 * Full OS / monitor scale — do not cap (capping forces CSS upscale and softens text).
 * Same issue as https://stackoverflow.com/q/41528103 : CSS `<img>` is painted at
 * device pixels automatically; canvas bitmaps are not unless we multiply by DPR.
 */
function displayDpr() {
  return window.devicePixelRatio || 1;
}

/**
 * Backing-store size in device pixels for the visible CSS box.
 * Canvas width/height must be integers; no device-pixel edge snapping.
 */
function paintSize() {
  const el = root.value;
  if (!el) return { width: 0, height: 0, dpr: 1 };
  const dpr = displayDpr();
  const rect = el.getBoundingClientRect();
  // Split halves: paint the full source into a 2×-wide bitmap; CSS crops the visible half.
  const scaleX = splitHalf.value ? 2 : 1;
  const devW = Math.max(0, Math.floor(rect.width * dpr));
  const devH = Math.max(0, Math.floor(rect.height * dpr));
  return {
    width: Math.max(0, devW * scaleX),
    height: Math.max(0, devH),
    dpr,
  };
}

/** Bitmap in device pixels; CSS fills the layout box (inset 0 / 100%). */
function ensureCanvasBacking(
  canvas: HTMLCanvasElement,
  width: number,
  height: number,
  _dpr: number,
) {
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  canvas.style.width = "";
  canvas.style.height = "";
}

function prepareOverlayCtx(ctx: CanvasRenderingContext2D) {
  // Avoid bilinear soften when the layout box CSS-scales a near-1:1 bitmap.
  ctx.imageSmoothingEnabled = false;
}

/** Last enhance cache key requested by this slot. */
let lastEnhanceKey = "";
/** Neighbor prefetch keys last enqueued by this slot (dropped on turn-away / size change). */
let lastPrefetchKeys: string[] = [];

function cancelOwnPrefetch() {
  for (const key of lastPrefetchKeys) cancelDisplayEnhance(key);
  lastPrefetchKeys = [];
}

function cancelOwnEnhance() {
  if (lastEnhanceKey) {
    cancelDisplayEnhance(lastEnhanceKey);
    lastEnhanceKey = "";
  } else if (canDisplayEnhance(props.profile)) {
    const dpr = displayDpr();
    // Key includes size; placeholders are only used to cancel in-flight work.
    cancelDisplayEnhance(
      displayEnhanceKey(
        enhanceRequest(props.src, 16, 16, dpr, ENHANCE_PRIORITY_CURRENT, true),
      ),
    );
  }
  cancelOwnPrefetch();
}

function reportNatural(fullW: number, fullH: number) {
  const half = pageHalf.value;
  if (half === "full") {
    naturalW.value = fullW;
    naturalH.value = fullH;
    emit("load", { index: props.index, width: fullW, height: fullH });
    return;
  }
  const leftW = Math.floor(fullW / 2);
  const w = half === "left" ? leftW : fullW - leftW;
  naturalW.value = w;
  naturalH.value = fullH;
  emit("load", { index: props.index, width: w, height: fullH });
}

function scheduleRetry() {
  window.clearTimeout(retryTimer);
  retryTimer = window.setTimeout(() => {
    void redraw();
  }, 32);
}

function scheduleResizeRedraw() {
  window.clearTimeout(resizeTimer);
  resizeTimer = window.setTimeout(() => {
    if (useOverlay.value) void redraw();
  }, RESIZE_DEBOUNCE_MS);
}

/** Re-prefetch neighbors at the latest predicted paint size after layout settles. */
function scheduleResizePrefetch() {
  window.clearTimeout(prefetchResizeTimer);
  prefetchResizeTimer = window.setTimeout(() => {
    if (!props.active || !useOverlay.value) return;
    if (!canDisplayEnhance(props.profile)) return;
    scheduleEnhancePrefetch(0, 0, displayDpr());
  }, RESIZE_DEBOUNCE_MS);
}

/** Let the browser paint (e.g. close menus) before CPU-heavy classic/neural work. */
function afterPaint() {
  return new Promise<void>((resolve) => {
    requestAnimationFrame(() => {
      setTimeout(resolve, 0);
    });
  });
}

function revealOverlay() {
  overlayReady.value = true;
  ready.value = true;
}

/**
 * True when the slot we painted into is still the live layout size.
 * Scroll layout often starts at a placeholder aspect, then jumps to the real
 * page size mid-resample; revealing that bitmap would CSS-stretch into the new
 * box (wrong-ratio flash). Retry against the settled size instead.
 */
function paintSizeStillCurrent(width: number, height: number): boolean {
  const now = paintSize();
  return now.width === width && now.height === height;
}

/** Scroll strips should match source aspect; skip enhance until layout catches up. */
function paintAspectPlausible(
  width: number,
  height: number,
  naturalW: number,
  naturalH: number,
): boolean {
  if (props.objectFit !== "contain-top") return true;
  if (width < 16 || height < 16 || naturalW < 1 || naturalH < 1) return false;
  const want = naturalW / naturalH;
  const got = width / height;
  return Math.abs(got - want) / want <= 0.12;
}

function revealOverlayIfCurrent(width: number, height: number) {
  if (!paintSizeStillCurrent(width, height)) {
    scheduleRetry();
    return;
  }
  revealOverlay();
}

function pageDiskKey(physical: number, assetId: string): string {
  const book = comic.value;
  const page = book?.pages[physical];
  if (!book || !page) return "";
  return neuralDiskKey(
    assetId,
    settings.neuralTargetSize,
    bookFolderName(book.path),
    page.relPath || page.name,
    neuralPageContentTag(physical),
  );
}

function scheduleNeuralPrefetch(assetId: string) {
  const targetSize = settings.neuralTargetSize;
  if (props.prefetchNextSrc) {
    const nextIndex = props.prefetchNextIndex ?? physIndex.value + 1;
    prefetchNeuralUpscale(props.prefetchNextSrc, assetId, targetSize, NEURAL_PRIORITY_NEXT, {
      cacheKey: pageDiskKey(nextIndex, assetId),
      pageIndex: nextIndex,
    });
  }
  if (props.prefetchPrevSrc) {
    const prevIndex = props.prefetchPrevIndex ?? physIndex.value - 1;
    if (prevIndex >= 0) {
      prefetchNeuralUpscale(props.prefetchPrevSrc, assetId, targetSize, NEURAL_PRIORITY_PREV, {
        cacheKey: pageDiskKey(prevIndex, assetId),
        pageIndex: prevIndex,
      });
    }
  }
}

function enhanceRequest(
  src: string,
  width: number,
  height: number,
  dpr: number,
  priority: number,
  exactSize = false,
) {
  return {
    src,
    profile: props.profile,
    canvasWidth: width,
    canvasHeight: height,
    objectFit: (props.objectFit === "contain-top" ? "contain-top" : "fill") as "fill" | "contain-top",
    dpr,
    priority,
    exactSize,
    layout: (settings.readingMode === "scroll" ? "scroll" : "page") as "page" | "scroll",
  };
}

/** Neighbor warm-up for classic resample / Anime4K (current → next → prev). */
function scheduleEnhancePrefetch(_width: number, _height: number, dpr: number) {
  if (!canDisplayEnhance(props.profile)) return;
  if (scrollDefersHeavy()) return;

  const nextKeys: string[] = [];
  if (props.prefetchNextSrc && props.prefetchNextPaint) {
    const { width, height } = props.prefetchNextPaint;
    if (width >= 16 && height >= 16) {
      const req = enhanceRequest(
        props.prefetchNextSrc,
        width,
        height,
        dpr,
        ENHANCE_PRIORITY_NEXT,
        true,
      );
      nextKeys.push(displayEnhanceKey(req));
      prefetchDisplayEnhance(req);
    }
  }
  if (props.prefetchPrevSrc && props.prefetchPrevPaint) {
    const { width, height } = props.prefetchPrevPaint;
    if (width >= 16 && height >= 16) {
      const req = enhanceRequest(
        props.prefetchPrevSrc,
        width,
        height,
        dpr,
        ENHANCE_PRIORITY_PREV,
        true,
      );
      nextKeys.push(displayEnhanceKey(req));
      prefetchDisplayEnhance(req);
    }
  }
  // Drop only this slot's previous neighbor keys (size change / new targets).
  // Do not wipe the whole neighbor queue — double-page mates schedule their own.
  const keep = new Set(nextKeys);
  for (const key of lastPrefetchKeys) {
    if (!keep.has(key)) cancelDisplayEnhance(key);
  }
  lastPrefetchKeys = nextKeys;
}

/** Returns false when the frame cannot be blitted 1:1 (never clears the canvas). */
function blitEnhanceFrame(
  ctx: CanvasRenderingContext2D,
  frame: ImageBitmap,
  width: number,
  height: number,
): boolean {
  // Only 1:1 blits — any stretch reintroduces soft resampling on top of bicubic.
  // Check before clearRect so a size mismatch cannot leave an empty overlay.
  if (frame.width < 1 || frame.height < 1) return false;
  if (frame.width !== width || frame.height !== height) return false;
  prepareOverlayCtx(ctx);
  ctx.clearRect(0, 0, width, height);
  try {
    ctx.drawImage(frame, 0, 0);
  } catch (error) {
    if (isDetachedImageError(error)) return false;
    throw error;
  }
  return true;
}

/**
 * Sync cache hit path: blit pre-enhanced frame and show overlay without waiting
 * on decode / worker. Used on warm→visible so the base <img> never flashes.
 */
function blitCachedEnhanceAt(
  canvas: HTMLCanvasElement,
  width: number,
  height: number,
  dpr: number,
): boolean {
  if (!canDisplayEnhance(props.profile) || width < 16 || height < 16) return false;
  if (scrollDefersHeavy()) return false;
  const key = displayEnhanceKey(
    enhanceRequest(props.src, width, height, dpr, ENHANCE_PRIORITY_CURRENT, true),
  );
  const frame = getDisplayEnhance(key, width, height);
  if (!frame) return false;
  ensureCanvasBacking(canvas, width, height, dpr);
  const ctx = canvas.getContext("2d");
  if (!ctx) return false;
  if (!blitEnhanceFrame(ctx, frame, width, height)) return false;
  deferredClassicPreview = false;
  deferredAnime4kPreview = false;
  revealOverlay();
  return true;
}

async function loadSourceBitmap(): Promise<HTMLImageElement | ImageBitmap> {
  // Must fetch -> blob -> ImageBitmap. Drawing the display <img> (comic://) taints 2d and
  // breaks getImageData used by classic resampling.
  try {
    const response = await fetch(props.src);
    if (!response.ok) throw new Error(`fetch ${response.status}`);
    const blob = await response.blob();
    const bytes = new Uint8Array(await blob.arrayBuffer());
    if (isAnimatedImage(bytes)) {
      skipAlgorithm.value = true;
      throw new Error(ANIMATED_IMAGE_SKIP);
    }
    return await createImageBitmap(blob);
  } catch (error) {
    if (skipAlgorithm.value || isAnimatedImageSkip(error)) throw error;
    const image = new Image();
    image.crossOrigin = "anonymous";
    image.decoding = "async";
    image.src = props.src;
    await image.decode().catch(() => undefined);
    if (!image.naturalWidth) throw new Error("decode failed");
    return image;
  }
}

async function ensureSource() {
  if (source && sourceKey === props.src) return source;
  const previousKey = sourceKey;
  if (previousKey && previousKey !== props.src) {
    releasePageSource(previousKey);
    source = null;
    sourceKey = "";
  }
  const bitmap = await acquirePageSource(props.src, loadSourceBitmap);
  source = bitmap;
  sourceKey = props.src;
  return bitmap;
}

function drawContainTop(
  ctx: CanvasRenderingContext2D,
  image: CanvasImageSource,
  width: number,
  height: number,
  srcW: number,
  srcH: number,
) {
  prepareOverlayCtx(ctx);
  const scale = Math.min(width / srcW, height / srcH);
  const dw = srcW * scale;
  const dh = srcH * scale;
  const dx = (width - dw) / 2;
  ctx.clearRect(0, 0, width, height);
  ctx.drawImage(image, dx, 0, dw, dh);
}

let neuralJobGen = 0;

async function syncNeuralJob() {
  if (!isNeuralProfile(props.profile) || skipAlgorithm.value) {
    neuralBusy.value = false;
    deferredNeural = false;
    return;
  }
  if (scrollDefersHeavy()) {
    deferredNeural = true;
    neuralBusy.value = false;
    return;
  }
  deferredNeural = false;
  if ((root.value?.clientWidth ?? 0) < 16) {
    neuralBusy.value = false;
    return;
  }
  const assetId = neuralAssetId(props.profile);
  const physical = physIndex.value;
  const gen = ++neuralJobGen;
  if (neuralSkipFlags.value[physical] || neuralDoneFlags.value[physical]) {
    neuralBusy.value = false;
    scheduleNeuralPrefetch(assetId);
    return;
  }
  try {
    const image = await ensureSource();
    if (gen !== neuralJobGen) return;
    if (skipAlgorithm.value) {
      neuralBusy.value = false;
      return;
    }
    const natural = sourceSize(image);
    const neuralSize = resolveNeuralOutputSize(
      natural.width,
      natural.height,
      settings.neuralTargetSize,
    );
    if (!neuralSize) {
      applyNeuralSkip(physical);
      neuralBusy.value = false;
      scheduleNeuralPrefetch(assetId);
      return;
    }
    neuralBusy.value = true;
    scheduleNeuralPrefetch(assetId);
    await runNeuralUpscale(image, assetId, neuralSize.width, neuralSize.height, {
      cacheKey: pageDiskKey(physical, assetId),
      pageIndex: physical,
      priority: NEURAL_PRIORITY_CURRENT,
      requeueOnCancel: false,
    });
  } catch (error) {
    if (gen !== neuralJobGen || isDetachedImageError(error) || isNeuralCancelled(error)) return;
    if (skipAlgorithm.value || isAnimatedImageSkip(error)) {
      neuralBusy.value = false;
      return;
    }
    notifyError(String(error));
  } finally {
    if (gen === neuralJobGen) neuralBusy.value = false;
  }
}

async function redraw() {
  if (!useOverlay.value) return;
  const gen = ++drawGen;
  await nextTick();
  const canvas = canvasEl.value;
  if (!canvas) {
    scheduleRetry();
    return;
  }
  const { width, height, dpr } = paintSize();
  if (width < 2 || height < 2) {
    scheduleRetry();
    return;
  }

  // Cache hit before decode: skip original→enhanced wait on page turns.
  if (
    canDisplayEnhance(props.profile)
    && width >= 16
    && height >= 16
    && blitCachedEnhanceAt(canvas, width, height, dpr)
  ) {
    scheduleEnhancePrefetch(width, height, dpr);
    void ensureSource()
      .then((image) => {
        if (gen !== drawGen || skipAlgorithm.value) return;
        const natural = sourceSize(image);
        reportNatural(natural.width, natural.height);
        syncMediaBox();
      })
      .catch((error) => {
        if (gen !== drawGen || isDetachedImageError(error) || isAnimatedImageSkip(error)) return;
      });
    return;
  }

  try {
    const image = await ensureSource();
    if (gen !== drawGen) return;
    if (skipAlgorithm.value || !useOverlay.value) {
      overlayReady.value = false;
      ready.value = true;
      return;
    }
    const natural = sourceSize(image);
    ready.value = true;
    reportNatural(natural.width, natural.height);
    syncMediaBox();

    if (
      (mode.value === "anime4k" && isAnime4kProfile(props.profile))
      || needsCanvas2d(props.profile)
    ) {
      const preview = width < 16 || height < 16;
      const deferHeavy = scrollDefersHeavy();
      const isAnime = mode.value === "anime4k" && isAnime4kProfile(props.profile);

      const ctx = canvas.getContext("2d", { willReadFrequently: !isAnime });
      if (!ctx) return;
      prepareOverlayCtx(ctx);

      const ensureCanvasSize = () => {
        ensureCanvasBacking(canvas, width, height, dpr);
      };

      if (preview) {
        ensureCanvasSize();
        ctx.drawImage(image, 0, 0, width, height);
        // Tiny warm slots stay overlay-hidden so a 2px bitmap is never CSS-stretched on reveal.
        return;
      }

      if (deferHeavy) {
        ensureCanvasSize();
        if (isAnime) deferredAnime4kPreview = true;
        else deferredClassicPreview = true;
        if (props.objectFit === "contain-top") {
          drawContainTop(ctx, image, width, height, natural.width, natural.height);
        } else {
          ctx.clearRect(0, 0, width, height);
          ctx.drawImage(image, 0, 0, width, height);
        }
        revealOverlayIfCurrent(width, height);
        return;
      }

      // Re-check cache in case a prior frame finished while we decoded.
      if (blitCachedEnhanceAt(canvas, width, height, dpr)) {
        scheduleEnhancePrefetch(width, height, dpr);
        return;
      }

      if (!paintAspectPlausible(width, height, natural.width, natural.height)) {
        overlayReady.value = false;
        scheduleRetry();
        return;
      }

      // Anime4K: cheap canvas preview while enhance runs.
      // Classic: hide overlay so the base <img> (original) shows until resample finishes.
      if (isAnime) {
        ensureCanvasSize();
        prepareOverlayCtx(ctx);
        if (props.objectFit === "contain-top") {
          drawContainTop(ctx, image, width, height, natural.width, natural.height);
        } else {
          ctx.clearRect(0, 0, width, height);
          ctx.drawImage(image, 0, 0, width, height);
        }
        revealOverlayIfCurrent(width, height);
        await afterPaint();
        if (gen !== drawGen) return;
        if (!paintSizeStillCurrent(width, height)) {
          scheduleRetry();
          return;
        }
      } else {
        // Classic: show base <img> until resample finishes (avoids blank page turns).
        overlayReady.value = false;
      }

      // Enqueue neighbors before awaiting current so upscales can overlap.
      scheduleEnhancePrefetch(width, height, dpr);

      const req = enhanceRequest(props.src, width, height, dpr, ENHANCE_PRIORITY_CURRENT, true);
      lastEnhanceKey = displayEnhanceKey(req);
      try {
        const frame = await requestDisplayEnhance(req);
        if (gen !== drawGen) return;
        if (!paintSizeStillCurrent(width, height)) {
          scheduleRetry();
          return;
        }
        ensureCanvasSize();
        if (!blitEnhanceFrame(ctx, frame, width, height)) {
          // Wrong-size / detached cache frame — keep base <img>, retry settle.
          overlayReady.value = false;
          scheduleRetry();
          return;
        }
        if (isAnime) deferredAnime4kPreview = false;
        else deferredClassicPreview = false;
        revealOverlayIfCurrent(width, height);
        scheduleEnhancePrefetch(width, height, dpr);
      } catch (error) {
        if (gen !== drawGen || isDetachedImageError(error) || isAnimatedImageSkip(error)) return;
        // Cancelled / superseded while scrubbing — base <img> stays; retry shortly.
        if (
          error instanceof Error
          && /enhance dropped|resample cancelled/.test(error.message)
        ) {
          overlayReady.value = false;
          scheduleRetry();
          return;
        }
        if (isAnime) {
          const strength = props.profile as Anime4kProfile;
          if (!anime4k || anime4k.currentProfile !== strength) {
            anime4k?.dispose();
            anime4k = new Anime4kPresenter(strength);
          }
          anime4k.draw(
            image,
            canvas,
            width,
            height,
            props.objectFit === "contain-top" ? "contain-top" : "fill",
            dpr,
          );
          deferredAnime4kPreview = false;
          revealOverlayIfCurrent(width, height);
          scheduleEnhancePrefetch(width, height, dpr);
        } else if (needsCanvas2d(props.profile)) {
          // Classic fallback: last resort blit of source so the slot is not empty forever.
          ensureCanvasSize();
          prepareOverlayCtx(ctx);
          if (props.objectFit === "contain-top") {
            drawContainTop(ctx, image, width, height, natural.width, natural.height);
          } else {
            ctx.clearRect(0, 0, width, height);
            ctx.drawImage(image, 0, 0, width, height);
          }
          deferredClassicPreview = false;
          revealOverlayIfCurrent(width, height);
        }
      }
      return;
    }

    anime4k?.dispose();
    anime4k = null;
    ensureCanvasBacking(canvas, width, height, dpr);
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx) return;
    prepareOverlayCtx(ctx);

    if (props.objectFit === "contain-top") {
      drawContainTop(ctx, image, width, height, natural.width, natural.height);
    } else {
      ctx.clearRect(0, 0, width, height);
      ctx.drawImage(image, 0, 0, width, height);
    }
    revealOverlayIfCurrent(width, height);
  } catch (error) {
    if (gen !== drawGen || isDetachedImageError(error)) return;
    if (skipAlgorithm.value || isAnimatedImageSkip(error)) {
      overlayReady.value = false;
      ready.value = true;
      return;
    }
    console.error("page media redraw failed", error);
    overlayReady.value = false;
    ready.value = true;
    emit("error", { index: props.index });
  }
}

function onImgLoad(event: Event) {
  const image = event.target;
  if (!(image instanceof HTMLImageElement) || !image.naturalWidth) return;
  ready.value = true;
  reportNatural(image.naturalWidth, image.naturalHeight);
  syncMediaBox();
  if (useOverlay.value) void redraw();
}

function onUpscaledLoad() {
  upscaledReady.value = true;
}

function onUpscaledError() {
  neuralUrlFailed.value = true;
  upscaledReady.value = false;
}

function onImgError() {
  ready.value = true;
  overlayReady.value = false;
  emit("error", { index: props.index });
}

function releaseSource() {
  if (sourceKey) releasePageSource(sourceKey);
  source = null;
  sourceKey = "";
}

onMounted(() => {
  neuralSlotTiny = (root.value?.clientWidth ?? 0) < 16;
  observer = new ResizeObserver(() => {
    syncMediaBox();
    const wasTiny = neuralSlotTiny;
    const tiny = (root.value?.clientWidth ?? 0) < 16;
    if (isNeuralProfile(props.profile) && wasTiny && !tiny) {
      void syncNeuralJob();
    }
    neuralSlotTiny = tiny;

    // warm→visible (or resize): prefer sync cache blit so the base <img> never shows.
    if (canDisplayEnhance(props.profile) && !tiny && canvasEl.value) {
      const { width, height, dpr } = paintSize();
      if (blitCachedEnhanceAt(canvasEl.value, width, height, dpr)) {
        scheduleEnhancePrefetch(width, height, dpr);
        // Size may still be settling on window resize; debounce a verify pass.
        if (!wasTiny) scheduleResizeRedraw();
        return;
      }
      // Size mismatch: hide before CSS stretches a stale bitmap. Same-size page
      // turns keep the previous overlay until redraw blits the new frame.
      const canvas = canvasEl.value;
      if (
        overlayReady.value
        && (canvas.width !== width || canvas.height !== height)
      ) {
        overlayReady.value = false;
      }
      if (wasTiny) {
        void redraw();
        return;
      }
    } else if (overlayReady.value && canvasEl.value) {
      const { width, height } = paintSize();
      if (canvasEl.value.width !== width || canvasEl.value.height !== height) {
        overlayReady.value = false;
      }
    }
    scheduleResizeRedraw();
    // Do not wait for current-page enhance — re-warm neighbors at the new size.
    scheduleResizePrefetch();
  });
  if (root.value) observer.observe(root.value);
  syncMediaBox();
  if (useOverlay.value) void redraw();
  if (isNeuralProfile(props.profile)) void syncNeuralJob();
});

onBeforeUnmount(() => {
  drawGen += 1;
  cancelOwnEnhance();
  neuralBusy.value = false;
  window.clearTimeout(retryTimer);
  window.clearTimeout(resizeTimer);
  window.clearTimeout(prefetchResizeTimer);
  observer?.disconnect();
  anime4k?.dispose();
  anime4k = null;
  releaseSource();
});

watch(
  () => props.src,
  () => {
    // Invalidate in-flight redraws before closing ImageBitmap (avoids detached drawImage).
    drawGen += 1;
    cancelOwnEnhance();
    releaseSource();
    // Show the decoded original under a hidden overlay until resample finishes.
    ready.value = false;
    overlayReady.value = false;
    neuralBusy.value = false;
    skipAlgorithm.value = false;
    neuralUrlFailed.value = false;
    upscaledReady.value = false;
    if (useOverlay.value) void redraw();
    if (isNeuralProfile(props.profile)) void syncNeuralJob();
  },
);

watch(
  () => props.active,
  (on, was) => {
    if (on === false) {
      drawGen += 1;
      cancelOwnEnhance();
      return;
    }
    if (was === false && useOverlay.value) {
      // warm→visible: blit cached neighbor frame as soon as layout settles.
      void nextTick(() => {
        const canvas = canvasEl.value;
        if (canvas) {
          const { width, height, dpr } = paintSize();
          if (blitCachedEnhanceAt(canvas, width, height, dpr)) {
            scheduleEnhancePrefetch(width, height, dpr);
            return;
          }
        }
        void redraw();
      });
    }
  },
);

/** Zoom / fit / viewport changes update predicted neighbor paint — re-warm cache. */
watch(
  () =>
    [
      props.prefetchNextSrc,
      props.prefetchPrevSrc,
      props.prefetchNextPaint?.width,
      props.prefetchNextPaint?.height,
      props.prefetchPrevPaint?.width,
      props.prefetchPrevPaint?.height,
      props.profile,
    ] as const,
  () => {
    if (!props.active || !useOverlay.value) return;
    scheduleEnhancePrefetch(0, 0, displayDpr());
  },
  { flush: "post" },
);

watch(
  () => [props.profile, props.objectFit, mode.value] as const,
  (current, previous) => {
    anime4k?.dispose();
    anime4k = null;
    neuralBusy.value = false;
    if (!useOverlay.value) {
      overlayReady.value = false;
      if (isNeuralProfile(props.profile)) void syncNeuralJob();
      return;
    }
    // Hide overlay while canvas remounts (2d / anime4k); base <img> stays visible.
    if (!previous || previous[2] !== current[2]) overlayReady.value = false;
    void redraw();
  },
  { flush: "post" },
);

watch(
  () => settings.neuralTargetSize,
  () => {
    if (!isNeuralProfile(props.profile)) return;
    neuralBusy.value = false;
    neuralUrlFailed.value = false;
    upscaledReady.value = false;
    void syncNeuralJob();
  },
);

watch(
  () => neuralDoneFlags.value[physIndex.value],
  (done) => {
    if (!isNeuralProfile(props.profile) || !done) return;
    neuralBusy.value = false;
  },
);

watch(scrollResampleReady, (ready) => {
  if (!ready || settings.readingMode !== "scroll") return;
  if (deferredClassicPreview && needsCanvas2d(props.profile) && useOverlay.value) {
    void redraw();
  }
  if (deferredAnime4kPreview && mode.value === "anime4k" && useOverlay.value) {
    void redraw();
  }
  if (deferredNeural && isNeuralProfile(props.profile)) {
    void syncNeuralJob();
  }
});

watch(upscaledSrc, () => {
  upscaledReady.value = false;
});
</script>

<template>
  <div
    ref="root"
    class="page-media"
    :class="{ pending, show: ready, overlay: useOverlay }"
    :data-half="pageHalf"
  >
    <div class="page-media-inner">
      <img
        class="page-bitmap base"
        :class="{
          'base-covered':
            (useOverlay && overlayReady) || (!!upscaledSrc && upscaledReady),
        }"
        :src="src"
        :data-index="index"
        :alt="alt || String(index + 1)"
        :style="imgStyle"
        draggable="false"
        @load="onImgLoad"
        @error="onImgError"
      />
      <img
        v-if="upscaledSrc"
        class="page-bitmap overlay"
        :class="{ show: upscaledReady }"
        :src="upscaledSrc"
        :alt="alt || String(index + 1)"
        :style="imgStyle"
        draggable="false"
        @load="onUpscaledLoad"
        @error="onUpscaledError"
      />
      <!-- :key remounts when context family changes (2d / anime4k). -->
      <canvas
        v-if="useOverlay"
        :key="mode"
        ref="canvasEl"
        class="page-bitmap overlay"
        :class="{ show: overlayReady }"
        :data-index="index"
      />
    </div>
    <div v-if="neuralBusy" class="page-media-neural-busy" aria-hidden="true" />
    <div class="page-media-ocr-plane" :style="ocrPlaneStyle">
      <slot />
    </div>
  </div>
</template>

<style scoped>
.scroll-view img,
.page-stage img,
.scroll-view .page-bitmap,
.page-stage .page-bitmap,
.page-media {
  display: block;
  width: 100%;
  min-width: 0;
  min-height: 0;
  background: var(--img);
}

.page-media {
  position: relative;
  height: 100%;
}

.page-media-inner {
  position: relative;
  width: 100%;
  height: 100%;
}

.page-media[data-half="left"],
.page-media[data-half="right"] {
  overflow: hidden;
}

.page-media[data-half="left"] .page-media-inner,
.page-media[data-half="right"] .page-media-inner {
  width: 200%;
  height: 100%;
}

.page-media[data-half="right"] .page-media-inner {
  margin-left: -100%;
}

.page-media .page-bitmap {
  width: 100%;
  height: 100%;
  background: transparent;
  object-fit: fill;
}

/*
 * contain-top canvases leave transparent letterbox; a visible base <img> underneath
 * stacks into a shingled double-image (especially in scroll mode). Hide the base
 * once an overlay is covering it; keep it visible while waiting for enhance so
 * page turns do not flash blank.
 */
.page-media .page-bitmap.base.base-covered {
  opacity: 0;
}

/* Canvas overlay fills the layout box; backing store is sized in device pixels. */
.page-media .page-bitmap.overlay {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  max-width: none;
  max-height: none;
  opacity: 0;
  pointer-events: none;
}

.page-media .page-bitmap.overlay.show {
  opacity: 1;
}

.page-media-neural-busy {
  position: absolute;
  inset: 0;
  z-index: 2;
  pointer-events: none;
  background-color: color-mix(in srgb, var(--img) 55%, transparent);
  background-image: linear-gradient(
    90deg,
    transparent 0%,
    color-mix(in srgb, var(--img-flow) 70%, transparent) 45%,
    transparent 90%
  );
  background-size: 200% 100%;
  animation: img-flow 1.2s linear infinite;
}

html.neural-shimmer-off .page-media-neural-busy {
  display: none;
}

@keyframes img-flow {
  0% {
    background-position: 100% 0;
  }
  100% {
    background-position: -100% 0;
  }
}

/* Align OCR % boxes to the painted bitmap when object-fit is contain. */
.page-media-ocr-plane {
  position: absolute;
  z-index: 3;
  pointer-events: none;
  overflow: hidden;
}
</style>
