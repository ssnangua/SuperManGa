<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from "vue";
import { maskModalOpen } from "../lib/maskModal";
import type { PageHalf } from "../lib/pageSplit";
import { canDisplayEnhance } from "../lib/render/displayEnhance";
import {
  clearMagnifierFrameCache,
  getMagnifierFrame,
  magnifierFrameKey,
  requestMagnifierFrame,
  type MagnifierFrameRequest,
} from "../lib/render/magnifierFrame";
import { isNeuralProfile } from "../lib/render/profile";
import { comic, magnifierOn, pageIndex, scrollOffset, settings, splitDoublePages } from "../reader";

/** Chrome / menus that can sit above the stage (windowed dropdowns or overlay panels). */
const CHROME_HIT =
  ".menubar, .dock, .sidebar-pane, .resizer, .overlay-sb, .bar-menu";

const LOUPE_SIZE = 200;
const ZOOM = 2;
const RADIUS = LOUPE_SIZE / 2;
/** Screen-space half-size of source content visible inside the loupe. */
const SAMPLE_RADIUS = RADIUS / ZOOM;

const visible = ref(false);
const loupeStyle = ref<Record<string, string>>({});
const clipEl = ref<HTMLElement | null>(null);
const canvasEl = ref<HTMLCanvasElement | null>(null);
const ocrHostEl = ref<HTMLElement | null>(null);

let pointerX = 0;
let pointerY = 0;
let hasPointer = false;
let raf = 0;
/** Keys we already kicked off so move storms do not spam ensure. */
const requestedKeys = new Set<string>();

type BitmapSource = HTMLImageElement | HTMLCanvasElement | ImageBitmap;

type PageHit = {
  media: HTMLElement;
  mediaRect: DOMRect;
  source: BitmapSource;
  /** When true, source is already paint×ZOOM — mapping still uses ZOOM dest size. */
  zoomFrame: boolean;
  /** Preview path uses nearest (no smoothing) vs bilinear. */
  smooth: boolean;
  bmpRect: { left: number; top: number; width: number; height: number };
  natW: number;
  natH: number;
  /** Source x-range when the page is a CSS-cropped half of a full bitmap. */
  srcX: number;
  srcW: number;
  ocrPlane: HTMLElement | null;
};

function pageHalfAttr(media: HTMLElement): PageHalf {
  const half = media.dataset.half;
  return half === "left" || half === "right" ? half : "full";
}

/** Map a visible half-page box onto the full-width source bitmap. */
function sourceXRange(half: PageHalf, natW: number): { x: number; w: number } {
  if (half === "left") {
    const w = Math.floor(natW / 2);
    return { x: 0, w };
  }
  if (half === "right") {
    const x = Math.floor(natW / 2);
    return { x, w: natW - x };
  }
  return { x: 0, w: natW };
}

function clipBounds(): DOMRect | null {
  const el = clipEl.value;
  return el ? el.getBoundingClientRect() : null;
}

function pointerInClip(clientX: number, clientY: number, clip: DOMRect) {
  return (
    clientX >= clip.left
    && clientX <= clip.right
    && clientY >= clip.top
    && clientY <= clip.bottom
  );
}

/** True when the topmost hit is chrome/menu (including menus that overhang the stage). */
function pointerOverChrome(clientX: number, clientY: number) {
  const hit = document.elementFromPoint(clientX, clientY);
  if (!(hit instanceof Element)) return false;
  return Boolean(hit.closest(CHROME_HIT));
}

function intersectsSample(rect: { left: number; top: number; width: number; height: number }, cx: number, cy: number, radius: number) {
  const right = rect.left + rect.width;
  const bottom = rect.top + rect.height;
  const nearestX = Math.max(rect.left, Math.min(cx, right));
  const nearestY = Math.max(rect.top, Math.min(cy, bottom));
  const dx = nearestX - cx;
  const dy = nearestY - cy;
  return dx * dx + dy * dy <= radius * radius;
}

function sourceNaturalSize(source: BitmapSource): { w: number; h: number } {
  if (source instanceof HTMLImageElement) {
    return { w: source.naturalWidth, h: source.naturalHeight };
  }
  if (source instanceof HTMLCanvasElement) {
    return { w: source.width, h: source.height };
  }
  return { w: source.width, h: source.height };
}

/** Painted bitmap box in screen coords (handles object-fit contain). */
function bitmapScreenRect(
  mediaRect: DOMRect,
  natW: number,
  natH: number,
  bitmapEl: Element | null,
): { left: number; top: number; width: number; height: number } {
  if (natW < 1 || natH < 1) {
    return { left: mediaRect.left, top: mediaRect.top, width: mediaRect.width, height: mediaRect.height };
  }
  const fit = bitmapEl ? getComputedStyle(bitmapEl).objectFit : "fill";
  if (fit !== "contain") {
    return { left: mediaRect.left, top: mediaRect.top, width: mediaRect.width, height: mediaRect.height };
  }
  const scale = Math.min(mediaRect.width / natW, mediaRect.height / natH);
  const dw = natW * scale;
  const dh = natH * scale;
  const pos = bitmapEl ? getComputedStyle(bitmapEl).objectPosition : "center center";
  // Scroll strips use "center top"; page stage uses fill (handled above).
  const topAligned = /\btop\b/i.test(pos);
  const dx = (mediaRect.width - dw) / 2;
  const dy = topAligned ? 0 : (mediaRect.height - dh) / 2;
  return {
    left: mediaRect.left + dx,
    top: mediaRect.top + dy,
    width: dw,
    height: dh,
  };
}

function layoutOf(media: HTMLElement): "page" | "scroll" {
  return media.closest(".scroll-view") ? "scroll" : "page";
}

function objectFitOf(media: HTMLElement): "fill" | "contain-top" {
  const base = media.querySelector("img.page-bitmap.base");
  if (!(base instanceof Element)) return "fill";
  return getComputedStyle(base).objectFit === "contain" ? "contain-top" : "fill";
}

/** Device-pixel paint size for the media box, matching PageMedia.paintSize (before loupe ZOOM). */
function paintSizeOf(media: HTMLElement, mediaRect: DOMRect) {
  const dpr = Math.max(1, window.devicePixelRatio || 1);
  const half = pageHalfAttr(media);
  const scaleX = half === "full" ? 1 : 2;
  const devW = Math.max(0, Math.floor(mediaRect.width * dpr));
  const devH = Math.max(0, Math.floor(mediaRect.height * dpr));
  return {
    width: Math.max(0, devW * scaleX),
    height: Math.max(0, devH),
    dpr,
  };
}

function pageSrc(media: HTMLElement): string | null {
  const base = media.querySelector("img.page-bitmap.base");
  if (base instanceof HTMLImageElement && base.currentSrc) return base.currentSrc;
  if (base instanceof HTMLImageElement && base.src) return base.src;
  return null;
}

function syncPreviewSource(media: HTMLElement): { source: BitmapSource; smooth: boolean } | null {
  const profile = settings.renderProfile;
  const nearest = profile === "nearest";
  const up = media.querySelector("img.page-bitmap.overlay.show");
  if (isNeuralProfile(profile) && up instanceof HTMLImageElement && up.naturalWidth > 0) {
    return { source: up, smooth: !nearest };
  }
  const base = media.querySelector("img.page-bitmap.base");
  if (base instanceof HTMLImageElement && base.naturalWidth > 0) {
    return { source: base, smooth: !nearest };
  }
  const canvas = media.querySelector("canvas.page-bitmap.overlay.show");
  if (canvas instanceof HTMLCanvasElement && canvas.width > 0 && canvas.height > 0) {
    return { source: canvas, smooth: !nearest };
  }
  return null;
}

function resolveSource(media: HTMLElement, mediaRect: DOMRect): {
  source: BitmapSource;
  zoomFrame: boolean;
  smooth: boolean;
} | null {
  const profile = settings.renderProfile;
  const preview = syncPreviewSource(media);
  if (!preview) return null;

  // Neural: sample upscaled overlay (or base fallback from preview).
  if (isNeuralProfile(profile)) {
    return { source: preview.source, zoomFrame: false, smooth: preview.smooth };
  }

  // Nearest / bilinear: sync resample via drawImage smoothing flag.
  if (profile === "nearest" || profile === "bilinear" || !canDisplayEnhance(profile)) {
    return { source: preview.source, zoomFrame: false, smooth: preview.smooth };
  }

  // Classic / Anime4K: on-demand paint×ZOOM frame from the magnifier pool.
  const src = pageSrc(media);
  if (!src) return { source: preview.source, zoomFrame: false, smooth: preview.smooth };

  const paint = paintSizeOf(media, mediaRect);
  const canvasWidth = Math.max(1, Math.round(paint.width * ZOOM));
  const canvasHeight = Math.max(1, Math.round(paint.height * ZOOM));
  if (canvasWidth < 16 || canvasHeight < 16) {
    return { source: preview.source, zoomFrame: false, smooth: preview.smooth };
  }

  const request: MagnifierFrameRequest = {
    src,
    profile,
    canvasWidth,
    canvasHeight,
    objectFit: objectFitOf(media),
    dpr: paint.dpr,
    layout: layoutOf(media),
  };
  const key = magnifierFrameKey(request);
  const cached = getMagnifierFrame(key, canvasWidth, canvasHeight);
  if (cached) {
    return { source: cached, zoomFrame: true, smooth: false };
  }
  if (!requestedKeys.has(key)) {
    requestedKeys.add(key);
    void requestMagnifierAndRefresh(request, key);
  }
  return { source: preview.source, zoomFrame: false, smooth: preview.smooth };
}

async function requestMagnifierAndRefresh(request: MagnifierFrameRequest, key: string) {
  try {
    await requestMagnifierFrame(request);
    if (magnifierOn.value && hasPointer) schedulePaint();
  } catch {
    // dropped / animated / too small
  } finally {
    // Allow retry after failure or eviction.
    requestedKeys.delete(key);
  }
}

function collectPages(cx: number, cy: number): PageHit[] {
  const nodes = document.querySelectorAll(".page-media.show, .page-media:not(.pending)");
  const hits: PageHit[] = [];
  const pad = SAMPLE_RADIUS + 2;
  for (const node of nodes) {
    if (!(node instanceof HTMLElement)) continue;
    if (node.closest(".magnifier-loupe")) continue;
    const mediaRect = node.getBoundingClientRect();
    if (mediaRect.width < 2 || mediaRect.height < 2) continue;
    if (!intersectsSample(mediaRect, cx, cy, pad)) continue;
    const resolved = resolveSource(node, mediaRect);
    if (!resolved) continue;
    const { source, zoomFrame, smooth } = resolved;
    const { w: natW, h: natH } = sourceNaturalSize(source);
    if (natW < 1 || natH < 1) continue;
    const half = pageHalfAttr(node);
    const { x: srcX, w: srcW } = sourceXRange(half, natW);
    if (srcW < 1) continue;

    // Screen letterboxing always follows the base <img> layout box (visible half aspect).
    const base = node.querySelector("img.page-bitmap.base");
    let layoutW = srcW;
    let layoutH = natH;
    if (zoomFrame && base instanceof HTMLImageElement && base.naturalWidth > 0) {
      const halfNat = sourceXRange(half, base.naturalWidth);
      layoutW = halfNat.w;
      layoutH = base.naturalHeight;
    }
    const bmpRect = bitmapScreenRect(mediaRect, layoutW, layoutH, base);
    if (!intersectsSample(bmpRect, cx, cy, pad) && !intersectsSample(mediaRect, cx, cy, pad)) {
      continue;
    }
    const ocrPlane =
      node.querySelector(".page-media-ocr-plane") instanceof HTMLElement
        ? (node.querySelector(".page-media-ocr-plane") as HTMLElement)
        : null;
    hits.push({
      media: node,
      mediaRect,
      source,
      zoomFrame,
      smooth,
      bmpRect,
      natW,
      natH,
      srcX,
      srcW,
      ocrPlane,
    });
  }
  return hits;
}

function drawHiRes(pages: PageHit[], focusX: number, focusY: number) {
  const canvas = canvasEl.value;
  if (!canvas) return;
  const dpr = Math.max(1, window.devicePixelRatio || 1);
  const pixel = Math.round(LOUPE_SIZE * dpr);
  if (canvas.width !== pixel || canvas.height !== pixel) {
    canvas.width = pixel;
    canvas.height = pixel;
  }
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.fillStyle = settings.backgroundColor;
  ctx.fillRect(0, 0, LOUPE_SIZE, LOUPE_SIZE);

  const sampleLeft = focusX - SAMPLE_RADIUS;
  const sampleTop = focusY - SAMPLE_RADIUS;
  const sampleRight = focusX + SAMPLE_RADIUS;
  const sampleBottom = focusY + SAMPLE_RADIUS;

  for (const page of pages) {
    const { source, bmpRect, natH, srcX, srcW, smooth, zoomFrame } = page;
    // Clip to the visible media box so CSS-hidden other halves are not sampled.
    const visLeft = Math.max(bmpRect.left, page.mediaRect.left);
    const visTop = Math.max(bmpRect.top, page.mediaRect.top);
    const visRight = Math.min(bmpRect.left + bmpRect.width, page.mediaRect.right);
    const visBottom = Math.min(bmpRect.top + bmpRect.height, page.mediaRect.bottom);
    const ix0 = Math.max(sampleLeft, visLeft);
    const iy0 = Math.max(sampleTop, visTop);
    const ix1 = Math.min(sampleRight, visRight);
    const iy1 = Math.min(sampleBottom, visBottom);
    if (ix1 <= ix0 || iy1 <= iy0) continue;

    const sx = srcX + ((ix0 - bmpRect.left) / bmpRect.width) * srcW;
    const sy = ((iy0 - bmpRect.top) / bmpRect.height) * natH;
    const sw = ((ix1 - ix0) / bmpRect.width) * srcW;
    const sh = ((iy1 - iy0) / bmpRect.height) * natH;
    if (sw < 0.5 || sh < 0.5) continue;

    const dx = (ix0 - sampleLeft) * ZOOM;
    const dy = (iy0 - sampleTop) * ZOOM;
    const dw = (ix1 - ix0) * ZOOM;
    const dh = (iy1 - iy0) * ZOOM;
    // ZOOM frames are already at display×ZOOM; blit 1:1 in device space via CSS×dpr transform.
    // Preview / neural / nearest-bilinear scale native → loupe with the chosen filter.
    ctx.imageSmoothingEnabled = zoomFrame ? false : smooth;
    if (smooth) ctx.imageSmoothingQuality = "high";
    try {
      ctx.drawImage(source, sx, sy, sw, sh, dx, dy, dw, dh);
    } catch {
      /* tainted */
    }
  }
}

function syncOcr(pages: PageHit[], focusX: number, focusY: number) {
  const host = ocrHostEl.value;
  if (!host) return;
  host.replaceChildren();
  for (const page of pages) {
    if (!page.ocrPlane) continue;
    const overlay = page.ocrPlane.querySelector(".ocr-overlay");
    if (!(overlay instanceof HTMLElement)) continue;
    const ocrRect = page.ocrPlane.getBoundingClientRect();
    if (ocrRect.width < 2 || ocrRect.height < 2) continue;

    const clone = overlay.cloneNode(true) as HTMLElement;
    clone.style.position = "absolute";
    clone.style.left = "0";
    clone.style.top = "0";
    clone.style.width = `${ocrRect.width}px`;
    clone.style.height = `${ocrRect.height}px`;
    clone.style.margin = "0";
    clone.style.transformOrigin = "0 0";
    clone.style.transform = `translate(${(ocrRect.left - focusX) * ZOOM + RADIUS}px, ${(ocrRect.top - focusY) * ZOOM + RADIUS}px) scale(${ZOOM})`;
    clone.style.pointerEvents = "none";
    host.appendChild(clone);
  }
}

function paint() {
  raf = 0;
  if (!magnifierOn.value || !hasPointer || maskModalOpen.value) {
    visible.value = false;
    return;
  }

  const clip = clipBounds();
  if (!clip || clip.width < 2 || clip.height < 2) {
    visible.value = false;
    return;
  }

  if (!pointerInClip(pointerX, pointerY, clip) || pointerOverChrome(pointerX, pointerY)) {
    visible.value = false;
    ocrHostEl.value?.replaceChildren();
    return;
  }

  const focusX = pointerX;
  const focusY = pointerY;
  const pages = collectPages(focusX, focusY);
  drawHiRes(pages, focusX, focusY);
  syncOcr(pages, focusX, focusY);

  loupeStyle.value = {
    left: `${focusX - RADIUS - clip.left}px`,
    top: `${focusY - RADIUS - clip.top}px`,
    width: `${LOUPE_SIZE}px`,
    height: `${LOUPE_SIZE}px`,
    background: settings.backgroundColor,
  };
  visible.value = true;
}

function schedulePaint() {
  if (raf) return;
  raf = window.requestAnimationFrame(paint);
}

function onPointerMove(event: PointerEvent) {
  pointerX = event.clientX;
  pointerY = event.clientY;
  hasPointer = true;
  if (magnifierOn.value) schedulePaint();
}

/** Leaving the window — no more stage pointer. */
function onPointerLeaveDocument() {
  if (!hasPointer) return;
  hasPointer = false;
  clearLoupe();
}

/** Scroll / glide / wheel move the page under a still pointer — refresh the loupe. */
function onStageScroll() {
  if (magnifierOn.value && hasPointer && !maskModalOpen.value) schedulePaint();
}

function refreshLoupe() {
  if (!magnifierOn.value || !hasPointer || maskModalOpen.value) return;
  schedulePaint();
  // Page swaps / layout settle one frame later.
  void nextTick(() => schedulePaint());
}

function clearLoupe() {
  visible.value = false;
  ocrHostEl.value?.replaceChildren();
}

watch(magnifierOn, (on) => {
  if (!on) {
    clearLoupe();
    requestedKeys.clear();
    clearMagnifierFrameCache();
    return;
  }
  refreshLoupe();
});

watch(maskModalOpen, (open) => {
  if (open) clearLoupe();
  else refreshLoupe();
});

watch(comic, (book) => {
  if (!book && magnifierOn.value) magnifierOn.value = false;
});

watch(
  () =>
    [
      comic.value?.sessionId,
      comic.value?.pages.length,
      pageIndex.value,
      scrollOffset.value,
      splitDoublePages.value,
      settings.renderProfile,
    ] as const,
  () => {
    requestedKeys.clear();
    refreshLoupe();
  },
);

window.addEventListener("pointermove", onPointerMove, { passive: true });
document.documentElement.addEventListener("pointerleave", onPointerLeaveDocument);
// Capture: scroll-view / page-stage (and glide RAF) don't bubble scroll.
document.addEventListener("scroll", onStageScroll, { capture: true, passive: true });

onBeforeUnmount(() => {
  window.removeEventListener("pointermove", onPointerMove);
  document.documentElement.removeEventListener("pointerleave", onPointerLeaveDocument);
  document.removeEventListener("scroll", onStageScroll, true);
  if (raf) window.cancelAnimationFrame(raf);
  clearLoupe();
  requestedKeys.clear();
  clearMagnifierFrameCache();
});
</script>

<template>
  <div
    v-show="magnifierOn"
    ref="clipEl"
    class="magnifier-clip"
    aria-hidden="true"
  >
    <div
      v-show="visible"
      class="magnifier-loupe"
      :style="loupeStyle"
    >
      <canvas ref="canvasEl" class="magnifier-loupe-canvas" />
      <div ref="ocrHostEl" class="magnifier-ocr-host" />
    </div>
  </div>
</template>

<style scoped>
.magnifier-loupe {
  position: absolute;
  border-radius: 50%;
  overflow: hidden;
  pointer-events: none;
  box-sizing: border-box;
  border: 2px solid color-mix(in srgb, var(--accent) 85%, white);
}

.magnifier-loupe-canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  display: block;
  pointer-events: none;
}

.magnifier-ocr-host {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
}

.magnifier-ocr-host :deep(*) {
  pointer-events: none !important;
}
</style>
