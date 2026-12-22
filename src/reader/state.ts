import { ref } from "vue";
import type { Comic } from "./types";

export const comic = ref<Comic | null>(null);
export const pageIndex = ref(0);
export const scrollOffset = ref(0);
/** Logical page that `scrollOffset` was measured on. `-1` means the offset is unused. */
let scrollOffsetPage = -1;

function clampOffset(value: number | undefined): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

/** Record which page the current in-page scroll fraction belongs to. */
export function noteScrollOffsetPage(index: number) {
  scrollOffsetPage = index;
}

/** In-page scroll fraction, only when it still belongs to `index`. */
export function scrollOffsetForPage(index: number): number {
  if (scrollOffsetPage !== index) return 0;
  return clampOffset(scrollOffset.value);
}

/** Treat each source image as two half-pages; restored from the comic's history view. */
export const splitDoublePages = ref(false);
/** Show cover alone in double-page mode; restored from the comic's history view. */
export const isolateCover = ref(false);
