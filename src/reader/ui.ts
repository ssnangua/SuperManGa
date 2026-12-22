import { computed, reactive, ref, toRef, watch } from "vue";

import type { Bookmark } from "../lib/bookmarks";
import { maskModalOpen } from "../lib/maskModal";
import { settings } from "./settings";
import { comic } from "./state";
import type { SettingsTabId } from "./types";
import type { OcrRegion } from "../lib/ocr/types";

export const settingsOpen = ref(false);
export const settingsActiveTab = ref<SettingsTabId>("general");
export const shortcutsOpen = ref(false);
export const ocrAssetsOpen = ref(false);
export const detectorAssetsOpen = ref(false);
export const neuralAssetsOpen = ref(false);
export const ocrEnabled = ref(false);
export const ocrBusy = ref(false);
/** Installed OCR / detector pack ids (for enable-translation gating). */
export const installedOcrIds = ref<string[]>([]);
/** Shared ORT runtime ready (local ONNX OCR packs + detectors). */
export const ortRuntimeReady = ref(false);
/** Full-screen blocking overlay (e.g. neural cache migrate). */
export const globalBusy = ref(false);
export const globalBusyText = ref("");
export const ocrRegionsByPage = reactive<Record<number, OcrRegion[]>>({});
export const colorAdjustOpen = ref(false);

/** True while the thumbnail-size slider is being scrubbed (pointer/keyboard). */
export const thumbSizeScrubbing = ref(false);

export function beginThumbSizeGesture() {
  thumbSizeScrubbing.value = true;
}

export function endThumbSizeGesture() {
  thumbSizeScrubbing.value = false;
}

export function openOcrAssets() {
  ocrAssetsOpen.value = true;
}

export function openSettings(tab?: SettingsTabId) {
  if (tab) settingsActiveTab.value = tab;
  settingsOpen.value = true;
}

export function openImageAssets() {
  openSettings("neural");
}

export function openProxySettings() {
  openSettings("proxy");
}

export function openTranslationSettings() {
  openSettings("translate");
}

export const aboutOpen = ref(false);
export const runtimeRestartOpen = ref(false);
export const imageInfoOpen = ref(false);
export const chapterRuleOpen = ref(false);
export const chapterRuleError = ref("");
export const sideOpen = toRef(settings, "sidebarOpen");
export const sideTab = ref<"bookmarks" | "chapters">("bookmarks");
export const bookmarks = ref<Bookmark[]>([]);
export const showFullscreenSidebar = ref(false);
export const resizingSidebar = ref(false);
/** Fullscreen-only drag width; cleared when leaving overlay. Not persisted. */
export const fullscreenSidebarWidth = ref<number | null>(null);

export const SIDEBAR_MIN_WIDTH = 200;
export const SIDEBAR_MIN_READER_WIDTH = 300;
export const FULLSCREEN_LEFT_EDGE_PX = 20;

/** Floating top / bottom chrome in fullscreen / minimalist. */
export const chromeTop = ref(false);
export const chromeBottom = ref(false);

export const sidebarWidthForLayout = computed(() => {
  if (chromeOverlay.value && fullscreenSidebarWidth.value != null) {
    return fullscreenSidebarWidth.value;
  }
  return settings.sidebarWidth;
});

export function clampSidebarWidth(width: number): number {
  const max = Math.max(
    SIDEBAR_MIN_WIDTH,
    window.innerWidth - SIDEBAR_MIN_READER_WIDTH,
  );
  return Math.min(max, Math.max(SIDEBAR_MIN_WIDTH, Math.round(width)));
}

export function startResizeSidebar(ev: MouseEvent) {
  ev.preventDefault();
  ev.stopPropagation();
  resizingSidebar.value = true;
}

export function endSidebarResize() {
  if (!resizingSidebar.value) return;
  resizingSidebar.value = false;
  // Only windowed width is persisted.
  settings.sidebarWidth = clampSidebarWidth(settings.sidebarWidth);
}

export function applySidebarResize(clientX: number) {
  if (!resizingSidebar.value) return;
  const next = clampSidebarWidth(clientX);
  if (chromeOverlay.value) fullscreenSidebarWidth.value = next;
  else settings.sidebarWidth = next;
}

/** Edge-hover mutex: only one floating chrome panel via edges at a time. */
export function canShowFullscreenPanel(
  which: "header" | "sidebar" | "footer",
): boolean {
  if (which === "header") {
    return !showFullscreenSidebar.value && !chromeBottom.value;
  }
  if (which === "sidebar") {
    return !chromeTop.value && !chromeBottom.value;
  }
  return !chromeTop.value && !showFullscreenSidebar.value;
}

export function chromeEdgeRevealBlockedByOverlay(): boolean {
  return maskModalOpen.value || globalBusy.value;
}

export function collapseAllChromeForBlockingOverlay() {
  if (!chromeOverlay.value) return;
  chromeTop.value = false;
  chromeBottom.value = false;
  showFullscreenSidebar.value = false;
}
export function revealFullscreenSidebar() {
  if (!chromeOverlay.value || !comic.value) return;
  showFullscreenSidebar.value = true;
}

export function hideFullscreenSidebar() {
  showFullscreenSidebar.value = false;
}

export function clampSidebarWidthToViewport() {
  settings.sidebarWidth = clampSidebarWidth(settings.sidebarWidth);
  if (fullscreenSidebarWidth.value != null) {
    fullscreenSidebarWidth.value = clampSidebarWidth(fullscreenSidebarWidth.value);
  }
}
export const bookmarkDialog = reactive({
  open: false,
  page: 1,
  comment: "",
  editIndex: null as number | null,
});
export const opening = ref(false);
/** Optional center-status override while `opening` (e.g. password-book progress). */
export const openingStatusText = ref<string | null>(null);
export const showEmpty = ref(false);

export type FilePasswordPromptResult = {
  password: string;
  addToPasswordBook: boolean;
};

export type FilePasswordPromptState = {
  wrong: boolean;
  resolve: (value: FilePasswordPromptResult | null) => void;
};

export const filePasswordPrompt = ref<FilePasswordPromptState | null>(null);

export function resolveFilePasswordPrompt(value: FilePasswordPromptResult | null) {
  const prompt = filePasswordPrompt.value;
  if (!prompt) return;
  filePasswordPrompt.value = null;
  prompt.resolve(value);
}

export const fullscreen = ref(false);
export const chromeOverlay = computed(() => fullscreen.value || settings.minimalist);
/** Fullscreen / minimalist chrome hover strip (top/bottom). */
export const FULLSCREEN_CHROME_ZONE = 48;
export const FULLSCREEN_RIGHT_GUTTER = 20;

watch(chromeOverlay, (overlay) => {
  if (overlay) {
    fullscreenSidebarWidth.value = clampSidebarWidth(settings.sidebarWidth);
    return;
  }
  chromeTop.value = false;
  chromeBottom.value = false;
  showFullscreenSidebar.value = false;
  fullscreenSidebarWidth.value = null;
  resizingSidebar.value = false;
});

watch([maskModalOpen, globalBusy], ([mask, busy]) => {
  if (mask || busy) collapseAllChromeForBlockingOverlay();
});
export const thumbnailsOpen = ref(false);
/** Sibling-directory browser (bookDir) over the stage. */
export const bookDirOpen = ref(false);
/** Absolute directory currently listed in the bookDir view. */
export const bookDirPath = ref("");
export const altDown = ref(false);
/** Circular page magnifier (follows pointer; includes OCR overlay). */
export const magnifierOn = ref(false);

export function toggleMagnifier() {
  if (!comic.value) {
    magnifierOn.value = false;
    return;
  }
  magnifierOn.value = !magnifierOn.value;
}

export function setMagnifier(on: boolean) {
  magnifierOn.value = Boolean(on && comic.value);
}

export const dropping = ref(false);
export const clock = ref("");
export const about = ref<{ version: string; os: string; arch: string } | null>(null);
