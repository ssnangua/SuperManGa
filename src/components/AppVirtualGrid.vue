<script setup lang="ts">
import {
  computed,
  nextTick,
  onBeforeUnmount,
  onMounted,
  ref,
  watch,
} from "vue";

const props = withDefaults(
  defineProps<{
    /** Total cell count. */
    itemCount: number;
    /** Columns in the grid (≥ 1). */
    columnCount: number;
    /** Cell width (px). */
    itemWidth: number;
    /** Distance from one row top to the next (includes vertical gap). */
    rowStride: number;
    /** Horizontal gap between cells (px). */
    gapX?: number;
    /**
     * Vertical gap already baked into `rowStride`. Subtracted from total height
     * so the last row does not leave an orphan trailing gap.
     */
    gapY?: number;
    /** Extra rows kept mounted beyond the viewport. */
    overscan?: number;
    /** Stable :key; defaults to index. */
    itemKey?: (index: number) => string | number;
    /** Centered grid track width; defaults to columns × itemWidth + gaps. */
    trackWidth?: number;
  }>(),
  { gapX: 0, gapY: 0, overscan: 3 },
);

const emit = defineEmits<{
  /** Visible indices including overscan (DOM window). */
  visibleIndices: [indices: number[]];
  scroll: [];
}>();

const scrollEl = ref<HTMLDivElement | null>(null);
const scrollTop = ref(0);
const viewportH = ref(0);
let scrollRaf = 0;
/** Cancel in-flight rAF smooth scroll (native smooth is unreliable in WebView). */
let cancelPendingSmoothScroll: (() => void) | null = null;

const cols = computed(() => Math.max(1, Math.floor(props.columnCount) || 1));
const stride = computed(() => Math.max(1, props.rowStride));
const width = computed(() => Math.max(1, props.itemWidth));

const rowCount = computed(() => {
  const n = props.itemCount;
  return n <= 0 ? 0 : Math.ceil(n / cols.value);
});

const totalHeight = computed(() => {
  const rows = rowCount.value;
  if (rows <= 0) return 0;
  // rowStride includes the inter-row gap; drop the trailing gap after the last row.
  return Math.max(0, rows * stride.value - Math.max(0, props.gapY));
});

const gridWidth = computed(() => {
  if (props.trackWidth != null && props.trackWidth > 0) return props.trackWidth;
  const c = cols.value;
  return c * width.value + Math.max(0, c - 1) * props.gapX;
});

const virtualWindow = computed(() => {
  const rows = rowCount.value;
  const rowH = stride.value;
  const top = scrollTop.value;
  const view = Math.max(1, viewportH.value);
  const os = props.overscan ?? 3;
  if (rows <= 0) {
    return { startRow: 0, endRow: 0, offsetY: 0, indices: [] as number[] };
  }
  const startRow = Math.max(0, Math.floor(top / rowH) - os);
  const endRow = Math.min(rows, Math.ceil((top + view) / rowH) + os);
  const c = cols.value;
  const n = props.itemCount;
  const indices: number[] = [];
  for (let row = startRow; row < endRow; row++) {
    const base = row * c;
    for (let col = 0; col < c; col++) {
      const i = base + col;
      if (i >= n) break;
      indices.push(i);
    }
  }
  return { startRow, endRow, offsetY: startRow * rowH, indices };
});

function resolveKey(index: number): string | number {
  return props.itemKey?.(index) ?? index;
}

function cellStyle(index: number) {
  const c = cols.value;
  const row = Math.floor(index / c);
  const col = index % c;
  return {
    width: `${width.value}px`,
    left: `${col * (width.value + props.gapX)}px`,
    top: `${row * stride.value - virtualWindow.value.offsetY}px`,
  };
}

function syncViewport() {
  const el = scrollEl.value;
  if (!el) return;
  scrollTop.value = el.scrollTop;
  viewportH.value = el.clientHeight;
}

function onScroll() {
  if (scrollRaf) return;
  scrollRaf = window.requestAnimationFrame(() => {
    scrollRaf = 0;
    syncViewport();
    emit("scroll");
  });
}

function tileCenterY(index: number): number {
  const c = cols.value;
  const row = Math.floor(Math.max(0, index) / c);
  return row * stride.value + stride.value / 2;
}

function applyScrollTop(el: HTMLElement, nextScrollTop: number) {
  el.scrollTop = nextScrollTop;
  syncViewport();
}

function animateScrollTop(el: HTMLElement, nextScrollTop: number): Promise<void> {
  if (Math.abs(nextScrollTop - el.scrollTop) < 0.5) {
    applyScrollTop(el, nextScrollTop);
    return Promise.resolve();
  }

  cancelPendingSmoothScroll?.();

  const reduceMotion =
    typeof window.matchMedia === "function"
    && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (reduceMotion) {
    applyScrollTop(el, nextScrollTop);
    cancelPendingSmoothScroll = null;
    return Promise.resolve();
  }

  const targetTop = nextScrollTop;
  const startTop = el.scrollTop;
  const dist = targetTop - startTop;
  const durationMs = Math.min(480, Math.max(160, Math.sqrt(Math.abs(dist)) * 14));

  return new Promise<void>((resolve) => {
    let cancelled = false;
    let rafId = 0;
    const t0 = performance.now();

    const finish = (root: HTMLElement) => {
      applyScrollTop(root, targetTop);
      cancelPendingSmoothScroll = null;
      resolve();
    };

    const tick = (now: number) => {
      if (cancelled) return;
      const root = scrollEl.value;
      if (!root) {
        cancelPendingSmoothScroll = null;
        resolve();
        return;
      }
      const t = Math.min(1, (now - t0) / durationMs);
      const eased = 1 - (1 - t) * (1 - t);
      applyScrollTop(root, startTop + dist * eased);
      if (t < 1 - 1e-6) rafId = requestAnimationFrame(tick);
      else finish(root);
    };

    cancelPendingSmoothScroll = () => {
      cancelled = true;
      cancelAnimationFrame(rafId);
      cancelPendingSmoothScroll = null;
      resolve();
    };

    rafId = requestAnimationFrame(tick);
  });
}

/**
 * Scroll so item `index` sits at the viewport center, optionally offset by
 * `fromCenter` (tile mid Y − view mid Y), matching thumbnail anchor restore.
 */
function scrollToIndex(
  index: number,
  options?: {
    align?: "center" | "auto";
    fromCenter?: number;
    /** Edge inset for align:"auto" (px); keeps the tile off the viewport rim. */
    padding?: number;
    behavior?: ScrollBehavior;
  },
): Promise<void> {
  const el = scrollEl.value;
  if (!el || props.itemCount <= 0) return Promise.resolve();
  const n = props.itemCount;
  const idx = Math.max(0, Math.min(Math.floor(index), n - 1));
  const align = options?.align ?? "center";
  const fromCenter = options?.fromCenter ?? 0;
  const behavior = options?.behavior ?? "auto";
  const padding = Math.max(0, options?.padding ?? 0);
  const viewH = Math.max(1, el.clientHeight || viewportH.value);
  const max = Math.max(0, totalHeight.value - viewH);
  let next: number;
  if (align === "center") {
    next = tileCenterY(idx) - viewH / 2 - fromCenter;
  } else {
    const top = Math.floor(idx / cols.value) * stride.value;
    const bottom = top + stride.value;
    const viewTop = el.scrollTop + padding;
    const viewBottom = el.scrollTop + viewH - padding;
    next = el.scrollTop;
    if (top < viewTop) next = top - padding;
    else if (bottom > viewBottom) next = bottom - (viewH - padding);
  }
  next = Math.min(max, Math.max(0, next));
  if (behavior === "smooth") return animateScrollTop(el, next);
  cancelPendingSmoothScroll?.();
  applyScrollTop(el, next);
  return Promise.resolve();
}

function getVisibleIndices(): number[] {
  return virtualWindow.value.indices.slice();
}

/** Indices in a tighter band than DOM overscan (for decode / network). */
function getLoadIndices(loadOverscan = 1): number[] {
  const rows = rowCount.value;
  const rowH = stride.value;
  const top = scrollTop.value;
  const view = Math.max(1, viewportH.value);
  if (rows <= 0) return [];
  const os = Math.max(0, loadOverscan);
  const startRow = Math.max(0, Math.floor(top / rowH) - os);
  const endRow = Math.min(rows, Math.ceil((top + view) / rowH) + os);
  const c = cols.value;
  const n = props.itemCount;
  const indices: number[] = [];
  for (let row = startRow; row < endRow; row++) {
    const base = row * c;
    for (let col = 0; col < c; col++) {
      const i = base + col;
      if (i >= n) break;
      indices.push(i);
    }
  }
  return indices;
}

watch(
  () => virtualWindow.value.indices,
  (indices) => {
    emit("visibleIndices", indices.slice());
  },
  { immediate: true },
);

watch(
  () =>
    [
      props.itemCount,
      props.columnCount,
      props.itemWidth,
      props.rowStride,
      props.gapX,
      props.gapY,
      props.trackWidth,
    ] as const,
  () => {
    void nextTick(() => syncViewport());
  },
);

onMounted(() => {
  syncViewport();
});

onBeforeUnmount(() => {
  cancelPendingSmoothScroll?.();
  if (scrollRaf) window.cancelAnimationFrame(scrollRaf);
});

defineExpose({
  scrollEl,
  syncViewport,
  scrollToIndex,
  tileCenterY,
  getVisibleIndices,
  getLoadIndices,
  totalHeight,
});
</script>

<template>
  <div ref="scrollEl" class="app-virtual-grid-scroll" @scroll="onScroll">
    <div
      class="app-virtual-grid-spacer"
      :style="{
        height: `${totalHeight}px`,
        width: `${gridWidth}px`,
      }"
    >
      <div
        class="app-virtual-grid-run"
        :style="{ transform: `translateY(${virtualWindow.offsetY}px)` }"
      >
        <div
          v-for="index in virtualWindow.indices"
          :key="resolveKey(index)"
          class="app-virtual-grid-cell"
          :data-index="index"
          :style="cellStyle(index)"
        >
          <slot :index="index" />
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.app-virtual-grid-scroll {
  overflow: auto;
  overflow-anchor: none;
  overscroll-behavior: contain;
  min-width: 0;
  min-height: 0;
}

.app-virtual-grid-spacer {
  position: relative;
  margin-inline: auto;
}

.app-virtual-grid-run {
  position: absolute;
  left: 0;
  top: 0;
  right: 0;
}

.app-virtual-grid-cell {
  position: absolute;
  box-sizing: border-box;
}
</style>
