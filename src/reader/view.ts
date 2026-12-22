import { normalizeTextDetectorId } from "../lib/ocr/detectors";
import { clampSourceLangForOcrEngine, normalizeOcrEngineId } from "../lib/ocr/engines";
import { defaultTranslationSettings } from "../lib/translation/defaults";
import type { ReadingMode } from "../lib/spread";
import { normalizeRenderProfile } from "../lib/render/profile";
import {
  normalizeModeFit,
  normalizeModeFits,
  normalizeReadingMode,
} from "./fits";
import { modeFit, normalizeColorPercent, setZoom, settings } from "./settings";
import { readerRuntime } from "./runtime";
import { isolateCover, splitDoublePages } from "./state";
import type { ComicViewPrefs, ModeFitSettings } from "./types";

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

export function captureComicViewPrefs(): ComicViewPrefs {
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

export function defaultComicViewPrefs(): ComicViewPrefs {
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

export function normalizeComicViewPrefs(raw: unknown): ComicViewPrefs | null {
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

export function snapshotDefaultComicView(savedReader?: Record<string, unknown> | null) {
  if (savedReader) {
    const readingMode = normalizeReadingMode(savedReader.readingMode);
    const fits = normalizeModeFits(savedReader.modeFits);
    readerRuntime.defaultComicView = {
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
  readerRuntime.defaultComicView = defaultComicViewPrefs();
}

function comicViewFallbackPrefs(): ComicViewPrefs {
  return readerRuntime.defaultComicView ?? defaultComicViewPrefs();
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

export function comicViewPrefsEqual(left: ComicViewPrefs | undefined, right: ComicViewPrefs): boolean {
  const normalized = normalizeComicViewPrefs(left);
  if (!normalized) return false;
  try {
    return JSON.stringify(normalized) === JSON.stringify(right);
  } catch {
    return false;
  }
}

/** Apply a comic view. `reader.json` is synced afterwards so it matches the last opened comic. */
export function applyComicViewPrefs(prefs: ComicViewPrefs) {
  const next = resolveComicViewPrefs(prefs);
  const prevPersist = readerRuntime.suppressSettingsPersist;
  readerRuntime.suppressSettingsPersist = true;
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
    readerRuntime.suppressSettingsPersist = prevPersist;
  }
  snapshotDefaultComicView();
}
