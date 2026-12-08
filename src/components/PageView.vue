<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { bindStagePointer, scrollStageOrigin } from "../lib/stagePointer";
import {
  bindPageStage,
  displayedZoom,
  getPageRotation,
  getPageSpin,
  isPageSpinSnap,
  halfOf,
  imageSrc,
  logicalToPhysical,
  ocrEnabled,
  altDown,
  ocrRegionsForLogical,
  pageIndex,
  pageSpins,
  pausePlayClock,
  resetPlayClock,
  resumePlayClock,
  rotatedSize,
  rotateGuide,
  rotationSwapped,
  screenScale,
  settings,
  type FitMode,
} from "../reader";
import { spreadIndexes, type ReadingMode } from "../lib/spread";
import MagnifierLoupe from "./MagnifierLoupe.vue";
import OcrOverlay from "./OcrOverlay.vue";
import OverlayScrollbar from "./OverlayScrollbar.vue";
import PageMedia from "./PageMedia.vue";

const props = defineProps<{
  count: number;
  index: number;
  mode: ReadingMode;
  direction: "ltr" | "rtl";
  fit: FitMode;
  fixedWidth: number;
  originalScale: number;
  isolateCover: boolean;
  sizes: { width: number; height: number }[];
}>();
const emit = defineEmits<{ "update:index": [index: number] }>();

const stage = ref<HTMLElement | null>(null);
const measured = ref<Record<number, { width: number; height: number }>>({});
const ready = ref<Record<number, boolean>>({});
const viewport = ref({ width: 0, height: 0 });
/** Spread index currently painted; lags until the target pages are ready (keeps old image on jumps). */
const paintedIndex = ref(props.index);
let unbindPointer: (() => void) | null = null;
let observer: ResizeObserver | null = null;

function measureViewport() {
  const root = stage.value;
  if (!root) return;
  const width = root.clientWidth;
  const height = root.clientHeight;
  if (viewport.value.width === width && viewport.value.height === height) return;
  viewport.value = { width, height };
}

function spreadOf(index: number) {
  return spreadIndexes(index, props.count, props.mode, props.isolateCover);
}

/** Prefetch counterpart in the next/prev spread (double) or immediate neighbor (single). */
function prefetchTarget(
  page: number,
  forward: boolean,
): { index: number; logical: number; src: string } | undefined {
  if (props.count <= 0) return undefined;
  let target: number | undefined;
  if (props.mode !== "double") {
    const next = forward ? page + 1 : page - 1;
    if (next < 0 || next >= props.count) return undefined;
    target = next;
  } else {
    const current = spreadOf(page);
    if (!current.length) return undefined;
    const first = current[0]!;
    const last = current[current.length - 1]!;
    const neighborIndex = forward ? last + 1 : first - 1;
    if (neighborIndex < 0 || neighborIndex >= props.count) return undefined;
    const neighbor = spreadOf(neighborIndex);
    if (!neighbor.length) return undefined;
    const offset = Math.max(0, page - first);
    target = neighbor[Math.min(offset, neighbor.length - 1)];
  }
  if (target == null) return undefined;
  return {
    index: logicalToPhysical(target),
    logical: target,
    src: imageSrc(target),
  };
}

/** Layout (--w/--h) size for a page as it would appear in its own spread. */
function layoutSizeInOwnSpread(page: number) {
  const spread = spreadOf(page);
  if (!settings.spreadEqualHeight || spread.length < 2) return sizeOf(page);
  const equalized = equalizePairHeights(spread.map(sizeOf));
  const index = spread.indexOf(page);
  return equalized[Math.max(0, index)] ?? sizeOf(page);
}

/** Spread page boxes used for fit math when `page` is visible in its own spread. */
function spreadLayoutPages(page: number) {
  const spread = spreadOf(page);
  if (props.mode === "double" && spread.length === 1) {
    const size = sizeOf(spread[0]!);
    return [size, size];
  }
  if (!settings.spreadEqualHeight || spread.length < 2) return spread.map(sizeOf);
  return equalizePairHeights(spread.map(sizeOf));
}

/**
 * Device-pixel paint size the neighbor slot will request (matches PageMedia.paintSize).
 * Natural size comes from sizes/measured; display pixels follow the same fit CSS as the stage.
 */
function predictDevicePaint(page: number): { width: number; height: number } | undefined {
  const layout = layoutSizeInOwnSpread(page);
  if (layout.width < 2 || layout.height < 2) return undefined;

  const dpr = Math.max(0.01, window.devicePixelRatio || 1);
  const screen = Math.max(0.01, screenScale.value);
  const pages = spreadLayoutPages(page);
  const sumW = pages.reduce((sum, entry) => sum + entry.width, 0) || 1;
  const maxH = pages.reduce((max, entry) => Math.max(max, entry.height), 0) || 1;
  const gap = pages.length > 1 ? Math.max(0, settings.spreadGap) : 0;
  const fit = layoutFit.value;

  let cssW = 0;
  let cssH = 0;
  if (fit === "original") {
    cssW = layout.width / screen;
    cssH = layout.height / screen;
  } else if (fit === "original-scale") {
    const scale = Math.max(0.01, props.originalScale);
    cssW = (layout.width * scale) / screen;
    cssH = (layout.height * scale) / screen;
  } else if (fit === "fixed-width") {
    cssW = (Math.max(1, props.fixedWidth) / screen) * (layout.width / sumW);
    cssH = cssW * (layout.height / Math.max(1, layout.width));
  } else {
    const vpW = viewport.value.width;
    const vpH = viewport.value.height;
    if (vpW < 1 || vpH < 1) return undefined;
    if (fit === "width") {
      cssW = (vpW - gap) * (layout.width / sumW);
      cssH = cssW * (layout.height / Math.max(1, layout.width));
    } else if (fit === "height") {
      cssH = vpH * (layout.height / maxH);
      cssW = cssH * (layout.width / Math.max(1, layout.height));
    } else {
      const height = Math.min(
        vpH * (layout.height / maxH),
        ((vpW - gap) * layout.height) / sumW,
      );
      cssH = height;
      cssW = height * (layout.width / Math.max(1, layout.height));
    }
  }

  if (cssW < 1 || cssH < 1) return undefined;
  const splitX = halfOf(page) === "full" ? 1 : 2;
  return {
    width: Math.max(1, Math.floor(cssW * dpr)) * splitX,
    height: Math.max(1, Math.floor(cssH * dpr)),
  };
}

function pagesReady(pages: number[]) {
  return pages.length > 0 && pages.every((index) => ready.value[index]);
}

const paintedSpread = computed(() => spreadOf(paintedIndex.value));
const targetSpread = computed(() => spreadOf(props.index));

const visibleSet = computed(() => new Set(paintedSpread.value));

/** Keep current ± neighbor spreads mounted so adjacent turns reuse live PageMedia. */
const mountPages = computed(() => {
  const indexes = new Set<number>();
  const addSpread = (index: number) => {
    for (const page of spreadOf(index)) indexes.add(page);
  };
  for (const index of [paintedIndex.value, props.index]) {
    const pages = spreadOf(index);
    if (!pages.length) continue;
    addSpread(index);
    const first = pages[0]!;
    const last = pages[pages.length - 1]!;
    if (first > 0) addSpread(first - 1);
    if (last + 1 < props.count) addSpread(last + 1);
  }
  return [...indexes].sort((a, b) => a - b);
});

/** Double-page with only one real image (cover alone / trailing odd page) keeps a blank mate. */
const needsPlaceholder = computed(
  () => props.mode === "double" && paintedSpread.value.length === 1,
);

const isPair = computed(
  () => paintedSpread.value.length > 1 || needsPlaceholder.value,
);

const displayOrder = computed(() => {
  const pages = paintedSpread.value;
  if (props.direction === "rtl" && pages.length > 1) return pages.slice().reverse();
  return pages;
});

type PrefetchNeighbor = {
  index: number;
  logical: number;
  src: string;
  /** Device-pixel canvas size for enhance prefetch (exactSize). */
  paint?: { width: number; height: number };
};

type LayoutSlot =
  | {
      kind: "page";
      page: number;
      /** Off-layout neighbor kept mounted so adjacent turns reuse the same PageMedia. */
      warm?: boolean;
      prefetchNext?: PrefetchNeighbor;
      prefetchPrev?: PrefetchNeighbor;
    }
  | { kind: "placeholder"; width: number; height: number };

function pageSlot(page: number, warm = false): LayoutSlot {
  const next = warm ? undefined : prefetchTarget(page, true);
  const prev = warm ? undefined : prefetchTarget(page, false);
  return {
    kind: "page",
    page,
    warm,
    prefetchNext: next
      ? { ...next, paint: predictDevicePaint(next.logical) }
      : undefined,
    prefetchPrev: prev
      ? { ...prev, paint: predictDevicePaint(prev.logical) }
      : undefined,
  };
}

/** Visible spread (+ blank mate) first, then warm neighbors — same parent so Vue reuses PageMedia by page key. */
const layoutSlots = computed((): LayoutSlot[] => {
  // Neighbor paint sizes depend on these even when page identity does not change.
  void viewport.value;
  void layoutFit.value;
  void props.originalScale;
  void props.fixedWidth;
  void screenScale.value;
  void settings.spreadGap;
  void settings.spreadEqualHeight;
  void pageSpins;

  const pages = paintedSpread.value;
  let visible: LayoutSlot[];
  if (!needsPlaceholder.value) {
    visible = displayOrder.value.map((page) => pageSlot(page));
  } else {
    const page = pages[0]!;
    const size = sizeOf(page);
    const image = pageSlot(page);
    const blank: LayoutSlot = { kind: "placeholder", width: size.width, height: size.height };
    // 左开(ltr): image | blank ；右开(rtl): blank | image
    visible = props.direction === "rtl" ? [blank, image] : [image, blank];
  }
  const visiblePages = new Set(displayOrder.value);
  const warm = mountPages.value
    .filter((page) => !visiblePages.has(page))
    .map((page) => pageSlot(page, true));
  return [...visible, ...warm];
});

function exactSize(index: number) {
  const page = props.sizes[index];
  if (page && page.width > 0 && page.height > 0) return { width: page.width, height: page.height };
  return measured.value[index] ?? null;
}

/** Prefer real page metrics; fall back to a nearby page so the slot aspect is close before decode. */
function naturalSizeOf(index: number) {
  const exact = exactSize(index);
  if (exact) return exact;
  for (let distance = 1; distance < props.count; distance += 1) {
    for (const near of [index - distance, index + distance]) {
      if (near < 0 || near >= props.count) continue;
      const size = exactSize(near);
      if (size) return size;
    }
  }
  return { width: 2, height: 3 };
}

function sizeOf(index: number) {
  const natural = naturalSizeOf(index);
  return rotatedSize(natural.width, natural.height, getPageRotation(index));
}

/** Scale pages to share the taller height while keeping each aspect ratio. */
function equalizePairHeights(
  pages: { width: number; height: number }[],
): { width: number; height: number }[] {
  if (!settings.spreadEqualHeight || pages.length < 2) return pages;
  const maxH = pages.reduce((max, page) => Math.max(max, page.height), 0);
  if (maxH <= 0) return pages;
  return pages.map((page) => {
    const height = Math.max(1, page.height);
    if (height === maxH) return page;
    return { width: (page.width * maxH) / height, height: maxH };
  });
}

function waitForExactSize(index: number) {
  return !exactSize(index);
}

function layoutSizes() {
  const pages = paintedSpread.value.map((index) => sizeOf(index));
  if (needsPlaceholder.value && pages[0]) return [pages[0], pages[0]];
  return equalizePairHeights(pages);
}

/** Slot CSS vars for a visible page; warm neighbors keep natural size. */
function slotLayoutSize(page: number) {
  if (!settings.spreadEqualHeight || paintedSpread.value.length < 2) {
    return sizeOf(page);
  }
  const index = paintedSpread.value.indexOf(page);
  if (index < 0) return sizeOf(page);
  return equalizePairHeights(paintedSpread.value.map(sizeOf))[index]!;
}

const frame = computed(() => {
  void pageSpins;
  const pages = layoutSizes();
  const sumW = pages.reduce((sum, page) => sum + page.width, 0) || 1;
  const maxH = pages.reduce((max, page) => Math.max(max, page.height), 0) || 1;
  const gap = pages.length > 1 ? Math.max(0, settings.spreadGap) : 0;
  return {
    "--spread": String(Math.max(1, pages.length)),
    "--sum-w": String(sumW),
    "--max-h": String(maxH),
    "--gaps": `${gap}px`,
    "--spread-gap": `${gap}px`,
    "--fixed-w": String(Math.max(1, props.fixedWidth)),
    "--scale": String(Math.max(0.01, props.originalScale)),
    "--dpr": String(Math.max(0.01, screenScale.value)),
  };
});

const stagePadStyle = computed(() => ({
  "--stage-pad-x": `${Math.max(0, settings.stagePadX)}px`,
  "--stage-pad-y": `${Math.max(0, settings.stagePadY)}px`,
}));

const revealed = computed(
  () => paintedSpread.value.length < 2 || paintedSpread.value.every((index) => ready.value[index]),
);

const layoutFit = computed(() => {
  void pageSpins;
  if (props.fit === "window") return "page";
  if (props.fit === "original") return "original";
  if (props.fit === "fixedWidth") return "fixed-width";
  if (props.fit === "originalScale") return "original-scale";
  const { width, height } = viewport.value;
  const pages = layoutSizes();
  const sumW = pages.reduce((sum, page) => sum + page.width, 0);
  const maxH = pages.reduce((max, page) => Math.max(max, page.height), 0);
  if (width <= 0 || height <= 0 || sumW <= 0 || maxH <= 0) return "page";
  const verticalOverflow = width * maxH / sumW - height;
  const horizontalOverflow = height * sumW / maxH - width;
  if (verticalOverflow >= horizontalOverflow) {
    const still = width * maxH / sumW - height;
    return still > 1 ? "width" : "page";
  }
  const still = height * sumW / maxH - width;
  return still > 1 ? "height" : "page";
});

function zoomSlots(): { width: number; height: number }[] | null {
  const indexes = spreadOf(props.index);
  const sizes = indexes.map((index) => {
    const natural = exactSize(index);
    if (!natural) return null;
    return rotatedSize(natural.width, natural.height, getPageRotation(index));
  });
  if (sizes.some((size) => !size)) return null;
  const known = sizes as { width: number; height: number }[];
  if (props.mode === "double" && known.length === 1) return [known[0]!, known[0]!];
  return equalizePairHeights(known);
}

/** Displayed scale of the current page. 100 means one image pixel per device pixel. */
const pageZoomPercent = computed(() => {
  void pageSpins;
  void measured.value;
  if (props.fit === "original") return 100;
  if (props.fit === "originalScale") return Math.round(Math.max(0.01, props.originalScale) * 100);
  const slots = zoomSlots();
  if (!slots?.length) return null;
  const sumW = slots.reduce((sum, page) => sum + page.width, 0);
  const maxH = slots.reduce((max, page) => Math.max(max, page.height), 0);
  if (sumW <= 0 || maxH <= 0) return null;
  if (props.fit === "fixedWidth") return Math.round((Math.max(1, props.fixedWidth) / sumW) * 100);
  const box = viewport.value;
  if (box.width <= 0 || box.height <= 0) return null;
  const gap = slots.length > 1 ? Math.max(0, settings.spreadGap) : 0;
  const dpr = Math.max(0.01, screenScale.value);
  const scaleW = ((box.width - gap) * dpr) / sumW;
  const scaleH = (box.height * dpr) / maxH;
  const fit = props.fit === "auto" ? layoutFit.value : "page";
  if (fit === "height") return Math.round(scaleH * 100);
  if (fit === "width") return Math.round(scaleW * 100);
  return Math.round(Math.min(scaleW, scaleH) * 100);
});

watch(pageZoomPercent, (value) => {
  displayedZoom.value = value;
}, { immediate: true });

/** Cached images can be complete before the load listener runs. */
function harvestLoadedSizes() {
  const root = stage.value;
  if (!root) return;
  for (const image of root.querySelectorAll<HTMLImageElement>("img.page-bitmap.base")) {
    if (!image.naturalWidth || !image.naturalHeight) continue;
    const index = Number(image.dataset.index);
    if (!Number.isInteger(index) || exactSize(index)) continue;
    const half = halfOf(index);
    const leftW = Math.floor(image.naturalWidth / 2);
    const width = half === "full" ? image.naturalWidth : half === "left" ? leftW : image.naturalWidth - leftW;
    settle(index, { width, height: image.naturalHeight });
  }
}

function settle(index: number, size?: { width: number; height: number }) {
  if (size && size.width > 0) {
    const page = props.sizes[index];
    const previous = measured.value[index];
    if (!(page && page.width > 0 && page.height > 0) && (!previous || previous.width !== size.width || previous.height !== size.height)) {
      measured.value = {
        ...measured.value,
        [index]: { width: size.width, height: size.height },
      };
    }
  }
  if (ready.value[index]) return;
  ready.value = { ...ready.value, [index]: true };
}

function onMediaLoad(payload: { index: number; width: number; height: number }) {
  settle(payload.index, payload);
}

function onMediaError(payload: { index: number }) {
  settle(payload.index);
}

function commitPainted(index: number) {
  if (paintedIndex.value === index) return;
  paintedIndex.value = index;
}

function tryCommitTarget() {
  if (paintedIndex.value === props.index) return;
  if (pagesReady(targetSpread.value)) commitPainted(props.index);
}

watch(
  () => [props.index, props.mode, props.isolateCover, props.count] as const,
  ([nextIndex], previous) => {
    // Same reading layout: hold the old spread until the target is decoded so jumps
    // (e.g. 50→100) don't flash the dark placeholder like sequential turns already avoid.
    if (
      previous
      && previous[1] === props.mode
      && previous[2] === props.isolateCover
      && previous[3] === props.count
      && !pagesReady(spreadOf(nextIndex))
    ) {
      return;
    }
    commitPainted(nextIndex);
  },
);

watch(mountPages, (pages) => {
  const keep = new Set(pages);
  const next = { ...ready.value };
  let changed = false;
  for (const key of Object.keys(next)) {
    const index = Number(key);
    if (!keep.has(index)) {
      delete next[index];
      changed = true;
    }
  }
  if (changed) ready.value = next;
});

watch([ready, () => props.index], () => {
  tryCommitTarget();
});

async function resetScrollOrigin() {
  await nextTick();
  const root = stage.value;
  if (!root) return;
  scrollStageOrigin(root, props.direction === "rtl");
}

watch(() => [paintedIndex.value, props.direction] as const, () => {
  void resetScrollOrigin();
});

watch(revealed, (ok) => {
  if (ok) void resetScrollOrigin();
});

watch(
  () => [settings.stagePadX, settings.stagePadY] as const,
  () => measureViewport(),
);

onMounted(() => {
  if (stage.value) {
    bindPageStage(stage.value);
    unbindPointer = bindStagePointer(
      stage.value,
      (forward) => {
        const step = Math.max(1, targetSpread.value.length);
        emit("update:index", props.index + (forward ? step : -step));
      },
      () => props.direction === "rtl",
      () => settings.smoothScroll,
      (active) => {
        if (active) pausePlayClock();
        else resumePlayClock();
      },
    );
    stage.value.addEventListener("wheel", resetPlayClock, { passive: true });
    measureViewport();
    observer = new ResizeObserver(() => {
      measureViewport();
      harvestLoadedSizes();
    });
    observer.observe(stage.value);
    stage.value.addEventListener("load", harvestLoadedSizes, true);
    void nextTick(() => {
      harvestLoadedSizes();
      requestAnimationFrame(() => harvestLoadedSizes());
    });
    void resetScrollOrigin();
  }
});

onBeforeUnmount(() => {
  stage.value?.removeEventListener("wheel", resetPlayClock);
  stage.value?.removeEventListener("load", harvestLoadedSizes, true);
  bindPageStage(null);
  unbindPointer?.();
  observer?.disconnect();
});
</script>

<template>
  <div class="overlay-scroll-host" :style="stagePadStyle">
  <div class="stage-frame">
  <div
    ref="stage"
    class="page-stage"
    :class="[`fit-${layoutFit}`, { pair: isPair }]"
    :style="frame"
  >
    <div
      class="spread"
      :class="{ [`spread-${settings.spreadAlign}`]: isPair && !settings.spreadEqualHeight }"
    >
      <template v-for="(slot, slotIndex) in layoutSlots" :key="slot.kind === 'page' ? slot.page : `blank-${slotIndex}`">
        <div
          v-if="slot.kind === 'placeholder'"
          class="slot placeholder"
          aria-hidden="true"
          :style="{ '--w': slot.width, '--h': slot.height }"
        />
        <div
          v-else
          class="slot"
          :class="{
            warm: !!slot.warm,
            loading: !slot.warm && visibleSet.has(slot.page) && !ready[slot.page],
            'rotate-guide': !slot.warm && !!rotateGuide && slot.page === pageIndex,
          }"
          :style="{ '--w': slotLayoutSize(slot.page).width, '--h': slotLayoutSize(slot.page).height }"
        >
          <div
            class="page-rotate"
            :class="{
              swapped: rotationSwapped(getPageRotation(slot.page)),
              'spin-snap': isPageSpinSnap(slot.page),
            }"
            :style="{ '--spin': `${getPageSpin(slot.page)}deg` }"
          >
            <PageMedia
              :src="imageSrc(slot.page)"
              :index="slot.page"
              :physical-index="logicalToPhysical(slot.page)"
              :half="halfOf(slot.page)"
              :profile="settings.renderProfile"
              :alt="String(slot.page + 1)"
              object-fit="fill"
              :prefetch-next-src="slot.prefetchNext?.src"
              :prefetch-prev-src="slot.prefetchPrev?.src"
              :prefetch-next-index="slot.prefetchNext?.index"
              :prefetch-prev-index="slot.prefetchPrev?.index"
              :prefetch-next-paint="slot.prefetchNext?.paint"
              :prefetch-prev-paint="slot.prefetchPrev?.paint"
              :active="!slot.warm"
              :pending="
                !slot.warm
                  && visibleSet.has(slot.page)
                  && ((paintedSpread.length > 1 && !revealed) || (!ready[slot.page] && waitForExactSize(slot.page)))
              "
              @load="onMediaLoad"
              @error="onMediaError"
            >
              <OcrOverlay
                v-if="ocrEnabled && !slot.warm"
                :regions="ocrRegionsForLogical(slot.page)"
                :show-bounds="altDown"
              />
            </PageMedia>
          </div>
        </div>
      </template>
    </div>
  </div>
  </div>
  <MagnifierLoupe />
  <OverlayScrollbar :target="stage" />
  </div>
</template>

<style>
/* Unscoped: also styles ScrollView strips (.scroll-view ...) for shared loading/rotate. */
.page-stage .slot.rotate-guide .page-media,
.page-stage .slot.rotate-guide img,
.page-stage .slot.rotate-guide .page-bitmap,
.scroll-view .strip.rotate-guide .page-media,
.scroll-view .strip.rotate-guide img,
.scroll-view .strip.rotate-guide .page-bitmap {
  outline: 1px solid var(--accent);
  outline-offset: -1px;
}

.page-stage .slot.loading,
.page-stage .slot.loading img,
.page-stage .slot.loading .page-media,
.scroll-view .strip.loading {
  background-color: var(--img);
  background-image: linear-gradient(
    90deg,
    var(--img) 0%,
    var(--img-flow) 45%,
    var(--img) 90%
  );
  background-size: 200% 100%;
  animation: img-flow 1.2s linear infinite;
}

.page-stage {
  position: relative;
  flex: 1 1 0;
  display: flex;
  align-items: safe center;
  justify-content: safe center;
  container-type: size;
}

.page-stage .spread {
  display: flex;
  flex: 0 0 auto;
  flex-direction: row;
  align-items: center;
  justify-content: center;
  gap: var(--spread-gap, 0px);
  min-width: 0;
  min-height: 0;
}

.page-stage .spread.spread-top {
  align-items: flex-start;
}

.page-stage .spread.spread-center {
  align-items: center;
}

.page-stage .spread.spread-bottom {
  align-items: flex-end;
}

.page-stage.fit-width .spread {
  width: 100%;
}

.page-stage.fit-height .spread {
  height: 100%;
}

.page-stage .slot {
  position: relative;
  flex: 0 0 auto;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  container-type: size;
}

.page-stage .slot img,
.page-stage .slot .page-media,
.page-stage .slot .page-bitmap {
  width: 100%;
  height: 100%;
  max-width: none;
  max-height: none;
  object-fit: fill;
}

.page-stage .slot img.pending,
.page-stage .slot .page-media.pending {
  visibility: hidden;
}

.page-stage.fit-width {
  overflow-x: hidden;
  overflow-y: auto;
}
.page-stage.fit-height {
  overflow-x: auto;
  overflow-y: hidden;
}
.page-stage.fit-page {
  overflow: hidden;
}

.page-stage.fit-width .slot {
  width: calc((100% - var(--gaps)) * var(--w) / var(--sum-w));
  aspect-ratio: var(--w) / var(--h);
}

.page-stage.fit-height .slot {
  height: calc(100% * var(--h) / var(--max-h));
  aspect-ratio: var(--w) / var(--h);
}

.page-stage.fit-page .slot {
  width: auto;
  height: min(
    calc(100cqh * var(--h) / var(--max-h)),
    calc((100cqw - var(--gaps)) * var(--h) / var(--sum-w))
  );
  aspect-ratio: var(--w) / var(--h);
}

.page-stage.fit-original .slot {
  width: calc(var(--w) / var(--dpr, 1) * 1px);
  height: calc(var(--h) / var(--dpr, 1) * 1px);
}

.page-stage.fit-fixed-width .slot {
  width: calc(var(--fixed-w) / var(--dpr, 1) * 1px * var(--w) / var(--sum-w));
  aspect-ratio: var(--w) / var(--h);
}

.page-stage.fit-original-scale .slot {
  width: calc(var(--w) * var(--scale) / var(--dpr, 1) * 1px);
  height: calc(var(--h) * var(--scale) / var(--dpr, 1) * 1px);
}

/* Keep neighbor pages mounted off-layout so adjacent turns reuse decoded media. */
.page-stage .slot.warm {
  position: absolute;
  left: 0;
  top: 0;
  width: 2px;
  height: 2px;
  aspect-ratio: auto;
  overflow: hidden;
  opacity: 0;
  pointer-events: none;
  z-index: -1;
}
</style>
