<script setup lang="ts">
import {
  computed,
  nextTick,
  onBeforeUnmount,
  onMounted,
  reactive,
  ref,
  watch,
} from "vue";
import type { PageHalf } from "../lib/pageSplit";
import {
  comic,
  halfOf,
  imageSrc,
  logicalToPhysical,
  pageCount,
  pageIndex,
  setIndex,
  settings,
  splitDoublePages,
  thumbLocateRequest,
  thumbnailsOpen,
  thumbSizeScrubbing,
} from "../reader";
import AppVirtualGrid from "./AppVirtualGrid.vue";

const THUMB_GAP_X = 12;
const THUMB_GAP_Y = 14;
const THUMB_PAD = 5;
const THUMB_BORDER = 2;
const THUMB_INNER_GAP = 6;
const LOAD_OVERSCAN_ROWS = 1;
const LOAD_IDLE_MS = 120;

/**
 * Pin the tile nearest the center of the thumbnail list (stage area, not the
 * window — a side panel must not shift this origin) while size or columns change.
 */
type ThumbAnchor = {
  index: number;
  /** Tile center Y minus the list container's visible center Y. */
  fromCenter: number;
};

const gridRef = ref<InstanceType<typeof AppVirtualGrid> | null>(null);
const loaded = reactive<Record<number, boolean>>({});
const columns = ref(4);
const gridWidth = ref(0);

let resizeObserver: ResizeObserver | null = null;
let gestureAnchor: ThumbAnchor | null = null;
let gestureTimer = 0;
let resizeAnchor: ThumbAnchor | null = null;
let resizeTimer = 0;
let restoreFrame = 0;
let applyingSize = false;
let resizeDirty = false;
let loadIdleTimer = 0;
let loadEpoch = 0;

const thumbSize = computed(() => Math.max(1, settings.thumbSize));

/** Fixed row stride so scroll math / virtual window stay stable. */
function estimateRowStride(size: number, showIndex: boolean, showName: boolean) {
  const inner = Math.max(1, size - 2 * THUMB_PAD - 2 * THUMB_BORDER);
  let h = 2 * THUMB_PAD + 2 * THUMB_BORDER + inner;
  if (showIndex) h += THUMB_INNER_GAP + 12;
  if (showName) h += THUMB_INNER_GAP + Math.ceil(11 * 1.3 * 2);
  return h + THUMB_GAP_Y;
}

const rowStride = computed(() =>
  estimateRowStride(
    thumbSize.value,
    settings.thumbShowIndex,
    settings.thumbShowName,
  ),
);

function scrollHost(): HTMLElement | null {
  return gridRef.value?.scrollEl ?? null;
}

function measureColumns(scroller: HTMLElement, size: number) {
  const styles = getComputedStyle(scroller);
  const pad =
    (Number.parseFloat(styles.paddingLeft) || 0)
    + (Number.parseFloat(styles.paddingRight) || 0);
  const available = Math.max(0, scroller.clientWidth - pad);
  const cols = Math.max(1, Math.floor((available + THUMB_GAP_X) / (size + THUMB_GAP_X)));
  const width = Math.min(
    available,
    cols * size + Math.max(0, cols - 1) * THUMB_GAP_X,
  );
  return { columns: cols, width };
}

function layoutGrid() {
  const scroller = scrollHost();
  if (!scroller) return columns.value;
  const size = thumbSize.value;
  const measured = measureColumns(scroller, size);
  columns.value = measured.columns;
  gridWidth.value = measured.width;
  gridRef.value?.syncViewport();
  return measured.columns;
}

function captureAnchor(): ThumbAnchor | null {
  const scroller = scrollHost();
  if (!scroller) return null;
  const view = scroller.getBoundingClientRect();
  const viewMid = (view.top + view.bottom) / 2;
  let best: ThumbAnchor | null = null;
  let bestDist = Infinity;
  for (const node of scroller.querySelectorAll<HTMLElement>(".thumb[data-index]")) {
    const rect = node.getBoundingClientRect();
    if (rect.bottom <= view.top + 1 || rect.top >= view.bottom - 1) continue;
    const index = Number(node.dataset.index);
    if (!Number.isInteger(index) || index < 0) continue;
    const mid = (rect.top + rect.bottom) / 2;
    const dist = Math.abs(mid - viewMid);
    if (dist >= bestDist) continue;
    bestDist = dist;
    best = { index, fromCenter: mid - viewMid };
  }
  return best;
}

function restoreAnchor(anchor: ThumbAnchor | null) {
  const scroller = scrollHost();
  const grid = gridRef.value;
  if (!scroller || !grid || !anchor) return;
  const node = scroller.querySelector<HTMLElement>(
    `.thumb[data-index="${anchor.index}"]`,
  );
  if (node) {
    const view = scroller.getBoundingClientRect();
    const rect = node.getBoundingClientRect();
    const mid = (rect.top + rect.bottom) / 2;
    const target = (view.top + view.bottom) / 2 + anchor.fromCenter;
    const delta = mid - target;
    if (Math.abs(delta) < 0.5) return;
    const max = Math.max(0, scroller.scrollHeight - scroller.clientHeight);
    scroller.scrollTop = Math.min(max, Math.max(0, scroller.scrollTop + delta));
    grid.syncViewport();
  } else {
    grid.scrollToIndex(anchor.index, {
      align: "center",
      fromCenter: anchor.fromCenter,
    });
  }
}

function holdGestureAnchor(anchor: ThumbAnchor | null) {
  if (anchor && !gestureAnchor) gestureAnchor = anchor;
  if (thumbSizeScrubbing.value) {
    window.clearTimeout(gestureTimer);
    return;
  }
  window.clearTimeout(gestureTimer);
  gestureTimer = window.setTimeout(() => {
    gestureAnchor = null;
  }, 400);
}

function lockScrubAnchor() {
  window.clearTimeout(gestureTimer);
  if (!gestureAnchor) gestureAnchor = captureAnchor();
}

function unlockScrubAnchor() {
  window.clearTimeout(gestureTimer);
  const anchor = gestureAnchor;
  void nextTick(() => {
    applySizeLayout(anchor);
    gestureTimer = window.setTimeout(() => {
      if (!thumbSizeScrubbing.value) gestureAnchor = null;
    }, 50);
  });
}

function holdResizeAnchor(anchor: ThumbAnchor | null) {
  if (anchor && !resizeAnchor) resizeAnchor = anchor;
  window.clearTimeout(resizeTimer);
  resizeTimer = window.setTimeout(() => {
    resizeAnchor = null;
  }, 200);
}

function onListResize() {
  if (applyingSize) {
    resizeDirty = true;
    return;
  }
  if (!scrollHost()) return;
  if (!gestureAnchor) {
    if (!resizeAnchor) resizeAnchor = captureAnchor();
    holdResizeAnchor(resizeAnchor);
  }
  applySizeLayout(gestureAnchor ?? resizeAnchor);
}

function applySizeLayout(anchor: ThumbAnchor | null) {
  applyingSize = true;
  resizeDirty = false;
  try {
    layoutGrid();
    restoreAnchor(anchor);
    layoutGrid();
    restoreAnchor(anchor);
  } finally {
    applyingSize = false;
  }
  window.cancelAnimationFrame(restoreFrame);
  restoreFrame = window.requestAnimationFrame(() => {
    applyingSize = true;
    try {
      layoutGrid();
      restoreAnchor(anchor);
    } finally {
      applyingSize = false;
    }
    if (resizeDirty) {
      onListResize();
      return;
    }
    const scroller = scrollHost();
    if (
      scroller
      && measureColumns(scroller, thumbSize.value).columns !== columns.value
    ) {
      onListResize();
      return;
    }
    loadVisibleNow();
  });
}

function choose(index: number) {
  setIndex(index, settings.readingMode === "scroll");
  thumbnailsOpen.value = false;
}

function pageName(logical: number) {
  return comic.value?.pages[logicalToPhysical(logical)]?.name ?? "";
}

/**
 * Scale page to frame height (same vertical fit as unsplit contain), clip exact
 * left/right half using the *rendered* width, and let the frame flex-center the strip.
 */
function applyHalfThumbLayout(img: HTMLImageElement, half: PageHalf) {
  const crop = img.parentElement;
  if (!crop) return;

  img.style.width = "";
  img.style.height = "";
  img.style.maxWidth = "";
  img.style.marginLeft = "";
  img.style.objectFit = "";
  img.style.display = "";
  crop.style.width = "";
  crop.style.height = "";
  crop.style.overflow = "";

  if (half !== "left" && half !== "right") {
    crop.style.width = "100%";
    crop.style.height = "100%";
    img.style.width = "100%";
    img.style.height = "100%";
    img.style.objectFit = "contain";
    img.style.display = "block";
    return;
  }

  // Lay out full page at frame height without constraining width, then measure.
  crop.style.height = "100%";
  crop.style.width = "auto";
  crop.style.maxWidth = "none";
  crop.style.overflow = "visible";
  img.style.height = "100%";
  img.style.width = "auto";
  img.style.maxWidth = "none";
  img.style.display = "block";
  img.style.objectFit = "fill";
  img.style.marginLeft = "0";

  void img.offsetWidth;
  const fullW = img.getBoundingClientRect().width;
  if (fullW < 1) return;
  const halfW = fullW / 2;

  crop.style.width = `${halfW}px`;
  crop.style.overflow = "hidden";
  img.style.marginLeft = half === "right" ? `${-halfW}px` : "0";
}

function onThumbImgLoad(ev: Event, index: number) {
  applyHalfThumbLayout(ev.target as HTMLImageElement, halfOf(index));
}

function bindThumbImg(el: unknown, index: number) {
  if (!(el instanceof HTMLImageElement)) return;
  if (el.complete && el.naturalWidth > 0) {
    applyHalfThumbLayout(el, halfOf(index));
  }
}

function relayoutVisibleHalfThumbs() {
  const root = gridRef.value?.scrollEl;
  if (!root) return;
  for (const img of root.querySelectorAll<HTMLImageElement>("img.thumb-img")) {
    const index = Number(img.dataset.index);
    if (!Number.isInteger(index) || index < 0) continue;
    applyHalfThumbLayout(img, halfOf(index));
  }
}

function markWindowLoaded() {
  const indices = gridRef.value?.getLoadIndices(LOAD_OVERSCAN_ROWS) ?? [];
  for (const index of indices) {
    if (!loaded[index]) loaded[index] = true;
  }
  void nextTick(() => {
    requestAnimationFrame(() => relayoutVisibleHalfThumbs());
  });
}

function scheduleLoadVisible() {
  loadEpoch += 1;
  const epoch = loadEpoch;
  window.clearTimeout(loadIdleTimer);
  loadIdleTimer = window.setTimeout(() => {
    if (epoch !== loadEpoch) return;
    markWindowLoaded();
  }, LOAD_IDLE_MS);
}

function loadVisibleNow() {
  loadEpoch += 1;
  window.clearTimeout(loadIdleTimer);
  markWindowLoaded();
}

function onGridScroll() {
  // Do not attach img src while scrolling — intermediate windows would queue
  // full-page decodes ahead of the final viewport.
  scheduleLoadVisible();
}

function onVisibleIndices() {
  scheduleLoadVisible();
}

async function scrollCurrent(behavior: ScrollBehavior = "auto") {
  const grid = gridRef.value;
  if (!grid) return;
  await grid.scrollToIndex(pageIndex.value, { align: "center", behavior });
  if (behavior !== "smooth") {
    await nextTick();
    const scroller = scrollHost();
    const node = scroller?.querySelector<HTMLElement>(
      `.thumb[data-index="${pageIndex.value}"]`,
    );
    node?.scrollIntoView({ block: "center", inline: "nearest" });
    grid.syncViewport();
  }
  loadVisibleNow();
}

function setup() {
  void nextTick(() => {
    requestAnimationFrame(() => {
      layoutGrid();
      scrollCurrent();
      loadVisibleNow();
    });
  });
}

onMounted(() => {
  void nextTick(() => {
    const scroller = scrollHost();
    if (scroller) {
      resizeObserver = new ResizeObserver(() => {
        onListResize();
      });
      resizeObserver.observe(scroller);
      const stage = scroller.parentElement;
      if (stage) resizeObserver.observe(stage);
    }
    layoutGrid();
    setup();
  });
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  resizeObserver = null;
  window.clearTimeout(gestureTimer);
  window.clearTimeout(resizeTimer);
  window.clearTimeout(loadIdleTimer);
  window.cancelAnimationFrame(restoreFrame);
});

watch(pageCount, setup);

watch(thumbSizeScrubbing, (active) => {
  if (active) lockScrubAnchor();
  else unlockScrubAnchor();
});

watch(
  () => settings.thumbSize,
  () => {
    if (!gestureAnchor) {
      holdGestureAnchor(captureAnchor());
    } else {
      holdGestureAnchor(gestureAnchor);
    }
    const anchor = gestureAnchor;
    void nextTick(() => {
      applySizeLayout(anchor);
    });
  },
  { flush: "pre" },
);

watch(
  () => [settings.thumbShowIndex, settings.thumbShowName] as const,
  () => {
    if (!thumbnailsOpen.value) return;
    const captured = captureAnchor();
    void nextTick(() => {
      applySizeLayout(captured);
    });
  },
);

watch(pageIndex, () => {
  if (!thumbnailsOpen.value) return;
  void nextTick(() => {
    scrollCurrent();
  });
});

watch(thumbLocateRequest, () => {
  if (!thumbnailsOpen.value) return;
  void nextTick(() => {
    void scrollCurrent("smooth");
  });
});

watch(
  () =>
    [
      splitDoublePages.value,
      settings.thumbSize,
      settings.thumbShowIndex,
      settings.thumbShowName,
      columns.value,
    ] as const,
  () => {
    if (!thumbnailsOpen.value) return;
    void nextTick(() => {
      requestAnimationFrame(() => relayoutVisibleHalfThumbs());
    });
  },
);
</script>

<template>
  <AppVirtualGrid
    ref="gridRef"
    class="thumbs"
    :item-count="pageCount"
    :column-count="columns"
    :item-width="thumbSize"
    :row-stride="rowStride"
    :gap-x="THUMB_GAP_X"
    :gap-y="THUMB_GAP_Y"
    :track-width="gridWidth || undefined"
    :overscan="3"
    @scroll="onGridScroll"
    @visible-indices="onVisibleIndices"
  >
    <template #default="{ index }">
      <button
        type="button"
        class="thumb"
        :class="{ on: pageIndex === index }"
        :data-index="index"
        :aria-current="pageIndex === index ? 'page' : undefined"
        @click="choose(index)"
      >
        <span v-if="settings.thumbShowIndex" class="thumb-num">{{ index + 1 }}</span>
        <span
          class="thumb-frame"
          :data-half="halfOf(index)"
          :style="{ background: settings.backgroundColor }"
        >
          <span v-if="loaded[index]" class="thumb-crop" :data-half="halfOf(index)">
            <img
              :ref="(el) => bindThumbImg(el, index)"
              class="thumb-img"
              :data-index="index"
              :src="imageSrc(index)"
              :alt="String(index + 1)"
              draggable="false"
              decoding="async"
              @load="onThumbImgLoad($event, index)"
            />
          </span>
        </span>
        <span
          v-if="settings.thumbShowName"
          class="thumb-name"
          :title="pageName(index)"
        >{{ pageName(index) }}</span>
      </button>
    </template>
  </AppVirtualGrid>
</template>

<style scoped>
/* Fallthrough class on AppVirtualGrid root — no :deep (that would require a descendant). */
.thumbs {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  padding: 20px 16px;
  background: var(--bg);
}

.thumb {
  box-sizing: border-box;
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  padding: 5px;
  margin: 0;
  border: 2px solid transparent;
  border-radius: 2px;
  background: transparent;
  color: #f0f0f0;
  cursor: pointer;
}

html.theme-light .thumb {
  color: #1a1a1a;
}

.thumb:hover,
.thumb.on {
  border-color: color-mix(in srgb, var(--accent) 55%, transparent);
  /* Keep label color; global `button.on` / `:hover` would otherwise paint --accent. */
  color: #f0f0f0;
}

.thumb.on {
  border-color: var(--accent);
}

html.theme-light .thumb:hover,
html.theme-light .thumb.on {
  color: #1a1a1a;
}

.thumb-frame {
  width: 100%;
  aspect-ratio: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  background: var(--img);
  /* box-shadow: 0 1px 4px rgba(0, 0, 0, 0.28); */
}

.thumb-crop {
  flex: 0 0 auto;
  max-width: 100%;
  max-height: 100%;
  overflow: hidden;
}

.thumb-crop[data-half="full"],
.thumb-crop:not([data-half]) {
  width: 100%;
  height: 100%;
}

.thumb-crop[data-half="left"],
.thumb-crop[data-half="right"] {
  height: 100%;
}

.thumb-img {
  display: block;
}

.thumb-crop[data-half="full"] .thumb-img,
.thumb-crop:not([data-half]) .thumb-img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}

.thumb-num,
.thumb-name {
  width: 100%;
  color: inherit;
  text-align: center;
}

.thumb-num {
  font-size: 12px;
  line-height: 1;
  opacity: 0.9;
}

.thumb-name {
  /* Match estimateRowStride (2 lines) so short names don't leave list trailing slack. */
  min-height: calc(1.3em * 2);
  font-size: 11px;
  line-height: 1.3;
  opacity: 0.82;
  overflow: hidden;
  display: -webkit-box;
  line-clamp: 2;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow-wrap: anywhere;
}
</style>
