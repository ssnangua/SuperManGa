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

const props = withDefaults(
  defineProps<{
    itemCount: number;
    thumbSize: number;
    showIndex?: boolean;
    showName?: boolean;
    /** Highlighted tile; omit or pass a negative value for none. */
    currentIndex?: number;
    backgroundColor?: string;
    imageSrc: (index: number) => string;
    pageName?: (index: number) => string;
    pageHalf?: (index: number) => PageHalf;
    /** True while the thumbnail-size slider is being scrubbed. */
    scrubbing?: boolean;
    /**
     * Count the pre-scrollbar width so a long list cannot lock a later
     * sibling listing into fewer columns.
     */
    compensateGutter?: boolean;
  }>(),
  {
    showIndex: false,
    showName: true,
    currentIndex: -1,
    backgroundColor: "",
    pageName: (_index: number) => "",
    pageHalf: (_index: number): PageHalf => "full",
    scrubbing: false,
    compensateGutter: false,
  },
);

const emit = defineEmits<{
  choose: [index: number];
}>();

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

const size = computed(() => Math.max(1, props.thumbSize));

/** Fixed row stride so scroll math / virtual window stay stable. */
function estimateRowStride(thumb: number, showIndex: boolean, showName: boolean) {
  const inner = Math.max(1, thumb - 2 * THUMB_PAD - 2 * THUMB_BORDER);
  let h = 2 * THUMB_PAD + 2 * THUMB_BORDER + inner;
  if (showIndex) h += THUMB_INNER_GAP + 12;
  if (showName) h += THUMB_INNER_GAP + Math.ceil(11 * 1.3 * 2);
  return h + THUMB_GAP_Y;
}

const rowStride = computed(() =>
  estimateRowStride(size.value, props.showIndex, props.showName),
);

function scrollHost(): HTMLElement | null {
  return gridRef.value?.scrollEl ?? null;
}

function measureColumns(scroller: HTMLElement, thumb: number) {
  const styles = getComputedStyle(scroller);
  const pad =
    (Number.parseFloat(styles.paddingLeft) || 0)
    + (Number.parseFloat(styles.paddingRight) || 0);
  const gutter = props.compensateGutter
    ? Math.max(0, scroller.offsetWidth - scroller.clientWidth)
    : 0;
  const available = Math.max(0, scroller.clientWidth - pad + gutter);
  const cols = Math.max(1, Math.floor((available + THUMB_GAP_X) / (thumb + THUMB_GAP_X)));
  const width = Math.min(
    available,
    cols * thumb + Math.max(0, cols - 1) * THUMB_GAP_X,
  );
  return { columns: cols, width };
}

function layoutGrid() {
  const scroller = scrollHost();
  if (!scroller) return columns.value;
  const measured = measureColumns(scroller, size.value);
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
  if (props.scrubbing) {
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
      if (!props.scrubbing) gestureAnchor = null;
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
      && measureColumns(scroller, size.value).columns !== columns.value
    ) {
      onListResize();
      return;
    }
    loadVisibleNow();
  });
}

function halfAt(index: number): PageHalf {
  return props.pageHalf(index);
}

function nameAt(index: number): string {
  return props.pageName(index);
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
  applyHalfThumbLayout(ev.target as HTMLImageElement, halfAt(index));
}

function bindThumbImg(el: unknown, index: number) {
  if (!(el instanceof HTMLImageElement)) return;
  if (el.complete && el.naturalWidth > 0) {
    applyHalfThumbLayout(el, halfAt(index));
  }
}

function relayoutVisibleHalfThumbs() {
  const root = gridRef.value?.scrollEl;
  if (!root) return;
  for (const img of root.querySelectorAll<HTMLImageElement>("img.thumb-img")) {
    const index = Number(img.dataset.index);
    if (!Number.isInteger(index) || index < 0) continue;
    applyHalfThumbLayout(img, halfAt(index));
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

function clearLoaded() {
  for (const key of Object.keys(loaded)) delete loaded[Number(key)];
}

async function scrollToIndex(
  index: number,
  options?: {
    align?: "center" | "auto";
    behavior?: ScrollBehavior;
    padding?: number;
  },
) {
  const grid = gridRef.value;
  if (!grid || index < 0) return;
  const align = options?.align ?? "center";
  const behavior = options?.behavior ?? "auto";
  await grid.scrollToIndex(index, {
    align,
    behavior,
    padding: options?.padding,
  });
  if (behavior !== "smooth" && align === "center") {
    await nextTick();
    const scroller = scrollHost();
    const node = scroller?.querySelector<HTMLElement>(
      `.thumb[data-index="${index}"]`,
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

watch(
  () => props.itemCount,
  () => {
    clearLoaded();
    setup();
  },
);

watch(
  () => props.scrubbing,
  (active) => {
    if (active) lockScrubAnchor();
    else unlockScrubAnchor();
  },
);

watch(
  () => props.thumbSize,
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
  () => [props.showIndex, props.showName] as const,
  () => {
    const captured = captureAnchor();
    void nextTick(() => {
      applySizeLayout(captured);
    });
  },
);

watch(
  () =>
    [
      props.thumbSize,
      props.showIndex,
      props.showName,
      columns.value,
      props.itemCount,
    ] as const,
  () => {
    void nextTick(() => {
      requestAnimationFrame(() => relayoutVisibleHalfThumbs());
    });
  },
);

defineExpose({
  get scrollEl() {
    return gridRef.value?.scrollEl ?? null;
  },
  layoutGrid,
  loadVisibleNow,
  scrollToIndex,
});
</script>

<template>
  <AppVirtualGrid
    ref="gridRef"
    class="app-page-thumb-grid"
    :item-count="itemCount"
    :column-count="columns"
    :item-width="size"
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
        :class="{ on: currentIndex === index }"
        :data-index="index"
        :aria-current="currentIndex === index ? 'page' : undefined"
        @click="emit('choose', index)"
      >
        <span v-if="showIndex" class="thumb-num">{{ index + 1 }}</span>
        <span
          class="thumb-frame"
          :data-half="halfAt(index)"
          :style="backgroundColor ? { background: backgroundColor } : undefined"
        >
          <span v-if="loaded[index]" class="thumb-crop" :data-half="halfAt(index)">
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
          v-if="showName"
          class="thumb-name"
          :title="nameAt(index)"
        >{{ nameAt(index) }}</span>
      </button>
    </template>
  </AppVirtualGrid>
</template>

<style scoped>
/* Fallthrough class on AppVirtualGrid root — no :deep (that would require a descendant). */
.app-page-thumb-grid {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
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
