import { computed, reactive, ref, toRaw, toRef, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { confirm, open, save } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { load, type Store } from "@tauri-apps/plugin-store";
import { getCacheDir, getHistoryStorePath, getReaderStorePath } from "./lib/cacheDir";
import {
  normalizePasswordBook,
  prependPassword,
} from "./lib/passwordBook";
import {
  STORE_KEY_APP,
  STORE_KEY_HISTORY,
  STORE_KEY_LOCALE,
  STORE_KEY_PASSWORD_BOOK,
  STORE_KEY_READER,
  STORE_KEY_THEME,
} from "./lib/settingsStore";
import {
  isTranslationPipelineReady,
  type OcrReadinessContext,
} from "./lib/ocr/availability";
import { installedOcrAssetIds, requiredOcrAssetIdsForEngine } from "./lib/ocr/assets";
import { normalizeTextDetectorId } from "./lib/ocr/detectors";
import { clampSourceLangForOcrEngine, normalizeOcrEngineId } from "./lib/ocr/engines";
import type { OcrPageResult, OcrRegion } from "./lib/ocr/types";
import {
  nearFocusTranslatePages,
  rankTranslatePages,
  TRANSLATE_PRIORITY_BATCH,
  translatePriorityForIndex,
} from "./lib/ocr/translateQueue";
import { installedNeuralIds, neuralRuntimeStatus } from "./lib/render/assets";
import {
  defaultTranslationSettings,
  mergeTranslationSettings,
  pickTranslationSessionPrefs,
  stripTranslationSessionPrefs,
} from "./lib/translation/defaults";
import { formatTranslationError, isTranslationErrorCode } from "./lib/translation/errors";
import {
  hydrateTranslationSecretsFromVault,
  persistTranslationSecretsToVault,
  stripTranslationSecretsForDisk,
  syncAiApiKeyIntoVendorSlot,
} from "./lib/translation/secrets";
import type {
  SharedTranslationSettings,
  TranslationSessionPrefs,
  TranslationSettings,
} from "./lib/translation/types";
import { detectSystemLocale, i18n, isLocale, type Locale } from "./i18n";
import { buildChapters } from "./lib/chapters";
import {
  cloneChapterRules,
  compileEnabledChapterRules,
  createDefaultChapterRules,
  resolveChapterRules,
  type ChapterFilenameRule,
} from "./lib/chapterRules";
import { pageUrl, setDemoUrls } from "./lib/pages";
import {
  clipRegionToHalf,
  logicalFromPhysical,
  logicalPageCount,
  pageHalf,
  physicalPageIndex,
  remapLogicalIndex,
  remapLogicalIndexForDirection,
  type PageHalf,
} from "./lib/pageSplit";
import { spreadIndexes, spreadStart, type ReadingMode } from "./lib/spread";
import { ensureFocusTapGuard } from "./lib/focusTap";
import { nudgeStageScroll, planStageStep, remainingStageScroll, stageOverflows, stepStageScroll } from "./lib/stagePointer";
import { parseBookmarks, serializeBookmarks, type Bookmark } from "./lib/bookmarks";
import { bindDisplayScale, screenScale } from "./lib/displayScale";
import { withReaderJsonLock } from "./lib/readerJsonLock";
import { withStoreWriteLock } from "./lib/storeWriteLock";
import { initWindowState, persistWindowState } from "./lib/windowState";
import { applyDocumentTheme, readUiBoot } from "./lib/uiThemeHint";
import {
  isNeuralProfile,
  neuralAssetId,
  normalizeRenderProfile,
  type RenderProfile,
} from "./lib/render/profile";
import {
  NEURAL_TARGET_SIZE_DEFAULT,
  clearNeuralUpscaleCache,
  dropNeuralQueue,
  neuralBatchPaused,
  neuralDoneFlags,
  neuralRunningIndex,
  neuralSeekGradient,
  setNeuralFocus,
} from "./lib/render/neural";
import { syncNeuralBook } from "./lib/render/neuralBook";
import { clearDisplayEnhanceCache } from "./lib/render/displayEnhance";
import { clearMagnifierFrameCache } from "./lib/render/magnifierFrame";
import { clearPageSourceCache } from "./lib/pageSourceCache";
import {
  clearAppToasts,
  notifyError,
  notifyInfo,
  notifySuccess,
  notifyWarning,
} from "./lib/appToast";
import { closeTopMaskModal, maskModalOpen } from "./lib/maskModal";
import {
  DEFAULT_SHORTCUTS,
  FIXED_DEVTOOLS_ACCEL,
  FIXED_LOGS_ACCEL,
  acceleratorToDisplayText,
  keyboardEventToAccelerator,
  isEditableShortcut,
  matchShortcutAction,
  mergeShortcutBindings,
  normalizeAccelerator,
  shortcutOverrides,
  titleWithShortcut,
  type ShortcutActionId,
  type ShortcutBindingMap,
} from "./lib/shortcuts";

export interface PageInfo {
  name: string;
  relPath: string;
  width: number;
  height: number;
}

export interface Comic {
  sessionId: number;
  title: string;
  path: string;
  pages: PageInfo[];
  extracting: boolean;
  initialIndex: number | null;
  protocolOrigin: string;
}

/** Per-comic reading view stored on the matching `history.json` entry. */
export interface ComicViewPrefs {
  readingMode: ReadingMode;
  fitMode: FitMode;
  fitFixedWidth: number;
  fitOriginalScale: number;
  direction: ReadingDirection;
  zoom: number;
  splitDoublePages: boolean;
  isolateCover: boolean;
  /** Omitted on older history rows; open then uses `reader.json` defaults. */
  renderProfile?: RenderProfile;
  brightness?: number;
  contrast?: number;
  saturation?: number;
  textDetector?: string;
  ocrEngine?: string;
  sourceLang?: string;
}

export interface HistoryItem {
  path: string;
  index: number;
  offset: number;
  title: string;
  /** Epoch ms of last progress save / close — merge keeps the newest. */
  updatedAt: number;
  /** Last reading view for this comic; omitted on older history rows. */
  view?: ComicViewPrefs;
}

export type ReadingDirection = "ltr" | "rtl";

export interface ModeFitSettings {
  fitMode: FitMode;
  fitFixedWidth: number;
  fitOriginalScale: number;
  direction: ReadingDirection;
}

export type ModeFits = Record<ReadingMode, ModeFitSettings>;

export type ScrollTrackBehavior = "off" | "page" | "jump";
export type SpreadAlign = "top" | "center" | "bottom";
export type PlayScrollMode = "smooth" | "interval";
export type PlayIntervalStepMode = "screen" | "custom";

export const ASSOC_GROUPS = [
  { id: "comic", labelKey: "assocComic", exts: ["cbz", "cbr"] },
  { id: "archive", labelKey: "assocArchive", exts: ["zip", "rar", "7z"] },
  { id: "ebook", labelKey: "assocEbook", exts: ["pdf", "epub", "mobi", "azw3", "azw"] },
] as const;

/**
 * Runtime shared prefs. Disk splits them: top-level `theme` / `passwordBook`,
 * `app` for process-wide options, and reader-oriented fields inside `reader`.
 */
export interface AppSettings {
  autoLoadHistory: boolean;
  /** When true, check GitHub Releases on startup and prompt to download if newer. */
  checkUpdateOnStartup: boolean;
  /** When true, fetch remote data manifest.json on startup. */
  fetchDataManifestOnStartup: boolean;
  syncCurrentFile: boolean;
  readSubfolder: boolean;
  /** When true, PDF pages are rasterized via pdfium; when false, extract embedded images only. */
  pdfRasterize: boolean;
  /** Multi-rule filename chapter matching. */
  chapterRules: ChapterFilenameRule[];
  historyCount: number;
  theme: ThemeName;
  contextMenu: boolean;
  fileAssociations: string[];
  /** Overrides only; missing keys use DEFAULT_SHORTCUTS. */
  shortcuts: Partial<Record<ShortcutActionId, string>>;
  /** Shared translation config (session + text style live on `reader.translation`). */
  translation: SharedTranslationSettings;
  /**
   * Display-only resolved data root. Never persist a non-empty value — custom
   * paths live in the Rust locator; empty means “use launch default”.
   */
  cacheDir: string;
  proxyEnabled: boolean;
  proxyType: "http" | "socks5" | "socks4";
  proxyHost: string;
  proxyPort: number;
  proxyUser: string;
  proxyPass: string;
  /** When true, try passwordBook before the file-password dialog. */
  passwordBookEnabled: boolean;
  /** Shared archive/PDF passwords (exact strings; not trimmed). */
  passwordBook: string[];
}

/**
 * Reader view prefs stored in `reader.json` key `reader` with other reader fields.
 * Live peer reload keeps the in-memory view; disk still holds the last write.
 */
export interface ReaderPrefs {
  /** Active reading-stage color (mirrors `themeBackgroundColors[theme]`). */
  backgroundColor: string;
  /** Last reading-stage color per UI theme; survives theme toggles. */
  themeBackgroundColors: { dark: string; light: string };
  scrollDelta: number;
  scrollTrack: ScrollTrackBehavior;
  /** When false, hide stage scrollbars even if the page is larger than the canvas. */
  showScrollbar: boolean;
  smoothScroll: boolean;
  playScrollMode: PlayScrollMode;
  playSmoothStep: number;
  playSmoothInterval: number;
  playIntervalStep: number;
  playIntervalStepMode: PlayIntervalStepMode;
  playIntervalMs: number;
  playAfterScrollPageMs: number;
  playNoScrollPageMs: number;
  /** Windowed sidebar width (px); persisted. */
  sidebarWidth: number;
  /** Windowed sidebar open/closed; persisted. Float reveal in overlay is separate. */
  sidebarOpen: boolean;
  readingMode: ReadingMode;
  spreadGap: number;
  stagePadX: number;
  stagePadY: number;
  /** When true, scale unequal-height pages in a spread to share the taller height. */
  spreadEqualHeight: boolean;
  spreadAlign: SpreadAlign;
  minimalistShowSeek: boolean;
  minimalistShowPage: boolean;
  fullscreenShowSeek: boolean;
  fullscreenShowPage: boolean;
  fullscreenShowTime: boolean;
  thumbShowIndex: boolean;
  thumbShowName: boolean;
  thumbSize: number;
  /** Book-directory grid (independent from page-thumbnail toggles). */
  bookDirThumbShowName: boolean;
  bookDirThumbSize: number;
  modeFits: ModeFits;
  zoom: number;
  minZoom: number;
  maxZoom: number;
  /** Windowed chrome overlay (hide titlebar/toolbar like fullscreen). */
  minimalist: boolean;
  /** Image render / enhance profile (classic, realtime, or neural:assetId). */
  renderProfile: RenderProfile;
  /** CSS filter percents; 100 = neutral. */
  brightness: number;
  contrast: number;
  saturation: number;
  /** Long-edge pixel target for neural upscale (also the skip threshold). */
  neuralTargetSize: number;
  /** Show shimmer overlay on a page while neural upscale is in flight. */
  neuralShimmer: boolean;
  /** Window-local translation picks + overlay text style. */
  translation: TranslationSessionPrefs;
}

/**
 * Runtime bag = shared settings ∪ reader prefs (single reactive for UI).
 * `translation` is the full merged object; disk splits it across the two store keys.
 */
export type Settings = Omit<AppSettings, "translation"> &
  Omit<ReaderPrefs, "translation"> & {
    translation: TranslationSettings;
  };

const TOP_LEVEL_PREF_KEYS = ["theme", "passwordBook"] as const;

const APP_PREF_KEYS = [
  "checkUpdateOnStartup",
  "fetchDataManifestOnStartup",
  "contextMenu",
  "fileAssociations",
  "translation",
  "cacheDir",
  "proxyEnabled",
  "proxyType",
  "proxyHost",
  "proxyPort",
  "proxyUser",
  "proxyPass",
] as const;

/** Reader fields that other windows/processes should pick up on file-watch reload. */
const READER_SHARED_KEYS = [
  "autoLoadHistory",
  "syncCurrentFile",
  "readSubfolder",
  "pdfRasterize",
  "chapterRules",
  "historyCount",
  "shortcuts",
  "passwordBookEnabled",
] as const;

const READER_PREFS_KEYS = [
  "backgroundColor",
  "themeBackgroundColors",
  "scrollDelta",
  "scrollTrack",
  "showScrollbar",
  "smoothScroll",
  "playScrollMode",
  "playSmoothStep",
  "playSmoothInterval",
  "playIntervalStep",
  "playIntervalStepMode",
  "playIntervalMs",
  "playAfterScrollPageMs",
  "playNoScrollPageMs",
  "sidebarWidth",
  "sidebarOpen",
  "readingMode",
  "spreadGap",
  "stagePadX",
  "stagePadY",
  "spreadEqualHeight",
  "spreadAlign",
  "minimalistShowSeek",
  "minimalistShowPage",
  "fullscreenShowSeek",
  "fullscreenShowPage",
  "fullscreenShowTime",
  "thumbShowIndex",
  "thumbShowName",
  "thumbSize",
  "bookDirThumbShowName",
  "bookDirThumbSize",
  "modeFits",
  "zoom",
  "minZoom",
  "maxZoom",
  "minimalist",
  "renderProfile",
  "brightness",
  "contrast",
  "saturation",
  "neuralTargetSize",
  "neuralShimmer",
  "translation",
] as const satisfies readonly (keyof ReaderPrefs)[];

const TOP_LEVEL_PREF_KEY_SET = new Set<string>(TOP_LEVEL_PREF_KEYS);
const APP_PREF_KEY_SET = new Set<string>(APP_PREF_KEYS);
const READER_SHARED_KEY_SET = new Set<string>(READER_SHARED_KEYS);
const READER_PREFS_KEY_SET = new Set<string>(READER_PREFS_KEYS);
const READER_STORE_KEYS = [...READER_SHARED_KEYS, ...READER_PREFS_KEYS] as const;

function pickKeyedFields(
  raw: Record<string, unknown>,
  keys: readonly string[],
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const key of keys) {
    if (Object.prototype.hasOwnProperty.call(raw, key)) out[key] = raw[key];
  }
  return out;
}

/** Exact `app` store bag (translation without session picks). */
function toAppPrefsBag(bag: Record<string, unknown>): Record<string, unknown> {
  const out = pickKeyedFields(bag, APP_PREF_KEYS);
  if (out.translation != null) {
    out.translation = stripTranslationSessionPrefs(
      mergeTranslationSettings(out.translation as Partial<TranslationSettings>),
    );
  }
  return out;
}

/** Exact `reader` store bag (shared reader fields + view prefs; translation = session picks). */
function toReaderStoreBag(
  bag: Record<string, unknown>,
  translation: TranslationSettings,
): Record<string, unknown> {
  const out = pickKeyedFields(bag, READER_STORE_KEYS);
  out.translation = pickTranslationSessionPrefs(
    (bag.translation as Partial<TranslationSettings> | undefined) ?? translation,
  );
  return out;
}

function isTopLevelPrefKey(key: string): boolean {
  return TOP_LEVEL_PREF_KEY_SET.has(key);
}

function isAppPrefKey(key: string): boolean {
  return APP_PREF_KEY_SET.has(key);
}

function isReaderSharedKey(key: string): boolean {
  return READER_SHARED_KEY_SET.has(key);
}

function isReaderPrefsKey(key: string): boolean {
  return READER_PREFS_KEY_SET.has(key);
}

function isPersistedPrefKey(key: string): boolean {
  return (
    isTopLevelPrefKey(key) ||
    isAppPrefKey(key) ||
    isReaderSharedKey(key) ||
    isReaderPrefsKey(key)
  );
}

function mergeLoadedTranslation(
  shared: Partial<SharedTranslationSettings> | null | undefined,
  session: Partial<TranslationSessionPrefs> | null | undefined,
): TranslationSettings {
  return mergeTranslationSettings({ ...(shared ?? {}), ...(session ?? {}) });
}

function pickReaderPrefsWithoutTranslation(
  raw: Record<string, unknown>,
): Record<string, unknown> {
  const out = pickKeyedFields(raw, READER_PREFS_KEYS);
  delete out.translation;
  return out;
}

function pickReaderSharedFields(
  raw: Record<string, unknown> | null | undefined,
): Record<string, unknown> {
  return pickKeyedFields(raw ?? {}, READER_SHARED_KEYS);
}

export const ARCHIVE_EXTS = [
  "zip",
  "cbz",
  "rar",
  "cbr",
  "7z",
  "epub",
  "pdf",
  "mobi",
  "azw3",
  "azw",
] as const;

const ARCHIVE_EXT_SET = new Set<string>(ARCHIVE_EXTS);

function pathExtension(path: string): string {
  const name = path.replace(/\\/g, "/").split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

/** Drop/open whitelist: known comic extensions, or a real directory (no-ext files rejected). */
export async function isOpenableComicPath(path: string): Promise<boolean> {
  const trimmed = path.trim();
  if (!trimmed) return false;
  const ext = pathExtension(trimmed);
  if (ARCHIVE_EXT_SET.has(ext)) return true;
  if (ext) return false;
  try {
    return await invoke<boolean>("path_is_dir", { path: trimmed });
  } catch {
    return false;
  }
}

async function firstOpenableComicPath(paths: string[]): Promise<string | undefined> {
  for (const path of paths) {
    if (await isOpenableComicPath(path)) return path.trim();
  }
  return undefined;
}

export type ThemeName = "dark" | "light";

export type FitMode = "auto" | "window" | "original" | "fixedWidth" | "originalScale";

export function normalizeFitMode(value: unknown): FitMode {
  if (
    value === "auto"
    || value === "window"
    || value === "original"
    || value === "fixedWidth"
    || value === "originalScale"
  ) {
    return value;
  }
  return "window";
}

export function normalizeFitFixedWidth(value: unknown): number {
  const number = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(number)) return 1000;
  return Math.min(10000, Math.max(100, Math.round(number)));
}

export function normalizeFitOriginalScale(value: unknown): number {
  const number = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(number)) return 1;
  return Math.min(8, Math.max(0.1, Math.round(number * 100) / 100));
}

const READING_MODES: ReadingMode[] = ["single", "double", "scroll"];

export function normalizeReadingMode(value: unknown): ReadingMode {
  if (value === "single" || value === "double" || value === "scroll") return value;
  return "single";
}

export function normalizeDirection(value: unknown): ReadingDirection {
  return value === "ltr" ? "ltr" : "rtl";
}

export function defaultModeFit(mode: ReadingMode): ModeFitSettings {
  return {
    fitMode: mode === "scroll" ? "auto" : "window",
    fitFixedWidth: 1000,
    fitOriginalScale: 1,
    direction: "rtl",
  };
}

export function defaultModeFits(): ModeFits {
  return {
    single: defaultModeFit("single"),
    double: defaultModeFit("double"),
    scroll: defaultModeFit("scroll"),
  };
}

export function normalizeModeFit(raw: unknown, mode: ReadingMode): ModeFitSettings {
  const base = defaultModeFit(mode);
  const src = raw && typeof raw === "object" ? raw as Record<string, unknown> : {};
  let fitMode = normalizeFitMode(src.fitMode ?? base.fitMode);
  if (mode === "scroll" && fitMode === "window") fitMode = "auto";
  return {
    fitMode,
    fitFixedWidth: normalizeFitFixedWidth(src.fitFixedWidth ?? base.fitFixedWidth),
    fitOriginalScale: normalizeFitOriginalScale(src.fitOriginalScale ?? base.fitOriginalScale),
    direction: normalizeDirection(src.direction ?? base.direction),
  };
}

export function normalizeModeFits(raw: unknown): ModeFits {
  const result = defaultModeFits();
  if (!raw || typeof raw !== "object") return result;
  const bag = raw as Record<string, unknown>;
  for (const mode of READING_MODES) {
    if (Object.prototype.hasOwnProperty.call(bag, mode)) {
      result[mode] = normalizeModeFit(bag[mode], mode);
    }
  }
  return result;
}

function clampComicZoom(value: unknown): number {
  const next = Number(value);
  const zoom = Number.isFinite(next) ? next : 1;
  return Math.max(settings.minZoom, Math.min(settings.maxZoom, zoom));
}

function normalizeComicLang(value: unknown, fallback: string): string {
  return typeof value === "string" && value.trim() ? value.trim() : fallback;
}

function comicEnhanceFromLive(): Pick<
  ComicViewPrefs,
  | "renderProfile"
  | "brightness"
  | "contrast"
  | "saturation"
  | "textDetector"
  | "ocrEngine"
  | "sourceLang"
> {
  const ocrEngine = normalizeOcrEngineId(settings.translation.ocrEngine);
  return {
    renderProfile: normalizeRenderProfile(settings.renderProfile),
    brightness: normalizeColorPercent(settings.brightness),
    contrast: normalizeColorPercent(settings.contrast),
    saturation: normalizeColorPercent(settings.saturation),
    textDetector: normalizeTextDetectorId(settings.translation.textDetector),
    ocrEngine,
    sourceLang: clampSourceLangForOcrEngine(
      ocrEngine,
      normalizeComicLang(settings.translation.sourceLang, "auto"),
    ),
  };
}

function comicEnhanceFromSaved(saved: Record<string, unknown> | null | undefined): ReturnType<typeof comicEnhanceFromLive> {
  const defaults = defaultTranslationSettings();
  const translation =
    saved?.translation && typeof saved.translation === "object"
      ? (saved.translation as Record<string, unknown>)
      : null;
  const ocrEngine = normalizeOcrEngineId(translation?.ocrEngine ?? defaults.ocrEngine);
  return {
    renderProfile: normalizeRenderProfile(saved?.renderProfile ?? "bicubic"),
    brightness: normalizeColorPercent(saved?.brightness ?? 100),
    contrast: normalizeColorPercent(saved?.contrast ?? 100),
    saturation: normalizeColorPercent(saved?.saturation ?? 100),
    textDetector: normalizeTextDetectorId(translation?.textDetector ?? defaults.textDetector),
    ocrEngine,
    sourceLang: clampSourceLangForOcrEngine(
      ocrEngine,
      normalizeComicLang(translation?.sourceLang, defaults.sourceLang),
    ),
  };
}

function comicEnhanceFromHistory(src: Record<string, unknown>): Partial<ComicViewPrefs> {
  const out: Partial<ComicViewPrefs> = {};
  if (Object.prototype.hasOwnProperty.call(src, "renderProfile")) {
    out.renderProfile = normalizeRenderProfile(src.renderProfile);
  }
  if (Object.prototype.hasOwnProperty.call(src, "brightness")) {
    out.brightness = normalizeColorPercent(src.brightness);
  }
  if (Object.prototype.hasOwnProperty.call(src, "contrast")) {
    out.contrast = normalizeColorPercent(src.contrast);
  }
  if (Object.prototype.hasOwnProperty.call(src, "saturation")) {
    out.saturation = normalizeColorPercent(src.saturation);
  }
  if (Object.prototype.hasOwnProperty.call(src, "textDetector")) {
    out.textDetector = normalizeTextDetectorId(src.textDetector);
  }
  if (Object.prototype.hasOwnProperty.call(src, "ocrEngine")) {
    out.ocrEngine = normalizeOcrEngineId(src.ocrEngine);
  }
  if (Object.prototype.hasOwnProperty.call(src, "sourceLang")) {
    out.sourceLang = normalizeComicLang(src.sourceLang, "auto");
  }
  return out;
}

function comicViewFromModeFit(
  readingMode: ReadingMode,
  fit: ModeFitSettings,
  zoom: unknown,
  split: boolean,
  isolate: boolean,
): ComicViewPrefs {
  const mode = normalizeReadingMode(readingMode);
  const next = normalizeModeFit(fit, mode);
  return {
    readingMode: mode,
    fitMode: next.fitMode,
    fitFixedWidth: next.fitFixedWidth,
    fitOriginalScale: next.fitOriginalScale,
    direction: next.direction,
    zoom: clampComicZoom(zoom),
    splitDoublePages: split,
    isolateCover: isolate,
  };
}

function captureComicViewPrefs(): ComicViewPrefs {
  const readingMode = normalizeReadingMode(settings.readingMode);
  return {
    ...comicViewFromModeFit(
      readingMode,
      modeFit(readingMode),
      settings.zoom,
      !!splitDoublePages.value,
      !!isolateCover.value,
    ),
    ...comicEnhanceFromLive(),
  };
}

function defaultComicViewPrefs(): ComicViewPrefs {
  const readingMode = normalizeReadingMode(settings.readingMode);
  return {
    ...comicViewFromModeFit(
      readingMode,
      modeFit(readingMode),
      settings.zoom,
      false,
      false,
    ),
    ...comicEnhanceFromLive(),
  };
}

function normalizeComicViewPrefs(raw: unknown): ComicViewPrefs | null {
  if (!raw || typeof raw !== "object") return null;
  const src = raw as Record<string, unknown>;
  const readingMode = normalizeReadingMode(src.readingMode);
  const legacyFits =
    src.modeFits && typeof src.modeFits === "object"
      ? (src.modeFits as Record<string, unknown>)
      : null;
  const fitSource = legacyFits?.[readingMode] ?? src;
  return {
    ...comicViewFromModeFit(
      readingMode,
      normalizeModeFit(fitSource, readingMode),
      src.zoom,
      src.splitDoublePages === true,
      src.isolateCover === true,
    ),
    ...comicEnhanceFromHistory(src),
  };
}

function snapshotDefaultComicView(savedReader?: Record<string, unknown> | null) {
  if (savedReader) {
    const readingMode = normalizeReadingMode(savedReader.readingMode);
    const fits = normalizeModeFits(savedReader.modeFits);
    defaultComicView = {
      ...comicViewFromModeFit(
        readingMode,
        fits[readingMode],
        savedReader.zoom,
        false,
        false,
      ),
      ...comicEnhanceFromSaved(savedReader),
    };
    return;
  }
  defaultComicView = defaultComicViewPrefs();
}

function comicViewFallbackPrefs(): ComicViewPrefs {
  return defaultComicView ?? defaultComicViewPrefs();
}

function resolveComicViewPrefs(prefs: ComicViewPrefs | null | undefined): Required<
  Pick<
    ComicViewPrefs,
    | "readingMode"
    | "fitMode"
    | "fitFixedWidth"
    | "fitOriginalScale"
    | "direction"
    | "zoom"
    | "splitDoublePages"
    | "isolateCover"
    | "renderProfile"
    | "brightness"
    | "contrast"
    | "saturation"
    | "textDetector"
    | "ocrEngine"
    | "sourceLang"
  >
> {
  const fallback = comicViewFallbackPrefs();
  const next = prefs ? normalizeComicViewPrefs(prefs) : null;
  const reading = next ?? fallback;
  const ocrEngine = normalizeOcrEngineId(next?.ocrEngine ?? fallback.ocrEngine);
  return {
    readingMode: reading.readingMode,
    fitMode: reading.fitMode,
    fitFixedWidth: reading.fitFixedWidth,
    fitOriginalScale: reading.fitOriginalScale,
    direction: reading.direction,
    zoom: reading.zoom,
    splitDoublePages: reading.splitDoublePages,
    isolateCover: reading.isolateCover,
    renderProfile: normalizeRenderProfile(next?.renderProfile ?? fallback.renderProfile),
    brightness: normalizeColorPercent(next?.brightness ?? fallback.brightness),
    contrast: normalizeColorPercent(next?.contrast ?? fallback.contrast),
    saturation: normalizeColorPercent(next?.saturation ?? fallback.saturation),
    textDetector: normalizeTextDetectorId(next?.textDetector ?? fallback.textDetector),
    ocrEngine,
    sourceLang: clampSourceLangForOcrEngine(
      ocrEngine,
      normalizeComicLang(next?.sourceLang ?? fallback.sourceLang, "auto"),
    ),
  };
}

function comicViewPrefsEqual(left: ComicViewPrefs | undefined, right: ComicViewPrefs): boolean {
  const normalized = normalizeComicViewPrefs(left);
  if (!normalized) return false;
  try {
    return JSON.stringify(normalized) === JSON.stringify(right);
  } catch {
    return false;
  }
}

/** Apply a comic view. `reader.json` is synced afterwards so it matches the last opened comic. */
function applyComicViewPrefs(prefs: ComicViewPrefs) {
  const next = resolveComicViewPrefs(prefs);
  const prevPersist = suppressSettingsPersist;
  suppressSettingsPersist = true;
  try {
    settings.readingMode = next.readingMode;
    settings.modeFits[next.readingMode] = normalizeModeFit(next, next.readingMode);
    setZoom(next.zoom);
    splitDoublePages.value = next.splitDoublePages;
    isolateCover.value = next.isolateCover;
    settings.renderProfile = next.renderProfile;
    settings.brightness = next.brightness;
    settings.contrast = next.contrast;
    settings.saturation = next.saturation;
    settings.translation.textDetector = next.textDetector;
    settings.translation.ocrEngine = next.ocrEngine;
    settings.translation.sourceLang = next.sourceLang;
  } finally {
    suppressSettingsPersist = prevPersist;
  }
  snapshotDefaultComicView();
}

export function normalizeFileAssociations(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  const allowed = new Set<string>(ARCHIVE_EXTS);
  const next: string[] = [];
  for (const item of value) {
    if (typeof item !== "string") continue;
    const ext = item.trim().replace(/^\./, "").toLowerCase();
    if (!allowed.has(ext) || next.includes(ext)) continue;
    next.push(ext);
  }
  return next;
}

export function contextMenuLabel(): string {
  return i18n.global.t("contextMenuOpen");
}

export async function setContextMenuEnabled(enabled: boolean) {
  if (!inTauri()) {
    settings.contextMenu = false;
    return;
  }
  await invoke("set_context_menu", { enabled, label: contextMenuLabel() });
  settings.contextMenu = enabled;
}

export async function applyFileAssociations(extensions: string[]) {
  if (!inTauri()) return;
  const next = normalizeFileAssociations(extensions);
  await invoke("apply_file_associations", {
    extensions: next,
    description: i18n.global.t("appName"),
  });
  settings.fileAssociations = next;
}

export async function refreshShellIntegration() {
  if (!inTauri()) {
    return { contextMenu: false, associations: [] as string[], supported: false };
  }
  return invoke<{
    contextMenu: boolean;
    associations: string[];
    supported: boolean;
  }>("get_shell_integration");
}

interface ExtractProgress {
  sessionId: number;
  done: number;
  total: number;
  finished: boolean;
  error: string | null;
  indexes?: number[] | null;
  index?: number | null;
  running?: number | null;
}

interface PageMetric {
  sessionId: number;
  index: number;
  width: number;
  height: number;
  name?: string | null;
  relPath?: string | null;
}

interface PageMetricsBatch {
  sessionId: number;
  pages: PageMetric[];
}

interface MeasureProgress {
  sessionId: number;
  done: number;
  total: number;
  finished: boolean;
}

interface AboutInfo {
  version: string;
  os: string;
  arch: string;
}

function clampInt(value: unknown, min: number, max: number, fallback: number) {
  const number = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(number)) return fallback;
  return Math.min(max, Math.max(min, Math.round(number)));
}

function normalizeScrollTrack(value: unknown): ScrollTrackBehavior {
  if (value === "off" || value === "page" || value === "jump") return value;
  return "page";
}

function normalizeSpreadAlign(value: unknown): SpreadAlign {
  if (value === "top" || value === "center" || value === "bottom") return value;
  return "top";
}

function normalizePlayScrollMode(value: unknown): PlayScrollMode {
  return value === "interval" ? "interval" : "smooth";
}

function normalizePlayIntervalStepMode(value: unknown): PlayIntervalStepMode {
  return value === "custom" ? "custom" : "screen";
}

const defaultSettings = (): Settings => ({
  scrollDelta: 100,
  scrollTrack: "page",
  showScrollbar: true,
  smoothScroll: true,
  playScrollMode: "smooth",
  playSmoothStep: 2,
  playSmoothInterval: 16,
  playIntervalStep: 240,
  playIntervalStepMode: "screen",
  playIntervalMs: 2500,
  playAfterScrollPageMs: 800,
  playNoScrollPageMs: 2500,
  autoLoadHistory: true,
  checkUpdateOnStartup: true,
  fetchDataManifestOnStartup: true,
  syncCurrentFile: false,
  readSubfolder: true,
  pdfRasterize: false,
  backgroundColor: "#000000",
  themeBackgroundColors: { dark: "#000000", light: "#ffffff" },
  chapterRules: createDefaultChapterRules(),
  sidebarWidth: 200,
  sidebarOpen: false,
  historyCount: 20,
  readingMode: "single",
  spreadGap: 0,
  stagePadX: 0,
  stagePadY: 0,
  spreadEqualHeight: true,
  spreadAlign: "top",
  minimalistShowSeek: true,
  minimalistShowPage: false,
  fullscreenShowSeek: true,
  fullscreenShowPage: true,
  fullscreenShowTime: true,
  thumbShowIndex: true,
  thumbShowName: true,
  thumbSize: 128,
  bookDirThumbShowName: true,
  bookDirThumbSize: 128,
  modeFits: defaultModeFits(),
  zoom: 1,
  minZoom: 0.25,
  maxZoom: 4,
  theme: "dark",
  minimalist: false,
  contextMenu: false,
  fileAssociations: [],
  renderProfile: "bicubic",
  brightness: 100,
  contrast: 100,
  saturation: 100,
  shortcuts: {},
  translation: defaultTranslationSettings(),
  cacheDir: "",
  neuralTargetSize: NEURAL_TARGET_SIZE_DEFAULT,
  neuralShimmer: true,
  proxyEnabled: false,
  proxyType: "http",
  proxyHost: "127.0.0.1",
  proxyPort: 7890,
  proxyUser: "",
  proxyPass: "",
  passwordBookEnabled: true,
  passwordBook: [],
});

export function normalizeColorPercent(value: unknown, fallback = 100): number {
  const number = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(number)) return fallback;
  return Math.min(200, Math.max(0, Math.round(number)));
}

const canvasColor = { dark: "#000000", light: "#ffffff" } as const;
const themeBackgrounds = new Set(["#000000", "#ffffff", "#f3f3f3"]);

function themeKey(theme: unknown): ThemeName {
  return theme === "light" ? "light" : "dark";
}

function normalizeHexColor(value: unknown, fallback: string): string {
  const raw = String(value ?? "").trim();
  if (/^#[0-9a-fA-F]{6}$/.test(raw)) return raw.toLowerCase();
  if (/^#[0-9a-fA-F]{3}$/.test(raw)) {
    const [, r, g, b] = raw;
    return `#${r}${r}${g}${g}${b}${b}`.toLowerCase();
  }
  return fallback;
}

/** Seed / repair per-theme canvas colors from disk (or a single legacy `backgroundColor`). */
function normalizeThemeBackgroundColors(
  raw: unknown,
  activeBackground: unknown,
  theme: unknown,
): { dark: string; light: string } {
  const activeTheme = themeKey(theme);
  const bag = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const active = normalizeHexColor(activeBackground, canvasColor[activeTheme]);
  const dark = normalizeHexColor(bag.dark, activeTheme === "dark" ? active : canvasColor.dark);
  const light = normalizeHexColor(bag.light, activeTheme === "light" ? active : canvasColor.light);
  return { dark, light };
}

function alignCanvas() {
  const theme = themeKey(settings.theme);
  settings.themeBackgroundColors = normalizeThemeBackgroundColors(
    settings.themeBackgroundColors,
    settings.backgroundColor,
    theme,
  );
  const background = settings.backgroundColor.trim().toLowerCase();
  // Legacy: a stock opposite-theme color on the active theme → snap to that theme's default.
  if (themeBackgrounds.has(background) && background !== canvasColor[theme]) {
    settings.themeBackgroundColors[theme] = canvasColor[theme];
  }
  // Both slots collapsed to one stock color (bad theme-watch stash / single legacy bg).
  const dark = settings.themeBackgroundColors.dark.trim().toLowerCase();
  const light = settings.themeBackgroundColors.light.trim().toLowerCase();
  if (dark === light && themeBackgrounds.has(dark)) {
    settings.themeBackgroundColors = { dark: canvasColor.dark, light: canvasColor.light };
  }
  settings.backgroundColor = settings.themeBackgroundColors[theme];
}

const initialSettings = defaultSettings();
// Seed first Vue paint from Rust-injected boot (`reader.json`); otherwise defaults.
{
  const boot = readUiBoot();
  if (boot) {
    initialSettings.theme = boot.theme;
    initialSettings.themeBackgroundColors = normalizeThemeBackgroundColors(
      boot.themeBackgroundColors,
      boot.backgroundColor,
      boot.theme,
    );
    initialSettings.backgroundColor = initialSettings.themeBackgroundColors[boot.theme];
  }
}

export const settings = reactive<Settings>(initialSettings);

export function modeFit(mode: ReadingMode = settings.readingMode): ModeFitSettings {
  return settings.modeFits[mode];
}

function normalizeShortcutOverrides(raw: unknown): Partial<Record<ShortcutActionId, string>> {
  const merged = mergeShortcutBindings(
    DEFAULT_SHORTCUTS,
    raw && typeof raw === "object" ? (raw as Partial<Record<string, string>>) : undefined,
  );
  return shortcutOverrides(DEFAULT_SHORTCUTS, merged);
}

function applySettings(saved: Partial<Settings>) {
  // Avoid Object.assign(defaultSettings()) briefly writing theme:"dark" then the
  // real value — that used to schedule stale persist/notify of dark.
  const prevBroadcast = suppressPeerUiBroadcast;
  const prevPersist = suppressSettingsPersist;
  suppressPeerUiBroadcast = true;
  suppressSettingsPersist = true;
  const defaults = defaultSettings();
  const finalTheme = themeKey(
    (saved.theme as ThemeName | undefined) ?? settings.theme ?? defaults.theme,
  );
  try {
    const { theme: _defaultTheme, ...defaultRest } = defaults;
    const { theme: _savedTheme, ...savedRest } = saved;
    Object.assign(settings, defaultRest, savedRest);
    settings.theme = finalTheme;
  } finally {
    suppressPeerUiBroadcast = prevBroadcast;
    suppressSettingsPersist = prevPersist;
  }
  settings.readingMode = normalizeReadingMode(settings.readingMode);
  settings.modeFits = normalizeModeFits(saved.modeFits);
  settings.renderProfile = normalizeRenderProfile(settings.renderProfile);
  settings.brightness = normalizeColorPercent(settings.brightness);
  settings.contrast = normalizeColorPercent(settings.contrast);
  settings.saturation = normalizeColorPercent(settings.saturation);
  settings.shortcuts = normalizeShortcutOverrides(saved.shortcuts);
  settings.translation = mergeTranslationSettings(saved.translation);
  settings.cacheDir = typeof saved.cacheDir === "string" ? saved.cacheDir : "";
  {
    const target = Math.round(Number(saved.neuralTargetSize));
    settings.neuralTargetSize =
      Number.isFinite(target) && target > 0
        ? Math.min(8192, Math.max(512, target))
        : NEURAL_TARGET_SIZE_DEFAULT;
  }
  settings.neuralShimmer = saved.neuralShimmer !== false;
  settings.proxyEnabled = !!saved.proxyEnabled;
  settings.proxyType =
    saved.proxyType === "socks5" || saved.proxyType === "socks4"
      ? saved.proxyType
      : "http";
  settings.proxyHost = typeof saved.proxyHost === "string" ? saved.proxyHost : "127.0.0.1";
  const port = Number(saved.proxyPort);
  settings.proxyPort = Number.isFinite(port) && port > 0 ? Math.round(port) : 7890;
  settings.proxyUser = typeof saved.proxyUser === "string" ? saved.proxyUser : "";
  settings.proxyPass = typeof saved.proxyPass === "string" ? saved.proxyPass : "";
  settings.passwordBookEnabled = saved.passwordBookEnabled !== false;
  settings.passwordBook = normalizePasswordBook(saved.passwordBook);
  settings.minimalist = !!settings.minimalist;
  settings.syncCurrentFile = !!saved.syncCurrentFile;
  settings.checkUpdateOnStartup = saved.checkUpdateOnStartup !== false;
  settings.fetchDataManifestOnStartup = saved.fetchDataManifestOnStartup !== false;
  settings.pdfRasterize = saved.pdfRasterize === true;
  settings.scrollTrack = normalizeScrollTrack(saved.scrollTrack);
  settings.scrollDelta = clampInt(saved.scrollDelta, 1, 400, 100);
  settings.showScrollbar = saved.showScrollbar !== false;
  settings.smoothScroll = saved.smoothScroll !== false;
  settings.playScrollMode = normalizePlayScrollMode(saved.playScrollMode);
  settings.playSmoothStep = clampInt(saved.playSmoothStep, 1, 400, 2);
  settings.playSmoothInterval = clampInt(saved.playSmoothInterval, 1, 1000, 16);
  settings.playIntervalStep = clampInt(saved.playIntervalStep, 1, 2000, 240);
  settings.playIntervalStepMode = normalizePlayIntervalStepMode(saved.playIntervalStepMode);
  settings.playIntervalMs = clampInt(saved.playIntervalMs, 1, 10000, 2500);
  settings.playAfterScrollPageMs = clampInt(saved.playAfterScrollPageMs, 0, 60000, 800);
  settings.playNoScrollPageMs = clampInt(saved.playNoScrollPageMs, 1, 60000, 2500);
  settings.historyCount = clampInt(saved.historyCount, 0, Number.MAX_SAFE_INTEGER, 20);
  settings.spreadGap = clampInt(saved.spreadGap, 0, 200, 0);
  settings.stagePadX = clampInt(saved.stagePadX, 0, 400, 0);
  settings.stagePadY = clampInt(saved.stagePadY, 0, 400, 0);
  settings.spreadEqualHeight = saved.spreadEqualHeight === true;
  settings.spreadAlign = normalizeSpreadAlign(saved.spreadAlign);
  settings.minimalistShowSeek = saved.minimalistShowSeek !== false;
  settings.minimalistShowPage = !!saved.minimalistShowPage;
  settings.fullscreenShowSeek = saved.fullscreenShowSeek !== false;
  settings.fullscreenShowPage = saved.fullscreenShowPage !== false;
  settings.fullscreenShowTime = saved.fullscreenShowTime !== false;
  settings.thumbShowIndex = saved.thumbShowIndex !== false;
  settings.thumbShowName = saved.thumbShowName !== false;
  settings.thumbSize = clampInt(saved.thumbSize, THUMB_SIZE_MIN, THUMB_SIZE_MAX, 128);
  // Seed book-dir toggles from page-thumb prefs when upgrading older stores.
  settings.bookDirThumbShowName =
    saved.bookDirThumbShowName !== undefined
      ? saved.bookDirThumbShowName !== false
      : settings.thumbShowName;
  settings.bookDirThumbSize = clampInt(
    saved.bookDirThumbSize ?? settings.thumbSize,
    THUMB_SIZE_MIN,
    THUMB_SIZE_MAX,
    settings.thumbSize,
  );
  settings.chapterRules = resolveChapterRules(saved.chapterRules);
  settings.sidebarWidth = clampInt(saved.sidebarWidth, 200, 2000, 200);
  settings.sidebarOpen = !!saved.sidebarOpen;
  settings.theme = themeKey(settings.theme);
  settings.themeBackgroundColors = normalizeThemeBackgroundColors(
    saved.themeBackgroundColors ?? settings.themeBackgroundColors,
    saved.backgroundColor ?? settings.backgroundColor,
    settings.theme,
  );
  settings.backgroundColor = settings.themeBackgroundColors[settings.theme];
}

export const THUMB_SIZE_MIN = 72;
export const THUMB_SIZE_MAX = 320;

export function scrollStepPx() {
  return Math.max(1, settings.scrollDelta);
}

export function downloadNetworkConfig() {
  return {
    proxyEnabled: settings.proxyEnabled,
    proxyType: settings.proxyType,
    proxyHost: settings.proxyHost,
    proxyPort: settings.proxyPort,
    proxyUser: settings.proxyUser,
    proxyPass: settings.proxyPass,
  };
}

/** Push Settings → Proxy into the Rust process so all ureq egress uses it. */
export async function syncAppNetworkConfig() {
  if (!inTauri()) return;
  try {
    await invoke("set_app_network_config", { network: downloadNetworkConfig() });
  } catch {
    // Ignore when not in a Tauri webview yet.
  }
}

export const shortcutBindings = computed<ShortcutBindingMap>(() =>
  mergeShortcutBindings(DEFAULT_SHORTCUTS, settings.shortcuts),
);

export function shortcutDisplay(action: ShortcutActionId): string {
  return acceleratorToDisplayText(shortcutBindings.value[action]);
}

export function tipWithShortcut(label: string, action: ShortcutActionId): string {
  return titleWithShortcut(label, shortcutBindings.value[action]);
}

function isFixedAccelerator(accel: string): boolean {
  const normalized = normalizeAccelerator(accel);
  if (!normalized) return false;
  return (
    normalized === normalizeAccelerator(FIXED_DEVTOOLS_ACCEL)
    || normalized === normalizeAccelerator(FIXED_LOGS_ACCEL)
    || normalized === "Alt"
    || normalized === "Space"
  );
}

/** True when `accel` is used by another action or a fixed chord (except `action`). */
export function isShortcutAccelOccupied(accel: string, action?: ShortcutActionId): boolean {
  const normalized = normalizeAccelerator(accel);
  if (!normalized || normalized === "Escape") return false;
  if (isFixedAccelerator(normalized)) return true;
  for (const id of Object.keys(shortcutBindings.value) as ShortcutActionId[]) {
    if (action && id === action) continue;
    if (normalizeAccelerator(shortcutBindings.value[id]) === normalized) return true;
  }
  return false;
}

export function setShortcutBinding(action: ShortcutActionId, accel: string): boolean {
  if (!isEditableShortcut(action)) return false;
  const normalized = normalizeAccelerator(accel);
  if (!normalized || normalized === "Escape") return false;
  if (isShortcutAccelOccupied(normalized, action)) return false;
  const next = { ...shortcutBindings.value, [action]: normalized };
  settings.shortcuts = shortcutOverrides(DEFAULT_SHORTCUTS, next);
  return true;
}

export function resetShortcutBindings() {
  settings.shortcuts = {};
}

export function setRenderProfile(profile: RenderProfile) {
  settings.renderProfile = normalizeRenderProfile(profile);
}

/** If neural is selected but runtime/model is gone, fall back to bicubic. */
export async function ensureNeuralRenderReady() {
  if (!isNeuralProfile(settings.renderProfile)) return;
  if (!inTauri()) {
    setRenderProfile("bicubic");
    return;
  }
  if (!ortRuntimeReady.value) {
    setRenderProfile("bicubic");
    return;
  }
  try {
    const id = neuralAssetId(settings.renderProfile);
    const ids = await installedNeuralIds();
    if (!ids.includes(id)) setRenderProfile("bicubic");
  } catch {
    setRenderProfile("bicubic");
  }
}

function scheduleNeuralBook() {
  const book = comic.value;
  void syncNeuralBook({
    enabled: !!book && isNeuralProfile(settings.renderProfile),
    inTauri: inTauri(),
    sessionId: book?.sessionId ?? 0,
    path: book?.path ?? "",
    readSubfolder: settings.readSubfolder,
    pages: book?.pages ?? [],
    focusIndex: logicalToPhysical(pageIndex.value),
    readingMode: settings.readingMode,
    isolateCover: isolateCover.value,
    renderProfile: settings.renderProfile,
    targetSize: settings.neuralTargetSize,
    imageSrc: physicalImageSrc,
  });
}

/** Page-index-only: retarget queue priorities without re-probing the whole book on disk. */
function scheduleNeuralFocus() {
  const book = comic.value;
  if (!book || !isNeuralProfile(settings.renderProfile) || !inTauri()) return;
  setNeuralFocus(logicalToPhysical(pageIndex.value), book.pages.length, {
    readingMode: settings.readingMode,
    isolateCover: isolateCover.value,
  });
}

export function openColorAdjust() {
  colorAdjustOpen.value = true;
}

export function resetColorAdjust() {
  settings.brightness = 100;
  settings.contrast = 100;
  settings.saturation = 100;
}

/** CSS filter for page/scroll surfaces; identity when all at 100. */
export function pageColorFilter(): string {
  const b = normalizeColorPercent(settings.brightness) / 100;
  const c = normalizeColorPercent(settings.contrast) / 100;
  const s = normalizeColorPercent(settings.saturation) / 100;
  if (b === 1 && c === 1 && s === 1) return "none";
  return `brightness(${b}) contrast(${c}) saturate(${s})`;
}

/** When true, theme/locale came from another reader — apply locally, do not rebroadcast. */
let suppressPeerUiBroadcast = false;
/** When true, settings watch must not schedule persist (peer reload / internal sync). */
let suppressSettingsPersist = false;
/** False until `start()` finishes store hydrate — theme watch must not persist before then. */
let ready = false;
/** Drops stale theme persist/notify when theme flips again before the prior write finishes. */
let themeSyncEpoch = 0;

watch(
  () => settings.theme,
  (theme) => {
    const next = themeKey(theme);
    if (theme !== next) {
      settings.theme = next;
      return;
    }
    applyDocumentTheme(next);
    if (inTauri()) {
      void getCurrentWindow().setTheme(next).catch(() => {});
    }
    // Restore the active theme's canvas only — never stash here.
    // Stashing the leaving theme is done in `setTheme(..., { swapCanvas: true })`
    // (user toggle / peer chrome sync), not during `applySettings` restore.
    settings.backgroundColor = normalizeHexColor(
      settings.themeBackgroundColors[next] ?? settings.backgroundColor,
      canvasColor[next],
    );
    settings.themeBackgroundColors[next] = settings.backgroundColor;
    if (!ready || suppressPeerUiBroadcast) return;
    const epoch = ++themeSyncEpoch;
    // Persist first — other processes pick up theme via reader.json watch.
    void (async () => {
      await persistSettings();
      if (epoch !== themeSyncEpoch) return;
      if (inTauri()) {
        try {
          await invoke("patch_reader_store_key", { key: STORE_KEY_THEME, value: next });
        } catch {
          // persistSettings already attempted; merge is a safety net
        }
      }
    })();
  },
  { immediate: true },
);

// Keep the active theme slot in sync when the user edits 设置 → 阅读 → 背景色.
watch(
  () => settings.backgroundColor,
  (background) => {
    const theme = themeKey(settings.theme);
    const next = normalizeHexColor(background, canvasColor[theme]);
    if (settings.themeBackgroundColors[theme] !== next) {
      settings.themeBackgroundColors[theme] = next;
    }
    if (background !== next) settings.backgroundColor = next;
  },
);

// Settings-only: hide upscale shimmer nodes via a root class (no neural logic).
watch(
  () => settings.neuralShimmer,
  (on) => {
    document.documentElement.classList.toggle("neural-shimmer-off", on === false);
  },
  { immediate: true },
);

/**
 * Apply UI theme. Pass `swapCanvas: true` for user/peer toggles so the leaving
 * theme's reading background is stashed before the slot for `next` is restored.
 * Store restore (`applySettings`) assigns `settings.theme` directly — no stash.
 */
export function setTheme(next: ThemeName, opts?: { swapCanvas?: boolean }) {
  const target = themeKey(next);
  const prev = themeKey(settings.theme);
  if (opts?.swapCanvas && prev !== target) {
    settings.themeBackgroundColors[prev] = normalizeHexColor(
      settings.backgroundColor,
      canvasColor[prev],
    );
  }
  settings.theme = target;
}

export function toggleTheme() {
  setTheme(settings.theme === "light" ? "dark" : "light", { swapCanvas: true });
}

export function toggleMinimalist() {
  settings.minimalist = !settings.minimalist;
}
export const history = ref<HistoryItem[]>([]);
/** `reader.json` view prefs used when opening a comic that is not in history. */
let defaultComicView: ComicViewPrefs | null = null;
/** When false, startup skips the most recent file. Closing a file clears this; opening one sets it. */
let resumeSession = true;
export const comic = ref<Comic | null>(null);
export const pageIndex = ref(0);
export type PageRotation = 0 | 90 | 180 | 270;
/** Cumulative spin degrees (may briefly hit ±360) so full-turn steps can animate forward. */
export const pageSpins = reactive<Record<number, number>>({});
/** Physical pages snapping 360→0 without CSS transition. */
export const pageSpinSnap = reactive<Record<number, boolean>>({});
export const rotateGuide = ref(false);
export const scrollOffset = ref(0);
/** Logical page that `scrollOffset` was measured on. `-1` means the offset is unused. */
let scrollOffsetPage = -1;

/** Record which page the current in-page scroll fraction belongs to. */
export function noteScrollOffsetPage(index: number) {
  scrollOffsetPage = index;
}

/** In-page scroll fraction, only when it still belongs to `index`. */
export function scrollOffsetForPage(index: number): number {
  if (scrollOffsetPage !== index) return 0;
  return clampOffset(scrollOffset.value);
}

/** Matches `.page-rotate { transition: transform 0.22s ease }`. */
const SPIN_TRANSITION_MS = 220;
const pendingSpinWrap = new Map<number, number>();

function normalizeRotation(degrees: number): PageRotation {
  const deg = ((degrees % 360) + 360) % 360;
  if (deg === 90 || deg === 180 || deg === 270) return deg;
  return 0;
}

function isFullTurnSpin(degrees: number): boolean {
  return degrees !== 0 && degrees % 360 === 0;
}

function clearSpinWrap(physical: number) {
  const timer = pendingSpinWrap.get(physical);
  if (timer != null) {
    window.clearTimeout(timer);
    pendingSpinWrap.delete(physical);
  }
  if (physical in pageSpinSnap) delete pageSpinSnap[physical];
}

function scheduleSpinWrapReset(physical: number) {
  clearSpinWrap(physical);
  const reduced =
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const delay = reduced ? 0 : SPIN_TRANSITION_MS;
  const timer = window.setTimeout(() => {
    pendingSpinWrap.delete(physical);
    const spin = pageSpins[physical] ?? 0;
    if (!isFullTurnSpin(spin)) return;
    pageSpinSnap[physical] = true;
    delete pageSpins[physical];
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        if (pageSpinSnap[physical]) delete pageSpinSnap[physical];
      });
    });
  }, delay);
  pendingSpinWrap.set(physical, timer);
}

function applyRotateStep(logical: number, delta: 90 | -90) {
  const physical = logicalToPhysical(logical);
  clearSpinWrap(physical);
  let current = getPageSpin(logical);
  // Full turn still pending reset — treat as 0 so the next step doesn't overshoot.
  if (isFullTurnSpin(current)) current = 0;
  const next = current + delta;
  pageSpins[physical] = next;
  if (isFullTurnSpin(next)) scheduleSpinWrapReset(physical);
}

export function getPageSpin(logical: number) {
  return pageSpins[logicalToPhysical(logical)] ?? 0;
}

export function isPageSpinSnap(logical: number): boolean {
  return !!pageSpinSnap[logicalToPhysical(logical)];
}

export function getPageRotation(logical: number): PageRotation {
  return normalizeRotation(getPageSpin(logical));
}

export function setPageRotation(logical: number, rotation: PageRotation) {
  const physical = logicalToPhysical(logical);
  clearSpinWrap(physical);
  const current = getPageSpin(logical);
  const normalized = normalizeRotation(current);
  let delta = rotation - normalized;
  if (delta > 180) delta -= 360;
  if (delta < -180) delta += 360;
  const next = current + delta;
  if (next === 0) {
    if (physical in pageSpins) delete pageSpins[physical];
    return;
  }
  pageSpins[physical] = next;
  if (isFullTurnSpin(next)) scheduleSpinWrapReset(physical);
}

export function rotatePageClockwise(logical = pageIndex.value) {
  applyRotateStep(logical, 90);
}

export function rotatePageCounterClockwise(logical = pageIndex.value) {
  applyRotateStep(logical, -90);
}

export function clearPageRotations() {
  for (const physical of [...pendingSpinWrap.keys()]) clearSpinWrap(physical);
  for (const key of Object.keys(pageSpins)) delete pageSpins[Number(key)];
  for (const key of Object.keys(pageSpinSnap)) delete pageSpinSnap[Number(key)];
}

export function rotatedSize(width: number, height: number, rotation: PageRotation) {
  if (rotation === 90 || rotation === 270) return { width: height, height: width };
  return { width, height };
}

export function rotationSwapped(rotation: PageRotation) {
  return rotation === 90 || rotation === 270;
}
export const zoom = computed(() => settings.zoom);
export type SettingsTabId =
  | "general"
  | "reading"
  | "neural"
  | "translate"
  | "proxy"
  | "system";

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

/** Bumped to ask ThumbnailsView to scroll the current page into view center. */
export const thumbLocateRequest = ref(0);

export function locateCurrentThumbnail() {
  if (!thumbnailsOpen.value || pageCount.value <= 0) return;
  thumbLocateRequest.value += 1;
}

/** True when the open comic appears in the current bookDir listing. */
export const bookDirHasCurrent = ref(false);
/** Bumped to ask BookDirView to scroll the current comic into view. */
export const bookDirLocateRequest = ref(0);
/** True while BookDirView is showing a comic's pages to pick a cover. */
export const bookDirCoverPickActive = ref(false);
/** True while cover pick is extracting/rasterizing a book that has no comic-cache yet. */
export const bookDirCoverPickOpening = ref(false);
/** Bumped to leave the cover-picker list and return to the directory listing. */
export const bookDirCoverPickExitRequest = ref(0);

export function locateCurrentBookDirItem() {
  if (!bookDirOpen.value || !bookDirHasCurrent.value) return;
  if (bookDirCoverPickActive.value) {
    bookDirCoverPickExitRequest.value += 1;
  }
  bookDirLocateRequest.value += 1;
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

export function clearOcrRegions() {
  for (const key of Object.keys(ocrRegionsByPage)) delete ocrRegionsByPage[Number(key)];
}

function pageHasOcrResult(logical: number) {
  return Object.prototype.hasOwnProperty.call(ocrRegionsByPage, logicalToPhysical(logical));
}

/** OCR regions for a logical page (clipped into half-local 0–1 when split). */
export function ocrRegionsForLogical(logical: number): OcrRegion[] {
  const physical = logicalToPhysical(logical);
  const half = halfOf(logical);
  const regions = ocrRegionsByPage[physical] ?? [];
  if (half === "full") return regions;
  const out: OcrRegion[] = [];
  for (const region of regions) {
    const box = clipRegionToHalf(region, half);
    if (!box) continue;
    out.push({ ...region, ...box });
  }
  return out;
}

export function setSplitDoublePages(on: boolean) {
  const next = !!on;
  const from = splitDoublePages.value;
  if (from === next) return;
  const dir = modeFit().direction;
  const remapped = remapLogicalIndex(pageIndex.value, from, next, dir);
  splitDoublePages.value = next;
  setIndex(remapped, settings.readingMode === "scroll");
}

/** Scroll-mode pages intersecting the viewport (partial counts). Cleared when leaving scroll. */
export const scrollViewportPages = ref<number[]>([]);

/**
 * When false, scroll-mode heavy work should wait: classic resample, Anime4K,
 * neural upscale kicks, and OCR/translate. ScrollView clears this on motion
 * and sets it true after settle.
 */
export const scrollResampleReady = ref(true);
const SCROLL_RESAMPLE_SETTLE_MS = 140;
let scrollResampleTimer = 0;

/** Call on scroll / glide activity so expensive work waits until motion stops. */
export function markScrollMotion() {
  if (settings.readingMode !== "scroll") return;
  if (scrollResampleReady.value) scrollResampleReady.value = false;
  window.clearTimeout(scrollResampleTimer);
  scrollResampleTimer = window.setTimeout(() => {
    scrollResampleReady.value = true;
    // Decide cancel vs keep only after settle (small nudge may not change page).
    resyncTranslateKeepingInflight();
  }, SCROLL_RESAMPLE_SETTLE_MS);
}

let ocrEnsureGen = 0;
let ocrEnsureRunning = false;
/** Re-scan targets after the current in-flight page finishes (do not cancel it). */
let ocrEnsureQueued = false;
/** Page index currently inside OCR/translate; null when idle. */
export const ocrRunningIndex = ref<number | null>(null);

function ocrPagesEqual(a: number[], b: number[] | undefined) {
  if (!b || a.length !== b.length) return false;
  return a.every((page, i) => page === b[i]);
}

/** Drop in-flight OCR/translate so a page turn can start the new page immediately. */
function cancelInFlightOcr() {
  const hadWork =
    ocrEnsureRunning || ocrEnsureQueued || ocrBusy.value || ocrRunningIndex.value != null;
  ocrEnsureGen += 1;
  ocrEnsureRunning = false;
  ocrEnsureQueued = false;
  ocrRunningIndex.value = null;
  ocrBusy.value = false;
  // Always bump gen so late results drop; only log/invoke when something was running.
  if (!hadWork) return;
  console.info("[ocr]", "cancel");
  if (inTauri()) {
    void invoke("cancel_ocr_translate").catch(() => {});
  }
}

/** Dedupe logical indexes that share one physical page (OCR runs once per source image). */
function uniqueLogicalByPhysical(logicals: number[]): number[] {
  const seen = new Set<number>();
  const out: number[] = [];
  for (const logical of logicals) {
    const physical = logicalToPhysical(logical);
    if (seen.has(physical)) continue;
    seen.add(physical);
    out.push(logical);
  }
  return out;
}

/** Build the next OCR/translate work list (priority-ranked; batch only when book pre-translate is on). */
function collectTranslateQueue(): number[] {
  const count = pageCount.value;
  if (count <= 0) return [];
  const view =
    translationTargetPages.value.length > 0
      ? translationTargetPages.value
      : [pageIndex.value];
  const near = nearFocusTranslatePages(
    pageIndex.value,
    count,
    settings.readingMode,
    isolateCover.value,
  );
  // Off: current view + neighbor spreads (same idea as neural when book pre-upscale is off).
  // On: whole book, ranked by priority.
  const candidates = settings.translation.bookPreTranslate
    ? Array.from({ length: count }, (_, index) => index)
    : [...new Set([...view, ...near])];
  const pending = uniqueLogicalByPhysical(
    candidates.filter((index) => !pageHasOcrResult(index)),
  );
  const ranked = rankTranslatePages(
    pending,
    pageIndex.value,
    count,
    settings.readingMode,
    isolateCover.value,
  );
  // Scroll viewport pages may span more than focus±1; keep them ahead of batch.
  if (settings.readingMode === "scroll") {
    const inView = new Set(view.map((i) => logicalToPhysical(i)));
    return [
      ...ranked.filter((i) => inView.has(logicalToPhysical(i))),
      ...ranked.filter((i) => !inView.has(logicalToPhysical(i))),
    ];
  }
  return ranked;
}

/** Live set that should not cancel an in-flight page when still overlapping. */
function translateKeepSet(): number[] {
  const count = pageCount.value;
  if (settings.translation.bookPreTranslate) {
    const pending: number[] = [];
    for (let index = 0; index < count; index += 1) {
      const physical = logicalToPhysical(index);
      if (!pageHasOcrResult(index) || ocrRunningIndex.value === physical) pending.push(index);
    }
    return uniqueLogicalByPhysical(pending);
  }
  const view =
    translationTargetPages.value.length > 0
      ? translationTargetPages.value
      : [pageIndex.value];
  const near = nearFocusTranslatePages(
    pageIndex.value,
    count,
    settings.readingMode,
    isolateCover.value,
  );
  return uniqueLogicalByPhysical([...new Set([...view, ...near])]);
}

/**
 * After scroll settle (or a non-scroll target change): cancel in-flight OCR only
 * when it left the keep set; otherwise let it finish and queue a resync.
 */
function resyncTranslateKeepingInflight() {
  if (!ocrEnabled.value) return;
  if (ocrBusy.value || ocrEnsureRunning) {
    const inflight = ocrRunningIndex.value;
    const keep = translateKeepSet();
    if (
      inflight != null &&
      keep.some((logical) => logicalToPhysical(logical) === inflight)
    ) {
      ocrEnsureQueued = true;
      return;
    }
    // Book pre-translate: never cancel a still-needed page on viewport churn.
    if (
      settings.translation.bookPreTranslate &&
      inflight != null &&
      !Object.prototype.hasOwnProperty.call(ocrRegionsByPage, inflight)
    ) {
      ocrEnsureQueued = true;
      return;
    }
    cancelInFlightOcr();
  }
  void ensureShownPagesTranslated();
}

/** Target / focus changed: cancel only if the in-flight page left the keep set. */
function onTranslationTargetsChanged(pages: number[], prev: number[] | undefined) {
  if (!ocrEnabled.value) return;
  if (ocrPagesEqual(pages, prev)) return;
  // Viewport churn during scroll: one pass after settle (see markScrollMotion).
  if (settings.readingMode === "scroll" && !scrollResampleReady.value) {
    ocrEnsureQueued = true;
    return;
  }
  resyncTranslateKeepingInflight();
}

function scheduleTranslateBookResync() {
  if (!ocrEnabled.value) return;
  if (settings.readingMode === "scroll" && !scrollResampleReady.value) {
    ocrEnsureQueued = true;
    return;
  }
  if (ocrBusy.value || ocrEnsureRunning) {
    ocrEnsureQueued = true;
    return;
  }
  void ensureShownPagesTranslated();
}

export function ocrReadinessContext(): OcrReadinessContext {
  return {
    installedAssetIds: installedOcrIds.value,
    runtimeReady: ortRuntimeReady.value,
  };
}

/** True when the selected OCR + detector (+ refine/aux) packs are ready. */
export function canEnableTranslation(): boolean {
  if (!inTauri()) return true;
  return isTranslationPipelineReady(
    {
      ocrEngine: normalizeOcrEngineId(settings.translation.ocrEngine),
      textDetector: normalizeTextDetectorId(settings.translation.textDetector),
      enableAuxYolo: settings.translation.enableAuxYolo,
      enableSaberYoloRefine: settings.translation.enableSaberYoloRefine,
    },
    ocrReadinessContext(),
  );
}

export async function refreshTranslationPrereqs() {
  if (!inTauri()) {
    ortRuntimeReady.value = true;
    installedOcrIds.value = [];
    await ensureNeuralRenderReady();
    return;
  }
  try {
    const [status, ids] = await Promise.all([
      neuralRuntimeStatus(),
      installedOcrAssetIds(),
    ]);
    ortRuntimeReady.value = !!status.ready;
    installedOcrIds.value = ids;
  } catch {
    ortRuntimeReady.value = false;
  }
  const engine = normalizeOcrEngineId(settings.translation.ocrEngine);
  if (engine !== settings.translation.ocrEngine) {
    settings.translation.ocrEngine = engine;
  }
  if (ocrEnabled.value && !canEnableTranslation()) {
    ocrEnabled.value = false;
    cancelInFlightOcr();
  }
  await ensureNeuralRenderReady();
}

/** Toggle translation mode (overlay + auto OCR for the current view). */
export async function toggleTranslationMode() {
  if (!comic.value) return;
  if (ocrEnabled.value) {
    // Cancel in-flight OCR/translate.
    ocrEnabled.value = false;
    cancelInFlightOcr();
    return;
  }
  await refreshTranslationPrereqs();
  if (!canEnableTranslation()) {
    notifyWarning(i18n.global.t("translationUnavailable"));
    ocrAssetsOpen.value = true;
    return;
  }
  ocrEnabled.value = true;
  // Fresh pass so geometry fixes / cache bumps are applied.
  clearOcrRegions();
  await ensureShownPagesTranslated();
}

/** Force re-OCR + translate the current page (keeps translation mode on). */
export async function retranslateCurrentPage(index = pageIndex.value) {
  if (!comic.value) return;
  await refreshTranslationPrereqs();
  if (!canEnableTranslation()) {
    notifyWarning(i18n.global.t("translationUnavailable"));
    ocrAssetsOpen.value = true;
    return;
  }
  ocrEnabled.value = true;
  if (ocrBusy.value || ocrEnsureRunning) {
    cancelInFlightOcr();
  }
  delete ocrRegionsByPage[logicalToPhysical(index)];
  await runOcrTranslate(index, { quietEmpty: false, forceRefresh: true });
}

/** OCR + translate for the current view, and the rest of the book when pre-translate is on. */
export async function ensureShownPagesTranslated() {
  if (!ocrEnabled.value || !comic.value) return;
  if (settings.readingMode === "scroll" && !scrollResampleReady.value) {
    ocrEnsureQueued = true;
    return;
  }
  if (ocrEnsureRunning) {
    ocrEnsureQueued = true;
    return;
  }
  const gen = ocrEnsureGen;
  ocrEnsureRunning = true;
  ocrBusy.value = true;
  try {
    do {
      ocrEnsureQueued = false;
      if (!ocrEnabled.value || gen !== ocrEnsureGen) return;
      const pages = collectTranslateQueue();
      for (const index of pages) {
        if (!ocrEnabled.value || gen !== ocrEnsureGen) return;
        if (pageHasOcrResult(index)) continue;
        // Without book pre-translate, drop pages that left current+neighbor set mid-loop.
        if (!settings.translation.bookPreTranslate && !translateKeepSet().includes(index)) {
          continue;
        }
        await runOcrTranslateInner(index, { quietEmpty: true }, gen);
        if (gen !== ocrEnsureGen) return;
        // Re-rank after each page when book mode may have shifted focus.
        if (ocrEnsureQueued) break;
      }
    } while (ocrEnsureQueued && gen === ocrEnsureGen && ocrEnabled.value);
  } finally {
    if (gen === ocrEnsureGen) {
      ocrEnsureRunning = false;
      ocrBusy.value = false;
      ocrRunningIndex.value = null;
      if (ocrEnsureQueued && ocrEnabled.value) {
        ocrEnsureQueued = false;
        void ensureShownPagesTranslated();
      }
    }
  }
}

type RunOcrOptions = {
  /** Skip empty-result toast (used by auto translate). */
  quietEmpty?: boolean;
  /** Bypass disk OCR cache and re-run recognition. */
  forceRefresh?: boolean;
};

/** Core OCR + translate for one logical page (stores results under the physical index). */
async function runOcrTranslateInner(
  logical: number,
  options: RunOcrOptions,
  gen: number,
): Promise<void> {
  const current = comic.value;
  if (!current) return;
  const physical = logicalToPhysical(logical);
  const sourceLang = settings.translation.sourceLang || "auto";
  const ocrEngine = normalizeOcrEngineId(settings.translation.ocrEngine);
  // Skip no-op writes to avoid re-entering the OCR clear watch.
  const required = requiredOcrAssetIdsForEngine(ocrEngine);
  if (required.length) {
    const installed = new Set(await installedOcrAssetIds());
    const missing = required.filter((id) => !installed.has(id));
    if (missing.length) {
      notifyWarning(i18n.global.t("ocrModelsRequired"));
      ocrAssetsOpen.value = true;
      // Mark attempted so auto-translate does not spam.
      ocrRegionsByPage[physical] = [];
      return;
    }
  }
  if (gen !== ocrEnsureGen || !ocrEnabled.value) return;
  ocrEnabled.value = true;
  ocrRunningIndex.value = physical;
  try {
    if (!inTauri()) {
      if (gen !== ocrEnsureGen || !ocrEnabled.value) return;
      ocrRegionsByPage[physical] = [
        {
          id: "demo-1",
          x: 0.12,
          y: 0.18,
          w: 0.28,
          h: 0.12,
          text: "デモ",
          translation: "演示",
        },
      ];
      return;
    }
    const result = await invoke<OcrPageResult>("ocr_translate_page", {
      args: {
        sessionId: current.sessionId,
        index: physical,
        sourceLang,
        ocrEngine,
        settings: settings.translation,
        forceRefresh: !!options.forceRefresh,
      },
    });
    if (gen !== ocrEnsureGen || !ocrEnabled.value) return;
    const detectorParts = [result.textDetector || settings.translation.textDetector || "off"];
    if (result.auxYolo ?? settings.translation.enableAuxYolo) detectorParts.push("aux-yolo");
    if (result.saberYoloRefine ?? settings.translation.enableSaberYoloRefine) {
      detectorParts.push("saber-yolo-refine");
    }
    const priority = translatePriorityForIndex(
      logical,
      pageIndex.value,
      pageCount.value,
      settings.readingMode,
      isolateCover.value,
    );
    console.info(
      "[ocr]",
      JSON.stringify({
        engine: result.engine,
        textDetector: detectorParts.join("+"),
        sourceLang: result.sourceLang || sourceLang,
        targetLang: result.targetLang || settings.translation.targetLang,
        translationProvider: result.translationProvider || settings.translation.provider,
        imagePath: result.imagePath || "",
        cached: result.cached,
        regionCount: result.regions.length,
        priority: priority >= TRANSLATE_PRIORITY_BATCH ? "batch" : priority,
        regions: result.regions,
      }),
    );
    ocrRegionsByPage[physical] = result.regions;
    if (result.translationError) {
      notifyWarning(formatTranslationError(result.translationError));
    } else if (!result.regions.length && !options.quietEmpty) {
      notifyInfo(i18n.global.t("ocrEmpty"));
    }
  } catch (error) {
    if (gen !== ocrEnsureGen || !ocrEnabled.value) return;
    const message = String(error);
    // Page turn / mode off — do not toast or mark the page as empty.
    if (message.includes("OCR_CANCELLED") || /cancelled/i.test(message)) {
      console.info("[ocr]", "cancelled");
      return;
    }
    // Record empty result so auto-translate / watchers do not retry forever.
    ocrRegionsByPage[physical] = [];
    if (message.includes("OCR_MODELS_REQUIRED")) {
      notifyWarning(i18n.global.t("ocrModelsRequired"));
      ocrAssetsOpen.value = true;
    } else if (isTranslationErrorCode(message)) {
      notifyError(formatTranslationError(message));
    } else {
      notifyError(message);
    }
  } finally {
    if (ocrRunningIndex.value === physical) ocrRunningIndex.value = null;
  }
}

/** OCR + translate for one page. Enables translation mode unless cancelled by preflight. */
export async function runOcrTranslate(index = pageIndex.value, options: RunOcrOptions = {}) {
  const current = comic.value;
  if (!current) return;
  // Another page's job still marked busy → treat as superseded (caller should cancel first).
  if (ocrBusy.value) return;
  const gen = ocrEnsureGen;
  ocrBusy.value = true;
  try {
    await runOcrTranslateInner(index, options, gen);
  } finally {
    if (gen === ocrEnsureGen) ocrBusy.value = false;
  }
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

const PASSWORD_REQUIRED = "password_required";
const PASSWORD_INCORRECT = "password_incorrect";
/** Legacy tokens kept so older builds / cached backends still prompt. */
const LEGACY_PASSWORD_REQUIRED = "pdf_password_required";
const LEGACY_PASSWORD_INCORRECT = "pdf_password_incorrect";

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

function askFilePassword(wrong: boolean): Promise<FilePasswordPromptResult | null> {
  return new Promise((resolve) => {
    const previous = filePasswordPrompt.value;
    if (previous) previous.resolve(null);
    filePasswordPrompt.value = { wrong, resolve };
  });
}

function isPasswordIncorrect(message: string) {
  return message === PASSWORD_INCORRECT || message === LEGACY_PASSWORD_INCORRECT;
}

function isPasswordError(message: string) {
  return (
    message === PASSWORD_REQUIRED ||
    message === PASSWORD_INCORRECT ||
    message === LEGACY_PASSWORD_REQUIRED ||
    message === LEGACY_PASSWORD_INCORRECT
  );
}
export const extracting = ref(false);
export const extractDone = ref(0);
export const extractTotal = ref(0);
/** Pages written during extract/rasterize (out-of-order capable). */
export const extractReadyFlags = ref<boolean[]>([]);
export const extractRunningIndex = ref<number | null>(null);
let extractPriorityTimer = 0;
export const measuring = ref(false);
export const measureDone = ref(0);
export const measureTotal = ref(0);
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
/** Treat each source image as two half-pages; restored from the comic's history view. */
export const splitDoublePages = ref(false);
/** Show cover alone in double-page mode; restored from the comic's history view. */
export const isolateCover = ref(false);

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

export function setIsolateCover(on: boolean) {
  const next = !!on;
  if (isolateCover.value === next) return;
  isolateCover.value = next;
  setIndex(pageIndex.value, settings.readingMode === "scroll");
}
export const dropping = ref(false);
export const clock = ref("");
export const about = ref<AboutInfo | null>(null);

export const physicalPageCount = computed(() => comic.value?.pages.length ?? 0);
export const pageCount = computed(() =>
  logicalPageCount(physicalPageCount.value, splitDoublePages.value),
);

/** Layout sizes for logical pages (half width when split). */
export const logicalPageSizes = computed(() => {
  const pages = comic.value?.pages ?? [];
  const split = splitDoublePages.value;
  const direction = modeFit().direction;
  if (!split) {
    return pages.map((page) => ({
      width: page.width,
      height: page.height,
      name: page.name,
      relPath: page.relPath,
    }));
  }
  const out: { width: number; height: number; name: string; relPath?: string }[] = [];
  for (let logical = 0; logical < pages.length * 2; logical += 1) {
    const page = pages[physicalPageIndex(logical, true)]!;
    const half = pageHalf(logical, true, direction);
    const leftW = page.width > 0 ? Math.floor(page.width / 2) : 0;
    const rightW = page.width > 0 ? page.width - leftW : 0;
    const width = half === "left" ? leftW : rightW;
    out.push({
      width,
      height: page.height,
      name: page.name,
      relPath: page.relPath,
    });
  }
  return out;
});

export function readingDirection() {
  return modeFit().direction;
}

export function logicalToPhysical(logical: number) {
  return physicalPageIndex(logical, splitDoublePages.value);
}

export function halfOf(logical: number): PageHalf {
  return pageHalf(logical, splitDoublePages.value, modeFit().direction);
}

export function physicalImageSrc(physical: number): string {
  if (!comic.value) return "";
  return pageUrl(comic.value.protocolOrigin, comic.value.sessionId, physical);
}

export const shownPages = computed(() =>
  pageCount.value <= 0
    ? []
    : spreadIndexes(pageIndex.value, pageCount.value, settings.readingMode, isolateCover.value),
);
/** Pages that should be OCR'd for the current view (dual spread / scroll viewport / single). */
export const translationTargetPages = computed(() => {
  if (pageCount.value <= 0) return [] as number[];
  if (settings.readingMode === "scroll") {
    const pages = scrollViewportPages.value;
    if (pages.length > 0) return [...pages].sort((a, b) => a - b);
    return [Math.max(0, Math.min(pageCount.value - 1, pageIndex.value))];
  }
  return spreadIndexes(
    pageIndex.value,
    pageCount.value,
    settings.readingMode,
    isolateCover.value,
  );
});

function translateSeekColor(logical: number): string {
  const physical = logicalToPhysical(logical);
  if (ocrRunningIndex.value === physical) return "var(--translate-running)";
  if (pageHasOcrResult(logical)) return "var(--translate-done)";
  return "";
}

/** Seek-bar segments for translation progress (purple done / pink running). */
export const translationSeekGradient = computed(() => {
  if (!ocrEnabled.value) return "none";
  const n = pageCount.value;
  if (n <= 0) return "none";
  // Touch reactive map so overlay updates as pages finish.
  void Object.keys(ocrRegionsByPage).length;
  void ocrRunningIndex.value;
  type Seg = { start: number; end: number; color: string };
  const segs: Seg[] = [];
  let i = 0;
  while (i < n) {
    const color = translateSeekColor(i);
    if (!color) {
      i += 1;
      continue;
    }
    let end = i + 1;
    while (end < n && translateSeekColor(end) === color) {
      end += 1;
    }
    segs.push({ start: i, end, color });
    i = end;
  }
  if (!segs.length) return "none";
  const pct = (index: number) => {
    if (n <= 1) return index <= 0 ? 0 : 100;
    return Math.min(100, (index / (n - 1)) * 100);
  };
  const parts: string[] = [];
  let cursor = 0;
  for (const seg of segs) {
    if (seg.start > cursor) {
      parts.push(`transparent ${pct(cursor)}%`, `transparent ${pct(seg.start)}%`);
    }
    parts.push(`${seg.color} ${pct(seg.start)}%`, `${seg.color} ${pct(seg.end)}%`);
    cursor = seg.end;
  }
  if (cursor < n) {
    parts.push(`transparent ${pct(cursor)}%`, "transparent 100%");
  }
  return `linear-gradient(to right, ${parts.join(", ")})`;
});

function extractSeekColor(logical: number): string {
  const physical = logicalToPhysical(logical);
  if (extractRunningIndex.value === physical) return "var(--extract-running)";
  if (extractReadyFlags.value[physical]) return "var(--extract-done)";
  return "";
}

/** Seek-bar segments for extract / PDF rasterize (warning done / lighter running). */
export const extractSeekGradient = computed(() => {
  if (!extracting.value && extractDone.value >= extractTotal.value && extractTotal.value > 0) {
    return "none";
  }
  if (!extracting.value && extractTotal.value <= 0) return "none";
  const n = pageCount.value;
  if (n <= 0) return "none";
  void extractReadyFlags.value;
  void extractRunningIndex.value;
  type Seg = { start: number; end: number; color: string };
  const segs: Seg[] = [];
  let i = 0;
  while (i < n) {
    const color = extractSeekColor(i);
    if (!color) {
      i += 1;
      continue;
    }
    let end = i + 1;
    while (end < n && extractSeekColor(end) === color) {
      end += 1;
    }
    segs.push({ start: i, end, color });
    i = end;
  }
  if (!segs.length) return "none";
  const pct = (index: number) => {
    if (n <= 1) return index <= 0 ? 0 : 100;
    return Math.min(100, (index / (n - 1)) * 100);
  };
  const parts: string[] = [];
  let cursor = 0;
  for (const seg of segs) {
    if (seg.start > cursor) {
      parts.push(`transparent ${pct(cursor)}%`, `transparent ${pct(seg.start)}%`);
    }
    parts.push(`${seg.color} ${pct(seg.start)}%`, `${seg.color} ${pct(seg.end)}%`);
    cursor = seg.end;
  }
  if (cursor < n) {
    parts.push(`transparent ${pct(cursor)}%`, "transparent 100%");
  }
  return `linear-gradient(to right, ${parts.join(", ")})`;
});

export const showExtractBar = computed(
  () => extracting.value || (extractTotal.value > 0 && extractDone.value < extractTotal.value),
);

function resetExtractProgress(total = 0) {
  extractDone.value = 0;
  extractTotal.value = total;
  extractRunningIndex.value = null;
  extractReadyFlags.value = total > 0 ? Array.from({ length: total }, () => false) : [];
}

function scheduleExtractPriority() {
  if (!extracting.value || !comic.value || !inTauri()) return;
  window.clearTimeout(extractPriorityTimer);
  extractPriorityTimer = window.setTimeout(() => {
    void pushExtractPriority();
  }, 40);
}

async function pushExtractPriority() {
  const book = comic.value;
  if (!book || !extracting.value || !inTauri()) return;
  const focus = translationTargetPages.value;
  const count = book.pages.length;
  const pages: number[] = [];
  const seen = new Set<number>();
  const push = (index: number) => {
    if (index < 0 || index >= count || seen.has(index)) return;
    seen.add(index);
    pages.push(index);
  };
  // Visible spread first, then radiate outward (forward before backward):
  // e.g. focus 50 → 50, 51, 49, 52, 48, …
  for (const index of focus) push(logicalToPhysical(index));
  if (!pages.length) push(logicalToPhysical(pageIndex.value));
  const lo = pages.reduce(
    (a, b) => Math.min(a, b),
    pages[0] ?? logicalToPhysical(pageIndex.value),
  );
  const hi = pages.reduce(
    (a, b) => Math.max(a, b),
    pages[0] ?? logicalToPhysical(pageIndex.value),
  );
  for (let distance = 1; seen.size < count; distance++) {
    const before = pages.length;
    push(hi + distance);
    push(lo - distance);
    if (pages.length === before) break;
  }
  try {
    await invoke("set_extract_priority", { sessionId: book.sessionId, pages });
  } catch {
    // Extract may have finished between schedule and invoke.
  }
}

/** Spread page numbers in on-screen left-to-right order. Right-open reverses the pair. */
function visualPageOrder(indexes: number[]): number[] {
  if (indexes.length > 1 && modeFit().direction === "rtl") return [...indexes].reverse();
  return indexes;
}

export const pageCurrentLabel = computed(() => {
  const pages = visualPageOrder(shownPages.value).map((page) => page + 1);
  if (pages.length > 0) return pages.join(",");
  return "0";
});
export const pageLabel = computed(() => `${pageCurrentLabel.value} / ${pageCount.value}`);
export const progressIndex = computed(() => {
  const pages = shownPages.value;
  return pages[pages.length - 1] ?? pageIndex.value;
});
export const measureProgress = computed(() => {
  if (measureTotal.value <= 0) return "0%";
  return `${(measureDone.value / measureTotal.value) * 100}%`;
});
export const showMeasureBar = computed(() => {
  if (settings.readingMode !== "scroll") return false;
  if (!comic.value || measureTotal.value <= 0) return false;
  if (measuring.value) return true;
  return measureDone.value > 0 && measureDone.value < measureTotal.value;
});

function pagesNeedMeasure(pages: PageInfo[]) {
  return pages.some((page) => !(page.width > 0 && page.height > 0));
}

function countedMeasured(pages: PageInfo[]) {
  return pages.reduce((sum, page) => sum + (page.width > 0 && page.height > 0 ? 1 : 0), 0);
}

const measureInflight = new Set<number>();

function pageReadyToMeasure(physical: number) {
  if (!extracting.value) return true;
  return !!extractReadyFlags.value[physical];
}

function neededMeasurePhysicals(): number[] {
  const count = pageCount.value;
  if (count <= 0) return [];
  const logicals = new Set<number>();
  const addSpread = (index: number) => {
    for (const page of spreadIndexes(
      index,
      count,
      settings.readingMode,
      isolateCover.value,
    )) {
      logicals.add(page);
    }
  };
  if (settings.readingMode === "scroll") {
    const view = translationTargetPages.value;
    const lo = view.length ? Math.min(...view) : pageIndex.value;
    const hi = view.length ? Math.max(...view) : pageIndex.value;
    for (let index = Math.max(0, lo - 2); index <= Math.min(count - 1, hi + 2); index += 1) {
      logicals.add(index);
    }
  } else {
    const shown = spreadIndexes(
      pageIndex.value,
      count,
      settings.readingMode,
      isolateCover.value,
    );
    if (!shown.length) return [];
    addSpread(pageIndex.value);
    const first = shown[0]!;
    const last = shown[shown.length - 1]!;
    if (first > 0) addSpread(first - 1);
    if (last + 1 < count) addSpread(last + 1);
  }
  const physicals: number[] = [];
  const seen = new Set<number>();
  for (const logical of logicals) {
    const physical = logicalToPhysical(logical);
    if (seen.has(physical)) continue;
    seen.add(physical);
    physicals.push(physical);
  }
  return physicals;
}

async function requestNeededPageMeasures() {
  const book = comic.value;
  if (!book || !inTauri()) return;
  const indexes = neededMeasurePhysicals().filter((physical) => {
    const page = book.pages[physical];
    return (
      !!page &&
      !(page.width > 0 && page.height > 0) &&
      pageReadyToMeasure(physical) &&
      !measureInflight.has(physical)
    );
  });
  if (!indexes.length) return;
  for (const index of indexes) measureInflight.add(index);
  try {
    const metrics = await invoke<PageMetric[]>("measure_pages", {
      sessionId: book.sessionId,
      indexes,
    });
    const current = comic.value;
    if (!current || current.sessionId !== book.sessionId) return;
    for (const metric of metrics) {
      const page = current.pages[metric.index];
      if (!page || !(metric.width > 0 && metric.height > 0)) continue;
      page.width = metric.width;
      page.height = metric.height;
    }
    if (measureTotal.value > 0) {
      measureDone.value = countedMeasured(current.pages);
    }
  } catch {
    // Session may have changed while probing.
  } finally {
    for (const index of indexes) measureInflight.delete(index);
  }
}

async function stopBulkMeasure() {
  measuring.value = false;
  if (!inTauri()) return;
  try {
    await invoke("cancel_measure");
  } catch {
    // Already gone.
  }
}

export async function ensureMeasure() {
  const book = comic.value;
  if (!book || !inTauri()) return;
  void requestNeededPageMeasures();
  if (settings.readingMode !== "scroll") {
    await stopBulkMeasure();
    return;
  }
  if (extracting.value) return;
  measureTotal.value = book.pages.length;
  const known = countedMeasured(book.pages);
  measureDone.value = known;
  if (!pagesNeedMeasure(book.pages)) {
    measuring.value = false;
    measureDone.value = book.pages.length;
    return;
  }
  if (measuring.value) return;
  measuring.value = true;
  try {
    await invoke("start_measure", { sessionId: book.sessionId });
  } catch {
    measuring.value = false;
  }
}
export const pageBookmarked = computed(() =>
  bookmarks.value.some((bookmark) => bookmark.page === pageIndex.value + 1),
);
export const chapters = computed(() =>
  comic.value
    ? buildChapters(comic.value.pages, settings.chapterRules)
    : { chapters: [], invalidRule: false },
);

export function commitChapterRules(
  rules: ChapterFilenameRule[],
): { ok: true } | { ok: false; errorKey: "invalidRule" | "chapterRuleNeedEnabled" } {
  const compiled = compileEnabledChapterRules(rules);
  if (!compiled.ok) {
    if (compiled.error === "invalid") return { ok: false, errorKey: "invalidRule" };
    return { ok: false, errorKey: "chapterRuleNeedEnabled" };
  }
  settings.chapterRules = cloneChapterRules(rules);
  return { ok: true };
}
/** Current page scale in percent. 100 means one image pixel per device pixel. */
export const displayedZoom = ref<number | null>(null);

export const titleText = computed(() => {
  void i18n.global.locale.value;
  if (!comic.value || pageCount.value === 0) return i18n.global.t("appName");
  const indexes = visualPageOrder(shownPages.value.length > 0 ? shownPages.value : [pageIndex.value]);
  const names = indexes.map((index) => logicalPageSizes.value[index]?.name ?? "");
  if (names.every((name) => !name)) return i18n.global.t("appName");
  const container = comic.value.path.split(/[/\\]/).filter(Boolean).pop() || comic.value.title;
  const numbers = indexes.map((index) => index + 1).join(",");
  const zoom = displayedZoom.value;
  const zoomPart = zoom == null ? "" : `  [${i18n.global.t("titleZoom")}=${zoom}%]`;
  return `${numbers}/${pageCount.value}：${names.join(" | ")}${zoomPart}  <${container}>`;
});

let scrollByDelta: ((dy: number, animate?: boolean) => boolean) | null = null;
let playScrollHost: HTMLElement | null = null;
let pageStage: HTMLElement | null = null;
let store: Store | null = null;
/** Separate high-churn store (`history.json`); not the prefs `store`. */
let historyStore: Store | null = null;

export function bindScroll(
  fn: ((dy: number, animate?: boolean) => boolean) | null,
  host: HTMLElement | null = null,
) {
  scrollByDelta = fn;
  playScrollHost = fn ? host : null;
}

export function bindPageStage(el: HTMLElement | null) {
  pageStage = el;
}
let started = false;
let lastAction = 0;

export function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function asError(error: unknown): string {
  if (typeof error === "string") return error;
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}

function isPathMissingError(message: string) {
  return message === "找不到该路径" || message === "Path not found";
}

function once(run: () => void) {
  const now = Date.now();
  if (now - lastAction < 250) return;
  lastAction = now;
  run();
}

let pendingScrollBehavior: ScrollBehavior = "auto";

export function setIndex(index: number, raw = false, scroll: ScrollBehavior = "smooth") {
  pendingScrollBehavior = scroll;
  const count = pageCount.value;
  if (count <= 0) {
    pageIndex.value = 0;
    return;
  }
  let next = Math.max(0, Math.min(count - 1, Math.trunc(index)));
  if (!raw && settings.readingMode !== "scroll") {
    next = spreadStart(next, count, settings.readingMode, isolateCover.value);
  }
  pageIndex.value = next;
}

export function consumeScrollBehavior(): ScrollBehavior {
  const scroll = pendingScrollBehavior;
  pendingScrollBehavior = "auto";
  return scroll;
}

export function setZoom(value: number) {
  const next = Number(value);
  settings.zoom = Number.isFinite(next)
    ? Math.max(settings.minZoom, Math.min(settings.maxZoom, next))
    : 1;
}

/** Same as a left click on the stage: next/prev screen while the view overflows, otherwise turn the page. */
function advanceLikeStageClick(forward: boolean) {
  if (!comic.value) return;
  const stage = settings.readingMode === "scroll" ? playScrollHost : pageStage;
  if (stage && stepStageScroll(stage, forward, modeFit().direction === "rtl", settings.smoothScroll)) {
    resetPlayClock();
    return;
  }
  turn(forward);
  resetPlayClock();
}

export function turn(forward: boolean) {
  if (!comic.value) return;
  if (settings.readingMode === "scroll") {
    setIndex(pageIndex.value + (forward ? 1 : -1), true);
    return;
  }
  const spread = spreadIndexes(
    pageIndex.value,
    pageCount.value,
    settings.readingMode,
    isolateCover.value,
  );
  const delta = (forward ? 1 : -1) * Math.max(1, spread.length);
  setIndex(pageIndex.value + delta);
}

export const playing = ref(false);
let playTimer = 0;

function playViewportPx() {
  if (settings.readingMode === "scroll") {
    return Math.max(1, playScrollHost?.clientHeight ?? 1);
  }
  if (!pageStage) return Math.max(1, window.innerHeight);
  const step = planStageStep(pageStage, true, playRtl());
  if (!step) return Math.max(1, pageStage.clientHeight);
  return Math.max(1, step.axis === "top" ? pageStage.clientHeight : pageStage.clientWidth);
}

export function playScrollStepPx() {
  if (settings.playScrollMode !== "interval") return Math.max(1, settings.playSmoothStep);
  if (settings.playIntervalStepMode === "screen") return playViewportPx();
  return Math.max(1, settings.playIntervalStep);
}

export function playScrollIntervalMs() {
  return settings.playScrollMode === "interval"
    ? Math.max(1, settings.playIntervalMs)
    : Math.max(1, settings.playSmoothInterval);
}

function playRtl() {
  return modeFit().direction === "rtl";
}

function playViewOverflows() {
  if (settings.readingMode === "scroll") {
    const el = playScrollHost;
    return !!el && el.scrollHeight - el.clientHeight > 1;
  }
  return !!pageStage && stageOverflows(pageStage);
}

function playRemaining() {
  if (settings.readingMode === "scroll") {
    const el = playScrollHost;
    if (!el) return 0;
    return Math.max(0, el.scrollHeight - el.clientHeight - el.scrollTop);
  }
  if (!pageStage) return 0;
  return remainingStageScroll(pageStage, true, playRtl());
}

function playNudge() {
  const px = playScrollStepPx();
  const animate = settings.playScrollMode === "interval" && settings.smoothScroll;
  if (settings.readingMode === "scroll") return scrollByDelta?.(px, animate) ?? false;
  if (!pageStage) return false;
  return nudgeStageScroll(pageStage, px, true, playRtl(), animate);
}

let playPaused = false;

function nextPlayWait() {
  return settings.readingMode === "scroll" || playViewOverflows()
    ? playScrollIntervalMs()
    : Math.max(1, settings.playNoScrollPageMs);
}

function stopPlay() {
  playing.value = false;
  playPaused = false;
  window.clearTimeout(playTimer);
  playTimer = 0;
}

export function pausePlayClock() {
  if (!playing.value) return;
  playPaused = true;
  window.clearTimeout(playTimer);
  playTimer = 0;
}

export function resumePlayClock() {
  if (!playing.value || !playPaused) return;
  playPaused = false;
  schedulePlay(nextPlayWait());
}

export function resetPlayClock() {
  if (!playing.value || playPaused) return;
  window.clearTimeout(playTimer);
  schedulePlay(nextPlayWait());
}

function schedulePlay(ms: number) {
  window.clearTimeout(playTimer);
  playTimer = window.setTimeout(() => {
    playTimer = 0;
    runPlayTick();
  }, Math.max(0, ms));
}

function runPlayTick() {
  if (!playing.value || !comic.value || pageCount.value <= 0) {
    stopPlay();
    return;
  }
  if (playNudge()) {
    if (settings.readingMode === "scroll") {
      if (playRemaining() < 1) {
        stopPlay();
        return;
      }
      schedulePlay(playScrollIntervalMs());
      return;
    }
    schedulePlay(playRemaining() < 1 ? Math.max(0, settings.playAfterScrollPageMs) : playScrollIntervalMs());
    return;
  }
  if (settings.readingMode === "scroll") {
    stopPlay();
    return;
  }
  const before = pageIndex.value;
  turn(true);
  if (pageIndex.value === before) {
    stopPlay();
    return;
  }
  schedulePlay(playViewOverflows() ? playScrollIntervalMs() : Math.max(1, settings.playNoScrollPageMs));
}

function armPlay() {
  window.clearTimeout(playTimer);
  playTimer = 0;
  playPaused = false;
  playing.value = true;
  schedulePlay(nextPlayWait());
}

export function togglePlay() {
  if (playing.value) stopPlay();
  else armPlay();
}

watch(
  () => settings.readingMode,
  (mode) => {
    // Page/scroll paint boxes differ; drop frames so a first-paint missize cannot stick.
    clearDisplayEnhanceCache();
    if (mode !== "scroll") {
      window.clearTimeout(scrollResampleTimer);
      scrollResampleReady.value = true;
    }
    if (playing.value) armPlay();
  },
);

watch(comic, (book) => {
  if (!book) {
    stopPlay();
    thumbnailsOpen.value = false;
    bookDirOpen.value = false;
    bookDirPath.value = "";
  }
});

export function toggleSidePanel() {
  if (!comic.value) return;
  if (chromeOverlay.value) {
    showFullscreenSidebar.value = !showFullscreenSidebar.value;
    if (showFullscreenSidebar.value) {
      sideOpen.value = true;
      if (fullscreenSidebarWidth.value == null) {
        fullscreenSidebarWidth.value = clampSidebarWidth(settings.sidebarWidth);
      }
    }
    return;
  }
  sideOpen.value = !sideOpen.value;
}

export function showBookmarks() {
  sideTab.value = "bookmarks";
  if (chromeOverlay.value) {
    sideOpen.value = true;
    revealFullscreenSidebar();
    if (fullscreenSidebarWidth.value == null) {
      fullscreenSidebarWidth.value = clampSidebarWidth(settings.sidebarWidth);
    }
    return;
  }
  sideOpen.value = true;
}

export function showChapters() {
  sideTab.value = "chapters";
  if (chromeOverlay.value) {
    sideOpen.value = true;
    revealFullscreenSidebar();
    if (fullscreenSidebarWidth.value == null) {
      fullscreenSidebarWidth.value = clampSidebarWidth(settings.sidebarWidth);
    }
    return;
  }
  sideOpen.value = true;
}

export function openAddBookmark() {
  if (!comic.value) {
    notifyError(i18n.global.t("noComic"));
    return;
  }
  bookmarkDialog.editIndex = null;
  bookmarkDialog.page = pageIndex.value + 1;
  bookmarkDialog.comment = "";
  bookmarkDialog.open = true;
}

export async function removePageBookmarks() {
  const page = pageIndex.value + 1;
  if (!bookmarks.value.some((bookmark) => bookmark.page === page)) return;
  bookmarks.value = bookmarks.value.filter((bookmark) => bookmark.page !== page);
  await persistBookmarks();
}

export function togglePageBookmark() {
  if (pageBookmarked.value) void removePageBookmarks();
  else openAddBookmark();
}

export function openEditBookmark(index: number) {
  const bookmark = bookmarks.value[index];
  if (!bookmark) return;
  bookmarkDialog.editIndex = index;
  bookmarkDialog.page = bookmark.page;
  bookmarkDialog.comment = bookmark.comment;
  bookmarkDialog.open = true;
}

export async function commitBookmark() {
  if (!comic.value || pageCount.value <= 0) return;
  const page = Math.min(pageCount.value, Math.max(1, Math.trunc(bookmarkDialog.page) || 1));
  bookmarkDialog.page = page;
  const next = { page, comment: bookmarkDialog.comment };
  if (bookmarkDialog.editIndex === null) bookmarks.value.push(next);
  else bookmarks.value.splice(bookmarkDialog.editIndex, 1, next);
  bookmarks.value = parseBookmarks(serializeBookmarks(bookmarks.value));
  bookmarkDialog.open = false;
  await persistBookmarks();
}

export async function deleteBookmark(index: number) {
  bookmarks.value.splice(index, 1);
  await persistBookmarks();
}

export async function clearBookmarks() {
  bookmarks.value = [];
  await persistBookmarks();
}

/** Native Ok/Cancel confirm, then clear. Falls back to window.confirm outside Tauri. */
export async function confirmClearBookmarks() {
  if (bookmarks.value.length === 0) return;
  const message = i18n.global.t("clearBookmarksConfirm");
  const title = i18n.global.t("prompt");
  const ok = inTauri()
    ? await confirm(message, {
        title,
        kind: "warning",
        okLabel: i18n.global.t("ok"),
        cancelLabel: i18n.global.t("cancel"),
      })
    : window.confirm(message);
  if (ok) await clearBookmarks();
}

export function openChapterRules() {
  chapterRuleError.value = "";
  chapterRuleOpen.value = true;
}

export function applyChapterRulesFromPanel(rules: ChapterFilenameRule[]) {
  const result = commitChapterRules(rules);
  if (!result.ok) {
    chapterRuleError.value = i18n.global.t(result.errorKey);
    return;
  }
  chapterRuleError.value = "";
  chapterRuleOpen.value = false;
}

export function closeDialogs() {
  // Mask modals (AppModal) close in open-order stack — topmost first.
  if (closeTopMaskModal()) return true;
  if (colorAdjustOpen.value) {
    colorAdjustOpen.value = false;
    return true;
  }
  if (thumbnailsOpen.value) {
    thumbnailsOpen.value = false;
    return true;
  }
  if (bookDirCoverPickActive.value) {
    bookDirCoverPickExitRequest.value += 1;
    return true;
  }
  if (bookDirOpen.value) {
    bookDirOpen.value = false;
    return true;
  }
  return false;
}

export function toggleThumbnails() {
  if (!comic.value || pageCount.value <= 0) return;
  thumbnailsOpen.value = !thumbnailsOpen.value;
  if (thumbnailsOpen.value) {
    bookDirOpen.value = false;
    stopPlay();
  }
}

/** Parent directory of a file or folder path; null at filesystem root. */
export function pathParent(path: string): string | null {
  const raw = path.trim();
  if (!raw) return null;
  const win = raw.includes("\\");
  let normalized = raw.replace(/\\/g, "/").replace(/\/+$/, "");
  if (!normalized) return null;
  if (/^[A-Za-z]:$/.test(normalized)) return null;
  const slash = normalized.lastIndexOf("/");
  if (slash < 0) return null;
  if (slash === 0) return "/";
  const parent = normalized.slice(0, slash);
  if (/^[A-Za-z]:$/.test(parent)) {
    return win ? `${parent}\\` : `${parent}/`;
  }
  return win ? parent.replace(/\//g, "\\") : parent;
}

export function toggleBookDir() {
  if (!comic.value) return;
  if (bookDirOpen.value) {
    if (bookDirCoverPickActive.value) {
      bookDirCoverPickExitRequest.value += 1;
      return;
    }
    bookDirOpen.value = false;
    return;
  }
  const parent = pathParent(comic.value.path);
  if (!parent) {
    notifyError(i18n.global.t("bookDirNoParent"));
    return;
  }
  thumbnailsOpen.value = false;
  bookDirPath.value = parent;
  bookDirOpen.value = true;
  stopPlay();
}

export function setBookDirPath(dir: string) {
  const next = dir.trim();
  if (!next) return;
  bookDirPath.value = next;
}

export async function openArchiveDialog() {
  once(() => {
    void (async () => {
      if (!inTauri()) {
        notifyError(i18n.global.t("desktopOnly"));
        return;
      }
      const selected = await open({
        multiple: false,
        filters: [{ name: "Comic", extensions: [...ARCHIVE_EXTS] }],
      });
      if (typeof selected === "string") await openComic(selected);
    })();
  });
}

export async function openFolderDialog() {
  once(() => {
    void (async () => {
      if (!inTauri()) {
        notifyError(i18n.global.t("desktopOnly"));
        return;
      }
      const selected = await open({ directory: true, multiple: false });
      if (typeof selected === "string") await openComic(selected);
    })();
  });
}

export async function openNewWindow() {
  once(() => {
    void (async () => {
      if (!inTauri()) {
        notifyError(i18n.global.t("desktopOnly"));
        return;
      }
      try {
        await invoke("open_new_window");
      } catch (error) {
        notifyError(asError(error));
      }
    })();
  });
}

/** Peer sync: reload shared prefs (+ locale/theme/password book); keep in-memory reader view. */
export async function reloadSettingsFromDisk(): Promise<void> {
  if (!store) return;
  suppressSettingsPersist = true;
  suppressPeerUiBroadcast = true;
  try {
    await store.reload({ ignoreDefaults: true });
    const savedApp = await store.get<Partial<AppSettings>>(STORE_KEY_APP);
    const savedReader = await store.get<Record<string, unknown>>(STORE_KEY_READER);
    const savedTheme = await store.get<ThemeName>(STORE_KEY_THEME);
    const savedPasswordBook = await store.get<unknown>(STORE_KEY_PASSWORD_BOOK);
    const savedLocale = await store.get<Locale>(STORE_KEY_LOCALE);
    const prevCacheDir = settings.cacheDir;
    const raw = toRaw(settings) as Record<string, unknown>;
    const readerSnap = pickReaderPrefsWithoutTranslation(raw);
    const sessionSnap = pickTranslationSessionPrefs(settings.translation);
    applySettings({
      ...(savedApp ?? {}),
      ...pickReaderSharedFields(savedReader),
      ...readerSnap,
      theme: savedTheme === "light" || savedTheme === "dark" ? savedTheme : settings.theme,
      passwordBook: normalizePasswordBook(savedPasswordBook),
      translation: mergeLoadedTranslation(savedApp?.translation, sessionSnap),
    } as Partial<Settings>);
    snapshotDefaultComicView(savedReader);
    // Keep the display-only resolved path; disk pin stays empty.
    settings.cacheDir = prevCacheDir;
    settings.fileAssociations = normalizeFileAssociations(settings.fileAssociations);
    settings.contextMenu = !!settings.contextMenu;
    settings.translation = await hydrateTranslationSecretsFromVault(settings.translation);
    settings.translation = mergeLoadedTranslation(settings.translation, sessionSnap);
    dirtySettingsKeys.clear();
    persistedSettingsBaseline = captureSettingsPersistBaseline();
    if (isLocale(savedLocale) && i18n.global.locale.value !== savedLocale) {
      i18n.global.locale.value = savedLocale;
      await syncTitle();
    }
    void syncAppNetworkConfig();
  } finally {
    suppressPeerUiBroadcast = false;
    suppressSettingsPersist = false;
  }
}

/** Pull latest shared password book from disk into `settings.passwordBook`. */
export async function reloadPasswordBookFromDisk(): Promise<string[]> {
  if (!store) return settings.passwordBook.slice();
  await reloadSettingsFromDisk();
  return settings.passwordBook.slice();
}

async function persistPasswordBookNow(book: string[]) {
  settings.passwordBook = normalizePasswordBook(book);
  dirtySettingsKeys.add("passwordBook");
  await persistSettings();
}

export async function savePasswordBookList(book: string[]) {
  await persistPasswordBookNow(book);
}

type PasswordBookTryOutcome =
  | { status: "hit"; password: string }
  | { status: "not_encrypted" }
  | { status: "failed" };

async function tryPasswordBook(
  path: string,
  passwords: string[],
): Promise<PasswordBookTryOutcome> {
  if (!passwords.length) return { status: "failed" };
  const total = passwords.length;
  openingStatusText.value = i18n.global.t("passwordBookTrying", {
    current: 1,
    total,
  });
  const unlisten = await listen<{ current: number; total: number }>(
    "password-book-progress",
    (event) => {
      const current = Math.max(1, event.payload.current || 1);
      const progressTotal = Math.max(total, event.payload.total || total);
      openingStatusText.value = i18n.global.t("passwordBookTrying", {
        current,
        total: progressTotal,
      });
    },
  );
  try {
    const result = await invoke<{ password: string | null }>("try_archive_passwords", {
      path,
      passwords,
      locale: i18n.global.locale.value,
    });
    if (result.password == null) return { status: "not_encrypted" };
    return { status: "hit", password: result.password };
  } catch (error) {
    const message = asError(error);
    if (isPasswordError(message)) return { status: "failed" };
    throw error;
  } finally {
    unlisten();
    openingStatusText.value = null;
  }
}

/**
 * Drop frontend session memory when closing or replacing a comic.
 * Rust `open_path` already cancels the previous archive backend; this covers
 * ImageBitmap / worker / neural queues that otherwise survive across opens.
 */
function releaseReaderSessionResources() {
  magnifierOn.value = false;
  stopPlay();
  window.clearTimeout(rememberTimer);
  window.clearTimeout(extractPriorityTimer);
  cancelInFlightOcr();
  clearOcrRegions();
  ocrEnabled.value = false;
  clearDisplayEnhanceCache();
  clearMagnifierFrameCache();
  clearPageSourceCache();
  clearNeuralUpscaleCache();
  void dropNeuralQueue({ cancelRunning: true });
}

export async function openComic(path: string) {
  if (!inTauri()) {
    notifyError(i18n.global.t("desktopOnly"));
    if (!comic.value) showEmpty.value = true;
    return;
  }
  if (opening.value) return;
  thumbnailsOpen.value = false;
  bookDirOpen.value = false;
  bookDirPath.value = "";
  showEmpty.value = false;
  opening.value = true;
  openingStatusText.value = null;
  clearAppToasts("error");
  let password: string | undefined;
  let triedPasswordBook = false;
  let passwordFromBook = false;
  let addManualToBook = false;
  try {
    setDemoUrls(null);
    clearPageRotations();
    rotateGuide.value = false;
    while (true) {
      try {
        const info = await invoke<Comic>("open_path", {
          path,
          readSubfolder: settings.readSubfolder,
          pdfRasterize: settings.pdfRasterize,
          locale: i18n.global.locale.value,
          password: password ?? null,
        });
        if (
          password &&
          settings.passwordBookEnabled &&
          (passwordFromBook || addManualToBook)
        ) {
          await persistPasswordBookNow(prependPassword(settings.passwordBook, password));
        }
        // New session id in page URLs; drop previous book's bitmaps / queues first.
        releaseReaderSessionResources();
        const previous = history.value.find((item) => item.path === info.path);
        // Restore view + saved page before the first paint so history open does not
        // flash page 1 while persistSettings is in flight.
        applyComicViewPrefs(previous?.view ?? defaultComicView ?? defaultComicViewPrefs());
        let index = 0;
        let offset = 0;
        if (info.initialIndex != null) {
          index = logicalFromPhysical(
            info.initialIndex,
            "full",
            splitDoublePages.value,
            modeFit().direction,
          );
        } else if (previous) {
          index = logicalFromPhysical(
            previous.index,
            "full",
            splitDoublePages.value,
            modeFit().direction,
          );
          offset = clampOffset(previous.offset);
        }
        comic.value = info;
        extracting.value = info.extracting;
        measureInflight.clear();
        resetExtractProgress(info.extracting ? info.pages.length : 0);
        if (info.extracting) {
          extractReadyFlags.value = Array.from({ length: info.pages.length }, () => false);
        }
        measuring.value = false;
        measureDone.value = countedMeasured(info.pages);
        measureTotal.value = info.pages.length;
        scrollOffset.value = settings.readingMode === "scroll" ? offset : 0;
        setIndex(index, settings.readingMode === "scroll");
        noteScrollOffsetPage(settings.readingMode === "scroll" ? pageIndex.value : -1);
        if (info.extracting) scheduleExtractPriority();
        await persistSettings();
        void refreshTranslationPrereqs();
        await loadBookmarkFile();
        await recordRecent();
        await setResumeSession(true);
        void ensureMeasure();
        return;
      } catch (error) {
        const message = asError(error);
        if (isPasswordError(message)) {
          const required = message === PASSWORD_REQUIRED || message === LEGACY_PASSWORD_REQUIRED;
          if (required && !triedPasswordBook && settings.passwordBookEnabled) {
            triedPasswordBook = true;
            try {
              const book = await reloadPasswordBookFromDisk();
              if (book.length) {
                const outcome = await tryPasswordBook(path, book);
                if (outcome.status === "hit") {
                  password = outcome.password;
                  passwordFromBook = true;
                  continue;
                }
                if (outcome.status === "not_encrypted") {
                  password = undefined;
                  continue;
                }
              }
            } catch (bookError) {
              notifyError(asError(bookError));
              return;
            }
          }
          opening.value = false;
          openingStatusText.value = null;
          const next = await askFilePassword(isPasswordIncorrect(message));
          if (next == null) return;
          password = next.password;
          addManualToBook = settings.passwordBookEnabled && next.addToPasswordBook;
          opening.value = true;
          continue;
        }
        notifyError(message);
        if (isPathMissingError(message)) await removeHistory(path);
        return;
      }
    }
  } finally {
    opening.value = false;
    openingStatusText.value = null;
    if (!comic.value) showEmpty.value = true;
  }
}

export async function revealCurrent() {
  if (!comic.value || !inTauri()) return;
  await revealItemInDir(comic.value.path);
}

export async function revealHistory(path: string) {
  if (!path || !inTauri()) return;
  await revealItemInDir(path);
}

export async function closeComic() {
  if (!comic.value) {
    magnifierOn.value = false;
    return;
  }
  thumbnailsOpen.value = false;
  bookDirOpen.value = false;
  bookDirPath.value = "";
  showFullscreenSidebar.value = false;
  try {
    // Force: last closed session wins across reader processes.
    await upsertHistory({ force: true });
    await setResumeSession(false);
  } catch (error) {
    console.error(error);
  }
  setDemoUrls(null);
  comic.value = null;
  pageIndex.value = 0;
  scrollOffset.value = 0;
  noteScrollOffsetPage(-1);
  extracting.value = false;
  resetExtractProgress(0);
  measureInflight.clear();
  void stopBulkMeasure();
  clearPageRotations();
  rotateGuide.value = false;
  bookmarks.value = [];
  extracting.value = false;
  measuring.value = false;
  releaseReaderSessionResources();
  clearAppToasts("error");
  showEmpty.value = true;
  void syncTitle();
}

export async function toggleDevtools() {
  if (!inTauri()) return;
  try {
    await invoke("plugin:webview|internal_toggle_devtools");
  } catch (error) {
    console.error(error);
  }
}

export async function openLogs() {
  if (!inTauri()) return;
  try {
    const { openLogWindow } = await import("./lib/appLog");
    const owner = getCurrentWindow().label || "main";
    await openLogWindow(
      owner,
      i18n.global.t("logs"),
      settings.theme === "light" ? "light" : "dark",
    );
  } catch (error) {
    console.error(error);
  }
}

export async function openConvertToCbz() {
  if (!inTauri()) return;
  try {
    const { openConvertWindow } = await import("./lib/convertWindow");
    await openConvertWindow(
      i18n.global.t("convertToCbz"),
      settings.theme === "light" ? "light" : "dark",
      i18n.global.locale.value,
    );
  } catch (error) {
    console.error(error);
  }
}

async function cropPageHalfBlob(logical: number): Promise<Blob> {
  const physical = logicalToPhysical(logical);
  const half = halfOf(logical);
  const blob = await fetchPageBlob(physical);
  if (half === "full") return blob;
  const bitmap = await createImageBitmap(blob);
  try {
    const leftW = Math.floor(bitmap.width / 2);
    const sx = half === "left" ? 0 : leftW;
    const sw = half === "left" ? leftW : bitmap.width - leftW;
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, sw);
    canvas.height = bitmap.height;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("canvas unsupported");
    ctx.drawImage(bitmap, sx, 0, sw, bitmap.height, 0, 0, sw, bitmap.height);
    return await new Promise<Blob>((resolve, reject) => {
      canvas.toBlob(
        (value) => (value ? resolve(value) : reject(new Error("encode failed"))),
        "image/png",
      );
    });
  } finally {
    bitmap.close();
  }
}

function halfExportName(pageName: string, half: PageHalf): string {
  if (half === "full") return pageName;
  const dot = pageName.lastIndexOf(".");
  const stem = dot >= 0 ? pageName.slice(0, dot) : pageName;
  const tag = half === "left" ? "L" : "R";
  return `${stem}_${tag}.png`;
}

export async function saveImage(logical: number) {
  if (!comic.value) return;
  const physical = logicalToPhysical(logical);
  const page = comic.value.pages[physical];
  if (!page) return;
  const half = halfOf(logical);
  if (half === "full") {
    if (!inTauri()) {
      const link = document.createElement("a");
      link.href = physicalImageSrc(physical);
      link.download = page.name;
      link.click();
      notifySuccess(i18n.global.t("saved"), 1600);
      return;
    }
    const ext = page.name.split(".").pop() || "jpg";
    const dest = await save({
      defaultPath: page.name,
      filters: [{ name: "Image", extensions: [ext] }],
    });
    if (typeof dest !== "string") return;
    await invoke("save_page", {
      sessionId: comic.value.sessionId,
      index: physical,
      dest,
    });
    notifySuccess(i18n.global.t("saved"), 1600);
    return;
  }
  const cropped = await cropPageHalfBlob(logical);
  const fileName = halfExportName(page.name, half);
  if (!inTauri()) {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(cropped);
    link.download = fileName;
    link.click();
    URL.revokeObjectURL(link.href);
    notifySuccess(i18n.global.t("saved"), 1600);
    return;
  }
  const dest = await save({
    defaultPath: fileName,
    filters: [{ name: "Image", extensions: ["png"] }],
  });
  if (typeof dest !== "string") return;
  const bytes = Array.from(new Uint8Array(await cropped.arrayBuffer()));
  await invoke("write_bytes", { dest, bytes });
  notifySuccess(i18n.global.t("saved"), 1600);
}

export function openImageInfo() {
  if (!comic.value) return;
  imageInfoOpen.value = true;
}

export interface PageFileInfo {
  name: string;
  path?: string | null;
  width?: number | null;
  height?: number | null;
  bitsPerPixel?: number | null;
  format?: string | null;
  color?: string | null;
  bytes?: number | null;
  modifiedMs?: number | null;
  modifiedText?: string | null;
}

export function pageFileInfoSnapshot(logical = pageIndex.value): PageFileInfo | null {
  const book = comic.value;
  const physical = logicalToPhysical(logical);
  const page = book?.pages[physical];
  if (!book || !page) return null;
  const half = halfOf(logical);
  const leftW = page.width > 0 ? Math.floor(page.width / 2) : 0;
  const rightW = page.width > 0 ? page.width - leftW : 0;
  const width =
    half === "full" ? page.width || null : half === "left" ? leftW || null : rightW || null;
  return {
    name: half === "full" ? page.name : halfExportName(page.name, half),
    path: joinPagePath(book.path, page.relPath || page.name),
    width,
    height: page.height || null,
  };
}

export async function loadPageFileInfo(logical = pageIndex.value): Promise<PageFileInfo | null> {
  const book = comic.value;
  const physical = logicalToPhysical(logical);
  const fallback = pageFileInfoSnapshot(logical);
  if (!book || !fallback) return null;
  if (!inTauri()) return fallback;
  try {
    const remote = await invoke<PageFileInfo>("page_file_info", {
      sessionId: book.sessionId,
      index: physical,
    });
    const half = halfOf(logical);
    const fullW = remote.width || fallback.width || 0;
    const leftW = fullW > 0 ? Math.floor(fullW / 2) : 0;
    const rightW = fullW > 0 ? fullW - leftW : 0;
    const width =
      half === "full" ? fullW || null : half === "left" ? leftW || null : rightW || null;
    return {
      ...fallback,
      ...remote,
      name:
        half === "full"
          ? remote.name || fallback.name
          : halfExportName(remote.name || fallback.name, half),
      path: remote.path || fallback.path,
      width,
      height: remote.height || fallback.height,
    };
  } catch (error) {
    console.error(error);
    return fallback;
  }
}

function joinPagePath(root: string, rel: string) {
  if (!root) return rel;
  const win = root.includes("\\") || /^[A-Za-z]:/.test(root);
  const sep = win ? "\\" : "/";
  const inner = rel.replace(/[\\/]+/g, sep);
  if (root.endsWith("\\") || root.endsWith("/")) return `${root}${inner}`;
  return `${root}${sep}${inner}`;
}

async function fetchPageBlob(physical: number): Promise<Blob> {
  const src = physicalImageSrc(physical);
  const response = await fetch(src);
  if (!response.ok) throw new Error(`fetch ${response.status}`);
  return response.blob();
}

async function writeClipboardImage(blob: Blob) {
  const type = blob.type && blob.type.startsWith("image/") ? blob.type : "image/png";
  const png = type === "image/png" ? blob : await blobToPng(blob);
  // macOS WKWebView / Linux WebKitGTK often reject ClipboardItem image writes.
  if (inTauri()) {
    const bytes = new Uint8Array(await png.arrayBuffer());
    await invoke("copy_image_to_clipboard", { png: Array.from(bytes) });
    return;
  }
  if (!navigator.clipboard?.write) throw new Error("clipboard unavailable");
  await navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
}

async function blobToPng(blob: Blob): Promise<Blob> {
  const bitmap = await createImageBitmap(blob);
  try {
    const canvas = document.createElement("canvas");
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("canvas unsupported");
    ctx.drawImage(bitmap, 0, 0);
    return await new Promise<Blob>((resolve, reject) => {
      canvas.toBlob((value) => (value ? resolve(value) : reject(new Error("png encode failed"))), "image/png");
    });
  } finally {
    bitmap.close();
  }
}

export async function copyImage(logical = pageIndex.value) {
  if (!comic.value) return;
  try {
    const half = halfOf(logical);
    const blob =
      half === "full"
        ? await fetchPageBlob(logicalToPhysical(logical))
        : await cropPageHalfBlob(logical);
    await writeClipboardImage(blob);
    notifySuccess(i18n.global.t("copied"), 1600);
  } catch (error) {
    console.error(error);
    notifyError(i18n.global.t("copyFailed"));
  }
}

export async function toggleFullscreen() {
  if (!inTauri()) {
    fullscreen.value = !fullscreen.value;
    return;
  }
  const win = getCurrentWindow();
  const next = !(await win.isFullscreen());
  await win.setFullscreen(next);
  fullscreen.value = next;
}

export async function showAbout() {
  aboutOpen.value = true;
  if (!inTauri()) {
    about.value = { version: "0.1.0", os: "browser", arch: "" };
    return;
  }
  about.value = await invoke<AboutInfo>("system_info");
}

export async function clearHistory() {
  await writeHistoryList([]);
}

export async function removeHistory(path: string) {
  await mutateHistoryOnDisk((disk) => disk.filter((item) => item.path !== path));
}

/** Re-read shared history from disk (e.g. when opening the Recent menu). */
export async function refreshHistoryFromStore() {
  if (!historyStore) return;
  history.value = sortHistoryList(await readHistoryEntriesFromStore(), settings.historyCount);
}

export async function setLocale(next: Locale, opts?: { fromPeer?: boolean }) {
  i18n.global.locale.value = next;
  if (!opts?.fromPeer) {
    await persistSettings();
  }
  await syncTitle();
}

export { screenScale };

export async function boot() {
  if (started) return;
  started = true;
  ensureFocusTapGuard();
  bindDisplayScale();
  await restore();
  if (store) await initWindowState(store);
  ready = true;
  void syncAppNetworkConfig();
  void refreshTranslationPrereqs();
  void syncTitle();
  tickClock();
  window.setInterval(tickClock, 1000);
  if (inTauri()) {
    // Config sync: reload when reader.json changes (other processes / windows).
    void import("./lib/readerStoreWatch").then(({ listenReaderStoreChanged }) =>
      listenReaderStoreChanged(() => {
        void reloadSettingsFromDisk().catch(() => {});
      }),
    );
  }
  persistedSettingsBaseline = captureSettingsPersistBaseline();
  if (inTauri()) {
    // Shell icons are cheap; refresh once after startup so association changes stick.
    const scheduleTypeIconRefresh = () => {
      void import("./lib/bookDir").then(({ refreshSupportedTypeIconsIdle }) => {
        void refreshSupportedTypeIconsIdle();
      });
    };
    const ric = (
      window as Window & {
        requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number;
      }
    ).requestIdleCallback;
    if (typeof ric === "function") {
      ric(() => scheduleTypeIconRefresh(), { timeout: 20_000 });
    } else {
      window.setTimeout(scheduleTypeIconRefresh, 4_000);
    }
  }
  watch(
    settings,
    () => {
      if (!ready || suppressSettingsPersist) return;
      collectDirtySettingsKeys();
      if (dirtySettingsKeys.size) schedulePersistSettings();
    },
    { deep: true },
  );
  watch(
    () =>
      [
        settings.proxyEnabled,
        settings.proxyType,
        settings.proxyHost,
        settings.proxyPort,
        settings.proxyUser,
        settings.proxyPass,
      ] as const,
    () => {
      if (!ready) return;
      void syncAppNetworkConfig();
    },
  );
  // PDF rasterize ↔ extract: cancel in-flight work, drop the other mode's cache, reopen.
  watch(
    () => settings.pdfRasterize,
    (next, prev) => {
      if (prev === undefined || next === prev) return;
      const path = comic.value?.path;
      if (!path || !/\.pdf$/i.test(path)) return;
      void (async () => {
        try {
          await upsertHistory();
        } catch (error) {
          console.error(error);
        }
        await openComic(path);
      })();
    },
  );
  watch(pageIndex, () => {
    scheduleRemember();
    scheduleExtractPriority();
    // Re-prioritize queue after a page turn (neighbors / book batch; do not cancel).
    if (ocrEnabled.value) scheduleTranslateBookResync();
  });
  watch(
    () =>
      [
        settings.readingMode,
        settings.zoom,
        settings.modeFits,
        splitDoublePages.value,
        isolateCover.value,
        settings.renderProfile,
        settings.brightness,
        settings.contrast,
        settings.saturation,
        settings.translation.textDetector,
        settings.translation.ocrEngine,
        settings.translation.sourceLang,
      ] as const,
    () => {
      if (!comic.value) return;
      scheduleRemember();
    },
    { deep: true },
  );
  watch(translationTargetPages, () => {
    scheduleExtractPriority();
  });
  watch(translationTargetPages, (pages, prev) => {
    onTranslationTargetsChanged(pages, prev);
  });
  watch(
    () => settings.translation.bookPreTranslate,
    (next, prev) => {
      if (prev === undefined || next === prev) return;
      scheduleTranslateBookResync();
    },
  );
  // OCR pipeline inputs — disk OCR cache misses; full detect+recognize.
  watch(
    () =>
      [
        settings.translation.ocrEngine,
        settings.translation.sourceLang,
        settings.translation.textDetector,
        settings.translation.enableAuxYolo ? "1" : "0",
        settings.translation.enableSaberYoloRefine ? "1" : "0",
      ].join("\0"),
    (next, prev) => {
      if (prev === undefined || next === prev) return;
      if (ocrBusy.value || ocrEnsureRunning) {
        cancelInFlightOcr();
      }
      clearOcrRegions();
      if (ocrEnabled.value) void ensureShownPagesTranslated();
    },
  );
  // Translate-only inputs — backend reuses OCR-only disk cache, then re-translates.
  watch(
    () =>
      [
        settings.translation.targetLang,
        settings.translation.provider,
        settings.translation.aiBaseUrl,
        settings.translation.aiModel,
      ].join("\0"),
    (next, prev) => {
      if (prev === undefined || next === prev) return;
      if (ocrBusy.value || ocrEnsureRunning) {
        cancelInFlightOcr();
      }
      clearOcrRegions();
      if (ocrEnabled.value) void ensureShownPagesTranslated();
    },
  );
  watch(titleText, () => {
    void syncTitle();
  });
  watch(
    () => [settings.readingMode, isolateCover.value] as const,
    ([mode]) => {
      if (mode !== "scroll") {
        scrollOffset.value = 0;
        noteScrollOffsetPage(-1);
        scrollViewportPages.value = [];
      }
      setIndex(pageIndex.value);
      void ensureMeasure();
    },
  );
  watch(
    () =>
      [
        comic.value?.sessionId,
        pageIndex.value,
        settings.readingMode,
        splitDoublePages.value,
        isolateCover.value,
        scrollViewportPages.value.join(","),
        extractDone.value,
        extracting.value,
      ] as const,
    () => {
      void requestNeededPageMeasures();
    },
  );
  // Remap logical index when open-direction flips while split is on (keep physical + half).
  watch(
    () => modeFit().direction,
    (toDir, fromDir) => {
      if (!fromDir || fromDir === toDir || !splitDoublePages.value) return;
      const next = remapLogicalIndexForDirection(
        pageIndex.value,
        true,
        fromDir,
        toDir,
      );
      if (next !== pageIndex.value) setIndex(next, settings.readingMode === "scroll");
    },
  );
  watch(extracting, (busy) => {
    if (!busy) {
      void ensureMeasure();
      // Refresh size+mtime tags now that extracted page files exist.
      scheduleNeuralBook();
    }
  });
  watch(
    () =>
      [
        comic.value?.sessionId,
        comic.value?.pages.length,
        comic.value?.pages.filter((page) => page.width > 0).length,
        settings.renderProfile,
        settings.neuralTargetSize,
        settings.readSubfolder,
        settings.readingMode,
        isolateCover.value,
        neuralBatchPaused.value,
        measuring.value,
      ] as const,
    () => {
      scheduleNeuralBook();
    },
  );
  watch(pageIndex, () => {
    scheduleNeuralFocus();
  });
  watch(
    () => [comic.value?.path, settings.syncCurrentFile, settings.readSubfolder] as const,
    () => {
      watchPath = "";
      lastStamp = "";
    },
  );
  window.setInterval(() => {
    void pollCurrentStamp();
  }, 1500);
  if (await loadDemo()) return;
  if (!inTauri()) {
    showEmpty.value = true;
    return;
  }
  await listen<string>("open-path", (event) => {
    const path = event.payload?.trim();
    if (path) void openComic(path);
  });
  const launchPath = await invoke<string | null>("take_pending_open");
  // Only the first live reader process auto-resumes; later instances start empty
  // (unless launched with an explicit file path).
  const isPrimary = await invoke<boolean>("is_primary_instance");
  const resume =
    isPrimary && !launchPath && settings.autoLoadHistory && resumeSession
      ? history.value[0]?.path
      : undefined;
  if (!launchPath && !resume) showEmpty.value = true;
  await listen<ExtractProgress>("extract-progress", (event) => {
    const progress = event.payload;
    if (!comic.value || progress.sessionId !== comic.value.sessionId) return;
    extractDone.value = progress.done;
    extractTotal.value = progress.total;
    if (progress.total > 0 && extractReadyFlags.value.length !== progress.total) {
      extractReadyFlags.value = Array.from({ length: progress.total }, (_, i) => !!extractReadyFlags.value[i]);
    }
    const readyIndexes = progress.indexes?.length
      ? progress.indexes
      : progress.index != null && progress.index >= 0
        ? [progress.index]
        : [];
    if (readyIndexes.length) {
      const next = extractReadyFlags.value.slice();
      for (const index of readyIndexes) {
        if (index >= 0 && index < next.length) next[index] = true;
      }
      extractReadyFlags.value = next;
    }
    extractRunningIndex.value =
      progress.finished || progress.running == null ? null : progress.running;
    if (progress.finished) {
      extracting.value = false;
      extractRunningIndex.value = null;
      if (progress.total > 0) {
        extractReadyFlags.value = Array.from({ length: progress.total }, () => true);
      }
    }
    if (progress.error && !/cancelled/i.test(progress.error)) {
      notifyError(progress.error);
    }
  });
  function applyPageMetric(book: Comic, metric: PageMetric) {
    const page = book.pages[metric.index];
    if (!page) return false;
    let changed = false;
    if (page.width !== metric.width || page.height !== metric.height) {
      page.width = metric.width;
      page.height = metric.height;
      changed = true;
    }
    if (metric.name && page.name !== metric.name) {
      page.name = metric.name;
      changed = true;
    }
    if (metric.relPath && page.relPath !== metric.relPath) {
      page.relPath = metric.relPath;
      changed = true;
    }
    return changed;
  }
  await listen<PageMetric>("page-metric", (event) => {
    const metric = event.payload;
    const book = comic.value;
    if (!book || metric.sessionId !== book.sessionId) return;
    if (applyPageMetric(book, metric) && measureTotal.value > 0) {
      measureDone.value = countedMeasured(book.pages);
    }
  });
  await listen<PageMetricsBatch>("page-metrics", (event) => {
    const batch = event.payload;
    const book = comic.value;
    if (!book || batch.sessionId !== book.sessionId) return;
    for (const metric of batch.pages) applyPageMetric(book, metric);
    if (measureTotal.value > 0) {
      measureDone.value = countedMeasured(book.pages);
    }
  });
  await listen<MeasureProgress>("measure-progress", (event) => {
    const progress = event.payload;
    if (!comic.value || progress.sessionId !== comic.value.sessionId) return;
    measureTotal.value = progress.total;
    measureDone.value = Math.max(measureDone.value, progress.done);
    if (progress.finished) {
      measuring.value = false;
      measureDone.value = progress.total;
    } else {
      measuring.value = true;
    }
  });
  const win = getCurrentWindow();
  /** True only while an OS file drag is active (ignore in-app text selection drags). */
  let fileDragActive = false;
  await win.onDragDropEvent((event) => {
    const payload = event.payload;
    if (payload.type === "enter") {
      fileDragActive = payload.paths.length > 0;
      dropping.value = fileDragActive;
      return;
    }
    if (payload.type === "over") {
      if (fileDragActive) dropping.value = true;
      return;
    }
    if (payload.type === "leave") {
      fileDragActive = false;
      dropping.value = false;
      return;
    }
    if (payload.type === "drop") {
      fileDragActive = false;
      dropping.value = false;
      void (async () => {
        const dropped = await firstOpenableComicPath(payload.paths);
        if (dropped) void openComic(dropped);
      })();
    }
  });
  // Refresh / non-Tauri unload. Tauri window close uses onCloseRequested below —
  // skip here so we do not fire-and-forget a parallel reload+save that can clobber
  // an in-flight theme flush (and race the convert tool process on reader.json).
  window.addEventListener("beforeunload", () => {
    if (tauriCloseFlushInFlight) return;
    // Force so the last-closed window wins even if page/offset did not change.
    void rememberSession({ force: true });
    void persistSettings();
    void persistWindowState();
  });
  // Await flush before close. Note: Tauri's onCloseRequested calls destroy() when
  // not prevented — needs core:window:allow-destroy. After flush we omit
  // preventDefault so it can destroy.
  if (inTauri()) {
    const win = getCurrentWindow();
    let closeFlushed = false;
    void win.onCloseRequested(async (event) => {
      if (closeFlushed) return;
      event.preventDefault();
      tauriCloseFlushInFlight = true;
      try {
        await rememberSession({ force: true });
        await persistSettings();
        await persistWindowState();
      } catch (error) {
        console.error(error);
      }
      closeFlushed = true;
      // Re-request close; this time we do not preventDefault → API destroys the window.
      try {
        await win.close();
      } catch {
        // Already gone.
      }
    });
  }
  if (launchPath) await openComic(launchPath);
  else if (resume) await openComic(resume);
}

let rememberTimer = 0;
let watchPath = "";
let lastStamp = "";
let reloadingCurrent = false;

async function pollCurrentStamp() {
  if (!settings.syncCurrentFile || !inTauri() || !comic.value) return;
  if (opening.value || extracting.value || reloadingCurrent) return;
  const path = comic.value.path;
  try {
    const stamp = await invoke<string>("path_stamp", {
      path,
      readSubfolder: settings.readSubfolder,
    });
    if (watchPath !== path) {
      watchPath = path;
      lastStamp = stamp;
      return;
    }
    if (stamp === lastStamp) return;
    lastStamp = stamp;
    reloadingCurrent = true;
    const index = pageIndex.value;
    const offset = scrollOffsetForPage(index);
    const title = comic.value.title;
    history.value = [
      { path, index, offset, title, updatedAt: Date.now(), view: captureComicViewPrefs() },
      ...history.value.filter((entry) => entry.path !== path),
    ];
    await openComic(path);
  } catch {
    // Keep the current session if the path cannot be read.
  } finally {
    reloadingCurrent = false;
  }
}

function clampOffset(value: number | undefined): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

export function scheduleRemember() {
  if (!ready || !comic.value) return;
  window.clearTimeout(rememberTimer);
  rememberTimer = window.setTimeout(() => void rememberSession(), 400);
}

async function syncCacheDirFromBackend() {
  if (!inTauri()) return;
  try {
    // Resolved path is for UI only — do not write it back as a custom pin.
    settings.cacheDir = await getCacheDir();
  } catch {
    settings.cacheDir = "";
  }
}

async function restore() {
  if (inTauri()) {
    const storePath = await getReaderStorePath();
    // autoSave must stay off: every set() would rewrite the whole in-memory cache and
    // race the convert tool process on reader.json (theme clobber on close-order).
    store = await load(storePath, { autoSave: false, defaults: {} });
    historyStore = await load(await getHistoryStorePath(), { autoSave: false, defaults: {} });
    const savedApp = await store.get<Partial<AppSettings>>(STORE_KEY_APP);
    const savedReader = await store.get<Partial<ReaderPrefs> & Record<string, unknown>>(STORE_KEY_READER);
    const savedTheme = await store.get<ThemeName>(STORE_KEY_THEME);
    const savedPasswordBook = await store.get<unknown>(STORE_KEY_PASSWORD_BOOK);
    const savedHistory = await historyStore.get<HistoryItem[]>(STORE_KEY_HISTORY);
    const savedLocale = await store.get<Locale>(STORE_KEY_LOCALE);
    const savedResume = await store.get<boolean>("resumeSession");
    applySettings({
      ...(savedApp ?? {}),
      ...(savedReader ?? {}),
      theme: savedTheme === "light" || savedTheme === "dark" ? savedTheme : undefined,
      passwordBook: normalizePasswordBook(savedPasswordBook),
      translation: mergeLoadedTranslation(savedApp?.translation, savedReader?.translation),
    });
    // Never treat a previously saved absolute cacheDir as a custom pin.
    settings.cacheDir = "";
    settings.fileAssociations = normalizeFileAssociations(settings.fileAssociations);
    settings.contextMenu = !!settings.contextMenu;
    setZoom(settings.zoom);
    snapshotDefaultComicView();
    history.value = normalizeHistoryList(savedHistory);
    resumeSession = savedResume !== false;
    if (isLocale(savedLocale)) i18n.global.locale.value = savedLocale;
    else {
      i18n.global.locale.value = detectSystemLocale();
      await store.set(STORE_KEY_LOCALE, i18n.global.locale.value);
    }
    const sessionAfterLoad = pickTranslationSessionPrefs(settings.translation);
    settings.translation = await hydrateTranslationSecretsFromVault(settings.translation);
    settings.translation = mergeLoadedTranslation(settings.translation, sessionAfterLoad);
    await syncCacheDirFromBackend();
    alignCanvas();
    return;
  }
  // Desktop-only app: without Tauri there is no settings store (no localStorage parallel path).
  i18n.global.locale.value = detectSystemLocale();
  history.value = [];
}

let settingsPersistTimer = 0;
let settingsPersistChain: Promise<void> = Promise.resolve();
let historyPersistChain: Promise<void> = Promise.resolve();
/** Set while Tauri CloseRequested is flushing — suppresses racing beforeunload writes. */
let tauriCloseFlushInFlight = false;

function schedulePersistSettings() {
  if (!ready) return;
  window.clearTimeout(settingsPersistTimer);
  settingsPersistTimer = window.setTimeout(() => {
    void persistSettings();
  }, 250);
}

/**
 * Top-level settings/reader keys this process mutated since the last successful persist.
 * Persist merges only these onto a freshly reloaded disk snapshot (cross-process RMW).
 */
const dirtySettingsKeys = new Set<string>();

/** Baseline used to detect dirty keys (plain JSON clones; `cacheDir` excluded). */
let persistedSettingsBaseline: Record<string, unknown> | null = null;

/** Display-only; never pin an absolute path from memory onto disk. */
const SETTINGS_PERSIST_SKIP = new Set<string>(["cacheDir"]);

function settingsPersistEqual(left: unknown, right: unknown): boolean {
  if (Object.is(left, right)) return true;
  try {
    return JSON.stringify(left) === JSON.stringify(right);
  } catch {
    return false;
  }
}

function cloneSettingsPersistValue(value: unknown): unknown {
  if (value === undefined) return undefined;
  try {
    return JSON.parse(JSON.stringify(value));
  } catch {
    return value;
  }
}

function captureSettingsPersistBaseline(): Record<string, unknown> {
  const raw = toRaw(settings) as Record<string, unknown>;
  const out: Record<string, unknown> = {};
  for (const key of Object.keys(raw)) {
    if (SETTINGS_PERSIST_SKIP.has(key)) continue;
    if (!isPersistedPrefKey(key)) continue;
    out[key] = cloneSettingsPersistValue(raw[key]);
  }
  return out;
}

function rememberPersistedSetting(key: string, value: unknown) {
  if (!persistedSettingsBaseline || SETTINGS_PERSIST_SKIP.has(key)) return;
  persistedSettingsBaseline[key] = cloneSettingsPersistValue(value);
}

function collectDirtySettingsKeys() {
  if (!persistedSettingsBaseline) return;
  const raw = toRaw(settings) as Record<string, unknown>;
  for (const key of Object.keys(raw)) {
    if (SETTINGS_PERSIST_SKIP.has(key)) continue;
    if (!isPersistedPrefKey(key)) continue;
    if (!settingsPersistEqual(raw[key], persistedSettingsBaseline[key])) {
      dirtySettingsKeys.add(key);
    }
  }
}

function buildPersistPatchValue(key: string, raw: Record<string, unknown>): unknown {
  if (key === "passwordBook") {
    return normalizePasswordBook(raw.passwordBook);
  }
  if (key === "historyCount") {
    return clampInt(raw.historyCount, 0, Number.MAX_SAFE_INTEGER, 20);
  }
  return cloneSettingsPersistValue(raw[key]);
}

async function persistSettings() {
  if (!ready) return;
  window.clearTimeout(settingsPersistTimer);
  settingsPersistChain = settingsPersistChain
    .catch(() => {})
    .then(() =>
      withStoreWriteLock(async () => {
        collectDirtySettingsKeys();
        const dirtyKeys = Array.from(dirtySettingsKeys);
        dirtySettingsKeys.clear();
        if (store) {
          const readerStore = store;
          const locale = i18n.global.locale.value;
          await withReaderJsonLock(async () => {
            if (!dirtyKeys.length) {
              // Locale-only (or no-op): still reload — never save() a stale full cache.
              await readerStore.reload({ ignoreDefaults: true });
              const diskLocale = await readerStore.get(STORE_KEY_LOCALE);
              if (diskLocale !== locale) {
                await readerStore.set(STORE_KEY_LOCALE, locale);
                await readerStore.save();
              }
              return;
            }
            let vaultOk = false;
            const touchingTranslation = dirtyKeys.includes("translation");
            if (touchingTranslation) {
              try {
                await persistTranslationSecretsToVault(
                  syncAiApiKeyIntoVendorSlot(settings.translation),
                );
                vaultOk = true;
              } catch {
                vaultOk = false;
              }
            }
            // RMW under cross-process lock (convert patches share this lock).
            await readerStore.reload({ ignoreDefaults: true });
            const raw = toRaw(settings) as Record<string, unknown>;
            const appPatch: Record<string, unknown> = {};
            const readerPatch: Record<string, unknown> = {};
            let translationTouched = false;
            for (const key of dirtyKeys) {
              if (SETTINGS_PERSIST_SKIP.has(key)) continue;
              if (key === "translation") {
                // Re-read live prefs: model list pull can finish while this persist is in flight.
                const liveTranslation = syncAiApiKeyIntoVendorSlot(settings.translation);
                const shared = vaultOk
                  ? stripTranslationSecretsForDisk(liveTranslation)
                  : liveTranslation;
                appPatch.translation = stripTranslationSessionPrefs(shared);
                readerPatch.translation = pickTranslationSessionPrefs(liveTranslation);
                translationTouched = true;
                continue;
              }
              const value = buildPersistPatchValue(key, raw);
              if (key === STORE_KEY_THEME) {
                await readerStore.set(STORE_KEY_THEME, value);
                rememberPersistedSetting(key, value);
                continue;
              }
              if (key === STORE_KEY_PASSWORD_BOOK) {
                await readerStore.set(STORE_KEY_PASSWORD_BOOK, value);
                rememberPersistedSetting(key, value);
                continue;
              }
              if (isReaderPrefsKey(key) || isReaderSharedKey(key)) {
                readerPatch[key] = value;
                continue;
              }
              if (isAppPrefKey(key)) {
                appPatch[key] = value;
              }
            }
            if (Object.keys(appPatch).length) {
              const disk =
                ((await readerStore.get(STORE_KEY_APP)) as Record<string, unknown> | null) ?? {};
              await readerStore.set(
                STORE_KEY_APP,
                toAppPrefsBag({ ...disk, ...appPatch }),
              );
              for (const key of Object.keys(appPatch)) {
                if (key === "translation") continue;
                rememberPersistedSetting(key, appPatch[key]);
              }
            }
            if (Object.keys(readerPatch).length) {
              const disk =
                ((await readerStore.get(STORE_KEY_READER)) as Record<string, unknown> | null) ?? {};
              await readerStore.set(
                STORE_KEY_READER,
                toReaderStoreBag({ ...disk, ...readerPatch }, settings.translation),
              );
              for (const key of Object.keys(readerPatch)) {
                if (key === "translation") continue;
                rememberPersistedSetting(key, readerPatch[key]);
              }
              if (
                Object.prototype.hasOwnProperty.call(readerPatch, "readingMode")
                || Object.prototype.hasOwnProperty.call(readerPatch, "modeFits")
                || Object.prototype.hasOwnProperty.call(readerPatch, "zoom")
                || Object.prototype.hasOwnProperty.call(readerPatch, "renderProfile")
                || Object.prototype.hasOwnProperty.call(readerPatch, "brightness")
                || Object.prototype.hasOwnProperty.call(readerPatch, "contrast")
                || Object.prototype.hasOwnProperty.call(readerPatch, "saturation")
                || Object.prototype.hasOwnProperty.call(readerPatch, "translation")
              ) {
                snapshotDefaultComicView();
              }
            }
            if (translationTouched) {
              rememberPersistedSetting(
                "translation",
                cloneSettingsPersistValue(toRaw(settings.translation)),
              );
            }
            await readerStore.set(STORE_KEY_LOCALE, locale);
            await readerStore.save();
          });
          return;
        }
        // No store (non-Tauri): keep in-memory only.
        persistedSettingsBaseline = captureSettingsPersistBaseline();
      }),
    );
  await settingsPersistChain;
}

function normalizeHistoryItem(raw: Partial<HistoryItem> & { path?: string }): HistoryItem | null {
  const path = typeof raw.path === "string" ? raw.path.trim() : "";
  if (!path) return null;
  const index = typeof raw.index === "number" && Number.isFinite(raw.index) ? Math.max(0, Math.floor(raw.index)) : 0;
  const offset = clampOffset(raw.offset);
  const title = typeof raw.title === "string" ? raw.title : "";
  const updatedAt =
    typeof raw.updatedAt === "number" && Number.isFinite(raw.updatedAt) ? Math.max(0, raw.updatedAt) : 0;
  const view = normalizeComicViewPrefs(raw.view);
  return view
    ? { path, index, offset, title, updatedAt, view }
    : { path, index, offset, title, updatedAt };
}

function normalizeHistoryList(raw: HistoryItem[] | null | undefined): HistoryItem[] {
  if (!Array.isArray(raw)) return [];
  const out: HistoryItem[] = [];
  for (const entry of raw) {
    const item = normalizeHistoryItem(entry ?? {});
    if (item) out.push(item);
  }
  return out;
}

function sortHistoryList(items: HistoryItem[], limit: number): HistoryItem[] {
  return [...items]
    .sort((a, b) => b.updatedAt - a.updatedAt || a.path.localeCompare(b.path))
    .slice(0, Math.max(0, limit));
}

/** Insert or replace one entry on the shared disk list (by path / newer `updatedAt`). */
function upsertHistoryEntry(disk: HistoryItem[], item: HistoryItem, limit: number): HistoryItem[] {
  const next = disk.filter((entry) => entry.path !== item.path);
  const prev = disk.find((entry) => entry.path === item.path);
  if (prev && prev.updatedAt > item.updatedAt) {
    return sortHistoryList(disk, limit);
  }
  next.push(item);
  return sortHistoryList(next, limit);
}

/** Reload may fail before the first save creates `history.json` — treat as empty. */
async function readHistoryEntriesFromStore(): Promise<HistoryItem[]> {
  if (!historyStore) return [];
  try {
    await historyStore.reload({ ignoreDefaults: true });
  } catch {
    // File missing on first run (os error 2) — keep in-memory defaults.
  }
  return normalizeHistoryList(await historyStore.get<HistoryItem[]>(STORE_KEY_HISTORY));
}

async function writeHistoryEntriesToStore(items: HistoryItem[]) {
  if (!historyStore) return;
  await historyStore.set(STORE_KEY_HISTORY, items);
  await historyStore.save();
}

async function writeHistoryList(items: HistoryItem[]) {
  historyPersistChain = historyPersistChain.catch(() => {}).then(async () => {
    const limit = Math.max(0, settings.historyCount);
    const next = sortHistoryList(items, limit);
    history.value = next;
    await writeHistoryEntriesToStore(next);
  });
  await historyPersistChain;
}

async function mutateHistoryOnDisk(mutate: (disk: HistoryItem[]) => HistoryItem[]) {
  historyPersistChain = historyPersistChain.catch(() => {}).then(async () => {
    const limit = Math.max(0, settings.historyCount);
    if (!historyStore) {
      history.value = sortHistoryList(mutate(history.value), limit);
      return;
    }
    const disk = await readHistoryEntriesFromStore();
    const next = sortHistoryList(mutate(disk), limit);
    history.value = next;
    await writeHistoryEntriesToStore(next);
  });
  await historyPersistChain;
}

/** Reload disk, merge a single entry, write back — never the whole in-memory list. */
async function persistHistoryEntry(item: HistoryItem) {
  await mutateHistoryOnDisk((disk) => upsertHistoryEntry(disk, item, settings.historyCount));
}

async function setResumeSession(next: boolean) {
  if (resumeSession === next) return;
  resumeSession = next;
  if (!ready || !store) return;
  await store.set("resumeSession", next);
}

async function upsertHistory(opts?: { force?: boolean }) {
  if (!comic.value || pageCount.value === 0) return;
  if (settings.historyCount <= 0) {
    if (history.value.length) {
      await writeHistoryList([]);
    }
    return;
  }
  const offset = settings.readingMode === "scroll" ? scrollOffsetForPage(pageIndex.value) : 0;
  const view = captureComicViewPrefs();
  const item: HistoryItem = {
    path: comic.value.path,
    // Persist physical index so toggling split does not corrupt resume points.
    index: logicalToPhysical(pageIndex.value),
    offset,
    title: comic.value.title,
    updatedAt: Date.now(),
    view,
  };
  const head = history.value[0];
  if (
    !opts?.force &&
    head &&
    head.path === item.path &&
    head.index === item.index &&
    head.title === item.title &&
    Math.abs(clampOffset(head.offset) - offset) < 1e-4 &&
    comicViewPrefsEqual(head.view, view)
  ) {
    return;
  }
  await persistHistoryEntry(item);
}

async function recordRecent() {
  await upsertHistory();
}

async function rememberSession(opts?: { force?: boolean }) {
  if (!settings.autoLoadHistory) return;
  await upsertHistory(opts);
}

async function loadBookmarkFile() {
  if (!comic.value || !inTauri()) {
    bookmarks.value = [];
    return;
  }
  const text = await invoke<string>("load_bookmarks", { path: comic.value.path });
  bookmarks.value = parseBookmarks(text);
}

async function persistBookmarks() {
  if (!comic.value || !inTauri()) return;
  if (bookmarks.value.length === 0) {
    await invoke("delete_bookmarks", { path: comic.value.path });
    return;
  }
  await invoke("save_bookmarks", {
    path: comic.value.path,
    content: serializeBookmarks(bookmarks.value),
  });
}

async function syncTitle() {
  const title = titleText.value;
  document.title = title;
  if (inTauri()) await getCurrentWindow().setTitle(title);
}

function tickClock() {
  const clockLocale = { "zh-CN": "zh-CN", "zh-TW": "zh-TW", en: "en-GB", ja: "ja-JP", ko: "ko-KR" }[i18n.global.locale.value];
  clock.value = new Date().toLocaleTimeString(clockLocale, {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export async function exitApp() {
  try {
    await rememberSession();
    await persistSettings();
    await persistWindowState();
  } catch (error) {
    console.error(error);
  }
  if (inTauri()) await getCurrentWindow().close();
}

export async function relaunchApp() {
  try {
    await rememberSession();
    await persistSettings();
    await persistWindowState();
  } catch (error) {
    console.error(error);
  }
  if (!inTauri()) {
    window.location.reload();
    return;
  }
  await invoke("relaunch_app");
}

export function imageSrc(logical: number): string {
  return physicalImageSrc(logicalToPhysical(logical));
}

function neuralSeekColor(logical: number): string {
  const physical = logicalToPhysical(logical);
  if (neuralRunningIndex.value === physical) return "var(--neural-running)";
  if (neuralDoneFlags.value[physical]) return "var(--neural-done)";
  return "";
}

/**
 * Seek-bar neural gradient in logical slots.
 * When split is on, both halves of a physical page share the same done/running mark
 * so a finished page still spans ~one source-page width on the bar.
 */
export const neuralSeekGradientUi = computed(() => {
  if (!splitDoublePages.value) return neuralSeekGradient.value;
  const n = pageCount.value;
  if (n <= 0) return "none";
  void neuralDoneFlags.value;
  void neuralRunningIndex.value;
  type Seg = { start: number; end: number; color: string };
  const segs: Seg[] = [];
  let i = 0;
  while (i < n) {
    const color = neuralSeekColor(i);
    if (!color) {
      i += 1;
      continue;
    }
    let end = i + 1;
    while (end < n && neuralSeekColor(end) === color) end += 1;
    segs.push({ start: i, end, color });
    i = end;
  }
  if (!segs.length) return "none";
  const pct = (index: number) => {
    if (n <= 1) return index <= 0 ? 0 : 100;
    return Math.min(100, (index / (n - 1)) * 100);
  };
  const parts: string[] = [];
  let cursor = 0;
  for (const seg of segs) {
    if (seg.start > cursor) {
      parts.push(`transparent ${pct(cursor)}%`, `transparent ${pct(seg.start)}%`);
    }
    parts.push(`${seg.color} ${pct(seg.start)}%`, `${seg.color} ${pct(seg.end)}%`);
    cursor = seg.end;
  }
  if (cursor < n) {
    parts.push(`transparent ${pct(cursor)}%`, "transparent 100%");
  }
  return `linear-gradient(to right, ${parts.join(", ")})`;
});

async function loadDemo(): Promise<boolean> {
  if (!import.meta.env.DEV) return false;
  if (!new URLSearchParams(location.search).has("demo")) return false;
  const colors = ["#243044", "#3a2a22", "#1e3328", "#332433", "#2c2c2c"];
  const urls: string[] = [];
  const pages: PageInfo[] = [];
  for (let index = 0; index < 24; index += 1) {
    const chapter = Math.floor(index / 4) + 1;
    const number = (index % 4) + 1;
    const name = `${chapter}_${String(number).padStart(2, "0")}.jpg`;
    const height = 700 + ((index * 137) % 900);
    urls.push(await paintDemo(index, 900, height, colors[index % colors.length] ?? "#222", name));
    pages.push({ name, relPath: name, width: 900, height });
  }
  setDemoUrls(urls);
  comic.value = {
    sessionId: 1,
    title: "Demo",
    path: "demo",
    pages,
    extracting: false,
    initialIndex: null,
    protocolOrigin: "demo",
  };
  pageIndex.value = 0;
  scrollOffset.value = 0;
  noteScrollOffsetPage(-1);
  void syncTitle();
  return true;
}

function paintDemo(index: number, width: number, height: number, color: string, name: string) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext("2d");
  if (!context) return Promise.resolve("");
  context.fillStyle = color;
  context.fillRect(0, 0, width, height);
  context.strokeStyle = "rgba(255,255,255,.45)";
  context.lineWidth = 8;
  context.strokeRect(24, 24, width - 48, height - 48);
  context.fillStyle = "#f3f3f3";
  context.font = "72px sans-serif";
  context.fillText(String(index + 1), 48, 140);
  context.font = "32px sans-serif";
  context.fillText(name, 48, 200);
  return new Promise<string>((resolve) => {
    canvas.toBlob((blob) => resolve(blob ? URL.createObjectURL(blob) : ""), "image/png");
  });
}

function runShortcutAction(action: ShortcutActionId) {
  switch (action) {
    case "openArchive":
      // These three already call `once()` internally.
      void openArchiveDialog();
      return;
    case "openFolder":
      void openFolderDialog();
      return;
    case "openNewWindow":
      void openNewWindow();
      return;
    case "saveImage":
      if (!comic.value) return;
      once(() => {
        void saveImage(pageIndex.value);
      });
      return;
    case "copyImage":
      if (!comic.value) return;
      once(() => {
        void copyImage();
      });
      return;
    case "imageInfo":
      if (!comic.value) return;
      once(() => {
        openImageInfo();
      });
      return;
    case "closeComic":
      if (!comic.value) return;
      once(() => {
        void closeComic();
      });
      return;
    case "closeWindow":
      once(() => {
        void exitApp();
      });
      return;
    case "settings":
      once(() => {
        openSettings();
      });
      return;
    case "logs":
      once(() => {
        void openLogs();
      });
      return;
    case "theme":
      once(() => toggleTheme());
      return;
    case "minimalist":
      if (fullscreen.value) return;
      once(() => toggleMinimalist());
      return;
    case "colorAdjust":
      once(() => {
        colorAdjustOpen.value = !colorAdjustOpen.value;
      });
      return;
    case "ocrTranslate":
      if (!comic.value || (!ocrEnabled.value && !canEnableTranslation())) return;
      once(() => {
        void toggleTranslationMode();
      });
      return;
    case "ocrRetranslate":
      if (!comic.value || !canEnableTranslation()) return;
      once(() => {
        void retranslateCurrentPage();
      });
      return;
    case "fullscreen":
      void toggleFullscreen();
      return;
    case "panel":
      if (!comic.value) return;
      once(() => toggleSidePanel());
      return;
    case "thumbnails":
      if (!comic.value) return;
      once(() => toggleThumbnails());
      return;
    case "bookDir":
      if (!comic.value) return;
      once(() => toggleBookDir());
      return;
    case "magnifier":
      if (!comic.value) return;
      once(() => toggleMagnifier());
      return;
    case "bookmark":
      if (!comic.value) return;
      once(() => togglePageBookmark());
      return;
    case "rotate":
      if (!comic.value) return;
      once(() => rotatePageClockwise());
      return;
    case "rotateCcw":
      if (!comic.value) return;
      once(() => rotatePageCounterClockwise());
      return;
    case "play":
      if (!comic.value) return;
      once(() => togglePlay());
      return;
    case "first":
      if (!comic.value) return;
      setIndex(0, settings.readingMode === "scroll");
      return;
    case "last":
      if (!comic.value) return;
      setIndex(pageCount.value - 1, settings.readingMode === "scroll");
      return;
    case "prev":
      if (!comic.value) return;
      if (settings.readingMode === "scroll") setIndex(pageIndex.value - 1, true);
      else turn(false);
      return;
    case "next":
      if (!comic.value) return;
      if (settings.readingMode === "scroll") setIndex(pageIndex.value + 1, true);
      else turn(true);
      return;
    case "nextSpace":
      advanceLikeStageClick(true);
      return;
    case "scrollUp":
      if (!comic.value || settings.readingMode !== "scroll") return;
      resetPlayClock();
      scrollByDelta?.(-scrollStepPx());
      return;
    case "scrollDown":
      if (!comic.value || settings.readingMode !== "scroll") return;
      resetPlayClock();
      scrollByDelta?.(scrollStepPx());
      return;
  }
}

export function handleKey(event: KeyboardEvent) {
  // WebView Find-in-page (F3 / Ctrl+F); also blocked at host on Windows.
  if (
    event.key === "F3"
    || ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "f")
  ) {
    event.preventDefault();
  }
  const target = event.target;
  if (target instanceof HTMLElement) {
    const tag = target.tagName;
    if (tag === "INPUT" || tag === "TEXTAREA" || target.isContentEditable) return;
  }
  if (event.key === "Alt") {
    event.preventDefault();
    altDown.value = true;
    return;
  }
  if (event.key === "Escape") {
    if (runtimeRestartOpen.value) {
      event.preventDefault();
      return;
    }
    if (closeDialogs()) {
      event.preventDefault();
      return;
    }
    if (fullscreen.value) {
      event.preventDefault();
      void toggleFullscreen();
      return;
    }
    if (settings.minimalist) {
      event.preventDefault();
      toggleMinimalist();
    }
    return;
  }
  if (
    runtimeRestartOpen.value
    || filePasswordPrompt.value
    || settingsOpen.value
    || shortcutsOpen.value
    || bookmarkDialog.open
    || chapterRuleOpen.value
    || aboutOpen.value
    || ocrAssetsOpen.value
    || detectorAssetsOpen.value
    || neuralAssetsOpen.value
  ) {
    return;
  }
  const accel = keyboardEventToAccelerator(event);
  if (!accel) return;
  if (normalizeAccelerator(accel) === normalizeAccelerator(FIXED_DEVTOOLS_ACCEL)) {
    event.preventDefault();
    void toggleDevtools();
    return;
  }
  const action = matchShortcutAction(accel, shortcutBindings.value);
  if (!action) return;
  if (colorAdjustOpen.value && action !== "colorAdjust") return;
  if (
    (action === "scrollUp" || action === "scrollDown")
    && (event.key === "ArrowUp" || event.key === "ArrowDown")
  ) {
    return;
  }
  if (action === "copyImage" && (document.getSelection()?.toString().trim() ?? "")) {
    return;
  }
  event.preventDefault();
  runShortcutAction(action);
}

export function handleKeyUp(event: KeyboardEvent) {
  if (event.key === "Alt") altDown.value = false;
}
