import type { ReadingMode } from "../lib/spread";
import type { RenderProfile } from "../lib/render/profile";
import type { ChapterFilenameRule } from "../lib/chapterRules";
import type { ShortcutActionId } from "../lib/shortcuts";
import type {
  SharedTranslationSettings,
  TranslationSessionPrefs,
  TranslationSettings,
} from "../lib/translation/types";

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

export type ThemeName = "dark" | "light";

export type FitMode = "auto" | "window" | "original" | "fixedWidth" | "originalScale";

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
export type PageRotation = 0 | 90 | 180 | 270;

export type SettingsTabId =
  | "general"
  | "reading"
  | "neural"
  | "translate"
  | "proxy"
  | "system";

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
  /** Reading-stage color per UI theme. */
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
    /** Active reading-stage color (mirrors `themeBackgroundColors[theme]`). */
    backgroundColor: string;
    translation: TranslationSettings;
  };
