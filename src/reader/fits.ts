import type { ReadingMode } from "../lib/spread";
import type {
  FitMode,
  ModeFitSettings,
  ModeFits,
  ReadingDirection,
} from "./types";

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
