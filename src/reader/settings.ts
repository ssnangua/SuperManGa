import { computed, reactive, toRaw, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCacheDir } from "../lib/cacheDir";
import { normalizePasswordBook } from "../lib/passwordBook";
import {
  STORE_KEY_APP,
  STORE_KEY_LOCALE,
  STORE_KEY_PASSWORD_BOOK,
  STORE_KEY_READER,
  STORE_KEY_THEME,
  patchReaderStore,
  patchReaderStoreKey,
  readReaderStore,
} from "../lib/settingsStore";
import {
  defaultTranslationSettings,
  mergeTranslationSettings,
  pickTranslationSessionPrefs,
  stripTranslationSessionPrefs,
} from "../lib/translation/defaults";
import {
  hydrateTranslationSecretsFromVault,
  persistTranslationSecretsToVault,
  stripTranslationSecretsForDisk,
  syncAiApiKeyIntoVendorSlot,
} from "../lib/translation/secrets";
import type {
  SharedTranslationSettings,
  TranslationSessionPrefs,
  TranslationSettings,
} from "../lib/translation/types";
import { i18n, isLocale, type Locale } from "../i18n";
import { createDefaultChapterRules, resolveChapterRules } from "../lib/chapterRules";
import type { ReadingMode } from "../lib/spread";
import { withStoreWriteLock } from "../lib/storeWriteLock";
import { applyDocumentTheme, readUiBoot } from "../lib/uiThemeHint";
import { NEURAL_TARGET_SIZE_DEFAULT } from "../lib/render/neural";
import { normalizeRenderProfile, type RenderProfile } from "../lib/render/profile";
import {
  DEFAULT_SHORTCUTS,
  FIXED_DEVTOOLS_ACCEL,
  FIXED_LOGS_ACCEL,
  acceleratorToDisplayText,
  isEditableShortcut,
  mergeShortcutBindings,
  normalizeAccelerator,
  shortcutOverrides,
  titleWithShortcut,
  type ShortcutActionId,
  type ShortcutBindingMap,
} from "../lib/shortcuts";
import { inTauri } from "./env";
import {
  defaultModeFits,
  normalizeModeFits,
  normalizeReadingMode,
} from "./fits";
import { ARCHIVE_EXTS } from "./paths";
import { readerRuntime } from "./runtime";
import type {
  AppSettings,
  ModeFitSettings,
  PlayIntervalStepMode,
  PlayScrollMode,
  ReaderPrefs,
  ScrollTrackBehavior,
  Settings,
  SpreadAlign,
  ThemeName,
} from "./types";
import { snapshotDefaultComicView } from "./view";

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

export function mergeLoadedTranslation(
  shared: Partial<SharedTranslationSettings> | null | undefined,
  session: Partial<TranslationSessionPrefs> | null | undefined,
): TranslationSettings {
  return mergeTranslationSettings({ ...(shared ?? {}), ...(session ?? {}) });
}

export function pickReaderPrefsWithoutTranslation(
  raw: Record<string, unknown>,
): Record<string, unknown> {
  const out = pickKeyedFields(raw, READER_PREFS_KEYS);
  delete out.translation;
  return out;
}

export function pickReaderSharedFields(
  raw: Record<string, unknown> | null | undefined,
): Record<string, unknown> {
  return pickKeyedFields(raw ?? {}, READER_SHARED_KEYS);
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

export function clampInt(value: unknown, min: number, max: number, fallback: number) {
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

function normalizeThemeBackgroundColors(
  raw: unknown,
): { dark: string; light: string } {
  const bag = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  return {
    dark: normalizeHexColor(bag.dark, canvasColor.dark),
    light: normalizeHexColor(bag.light, canvasColor.light),
  };
}

export function alignCanvas() {
  const theme = themeKey(settings.theme);
  settings.themeBackgroundColors = normalizeThemeBackgroundColors(settings.themeBackgroundColors);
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

export function applySettings(saved: Partial<Settings>) {
  // Avoid Object.assign(defaultSettings()) briefly writing theme:"dark" then the
  // real value — that used to schedule stale persist/notify of dark.
  const prevBroadcast = readerRuntime.suppressPeerUiBroadcast;
  const prevPersist = readerRuntime.suppressSettingsPersist;
  readerRuntime.suppressPeerUiBroadcast = true;
  readerRuntime.suppressSettingsPersist = true;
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
    readerRuntime.suppressPeerUiBroadcast = prevBroadcast;
    readerRuntime.suppressSettingsPersist = prevPersist;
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

export const zoom = computed(() => settings.zoom);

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
    if (!readerRuntime.ready || readerRuntime.suppressPeerUiBroadcast) return;
    const epoch = ++themeSyncEpoch;
    // Persist first — other processes pick up theme via reader.json watch.
    void (async () => {
      try {
        await persistSettings();
      } catch {
        // First launch may not have reader.json yet; the theme patch below still writes it.
      }
      if (epoch !== themeSyncEpoch) return;
      if (inTauri()) {
        try {
          await patchReaderStoreKey(STORE_KEY_THEME, next);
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

export function setZoom(value: number) {
  const next = Number(value);
  settings.zoom = Number.isFinite(next)
    ? Math.max(settings.minZoom, Math.min(settings.maxZoom, next))
    : 1;
}

export function asRecord(value: unknown): Record<string, unknown> | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  return value as Record<string, unknown>;
}

export async function reloadSettingsFromDisk(): Promise<void> {
  const root = await readReaderStore();
  if (!root) return;
  readerRuntime.suppressSettingsPersist = true;
  readerRuntime.suppressPeerUiBroadcast = true;
  try {
    const savedApp = asRecord(root[STORE_KEY_APP]) as Partial<AppSettings> | null;
    const savedReader = asRecord(root[STORE_KEY_READER]);
    const savedTheme = root[STORE_KEY_THEME] as ThemeName | undefined;
    const savedPasswordBook = root[STORE_KEY_PASSWORD_BOOK];
    const savedLocale = root[STORE_KEY_LOCALE] as Locale | undefined;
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
    if (isLocale(savedLocale)) {
      readerRuntime.persistedLocale = savedLocale;
      if (i18n.global.locale.value !== savedLocale) {
        i18n.global.locale.value = savedLocale;
        await readerRuntime.syncTitle();
      }
    }
    void syncAppNetworkConfig();
  } finally {
    readerRuntime.suppressPeerUiBroadcast = false;
    readerRuntime.suppressSettingsPersist = false;
  }
}

/** Pull latest shared password book from disk into `settings.passwordBook`. */
export async function reloadPasswordBookFromDisk(): Promise<string[]> {
  const root = await readReaderStore();
  if (!root) return settings.passwordBook.slice();
  await reloadSettingsFromDisk();
  return settings.passwordBook.slice();
}

export async function persistPasswordBookNow(book: string[]) {
  settings.passwordBook = normalizePasswordBook(book);
  dirtySettingsKeys.add("passwordBook");
  await persistSettings();
}

export async function savePasswordBookList(book: string[]) {
  await persistPasswordBookNow(book);
}

export async function setLocale(next: Locale, opts?: { fromPeer?: boolean }) {
  i18n.global.locale.value = next;
  if (!opts?.fromPeer) {
    await persistSettings();
  }
  await readerRuntime.syncTitle();
}

export async function syncCacheDirFromBackend() {
  if (!inTauri()) return;
  try {
    // Resolved path is for UI only — do not write it back as a custom pin.
    settings.cacheDir = await getCacheDir();
  } catch {
    settings.cacheDir = "";
  }
}

let settingsPersistTimer = 0;
let settingsPersistChain: Promise<void> = Promise.resolve();
export function schedulePersistSettings() {
  if (!readerRuntime.ready) return;
  window.clearTimeout(settingsPersistTimer);
  settingsPersistTimer = window.setTimeout(() => {
    void persistSettings();
  }, 250);
}

/**
 * Top-level settings/reader keys this process mutated since the last successful persist.
 * Persist sends only these to the backend, which merges them into the current file.
 */
export const dirtySettingsKeys = new Set<string>();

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

export function captureSettingsPersistBaseline(): Record<string, unknown> {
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

export function collectDirtySettingsKeys() {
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

export async function persistSettings() {
  if (!readerRuntime.ready) return;
  window.clearTimeout(settingsPersistTimer);
  settingsPersistChain = settingsPersistChain
    .catch(() => {})
    .then(() =>
      withStoreWriteLock(async () => {
        collectDirtySettingsKeys();
        const dirtyKeys = Array.from(dirtySettingsKeys);
        dirtySettingsKeys.clear();
        if (!inTauri()) {
          persistedSettingsBaseline = captureSettingsPersistBaseline();
          return;
        }
        const locale = i18n.global.locale.value;
        const localeChanged = readerRuntime.persistedLocale !== locale;
        if (!dirtyKeys.length && !localeChanged) {
          return;
        }
        const patch: Record<string, unknown> = {};
        if (localeChanged) {
          patch[STORE_KEY_LOCALE] = locale;
        }
        if (dirtyKeys.length) {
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
          const raw = toRaw(settings) as Record<string, unknown>;
          const appPatch: Record<string, unknown> = {};
          const readerPatch: Record<string, unknown> = {};
          let translationTouched = false;
          for (const key of dirtyKeys) {
            if (SETTINGS_PERSIST_SKIP.has(key)) continue;
            if (key === "translation") {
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
              patch[STORE_KEY_THEME] = value;
              rememberPersistedSetting(key, value);
              continue;
            }
            if (key === STORE_KEY_PASSWORD_BOOK) {
              patch[STORE_KEY_PASSWORD_BOOK] = value;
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
            patch[STORE_KEY_APP] = appPatch;
            for (const key of Object.keys(appPatch)) {
              if (key === "translation") continue;
              rememberPersistedSetting(key, appPatch[key]);
            }
          }
          if (Object.keys(readerPatch).length) {
            patch[STORE_KEY_READER] = readerPatch;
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
        }
        if (!Object.keys(patch).length) return;
        await patchReaderStore(patch);
        if (localeChanged) readerRuntime.persistedLocale = locale;
      }),
    );
  await settingsPersistChain;
}

export async function setResumeSession(next: boolean) {
  if (readerRuntime.resumeSession === next) return;
  readerRuntime.resumeSession = next;
  if (!readerRuntime.ready || !inTauri()) return;
  await patchReaderStoreKey("resumeSession", next);
}

export function markSettingsPersistBaseline() {
  persistedSettingsBaseline = captureSettingsPersistBaseline();
}

export function startSettingsPersistWatch() {
  watch(
    settings,
    () => {
      if (!readerRuntime.ready || readerRuntime.suppressSettingsPersist) return;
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
      if (!readerRuntime.ready) return;
      void syncAppNetworkConfig();
    },
  );
}
