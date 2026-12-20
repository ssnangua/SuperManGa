/** Persist window size / position. Restore happens in Rust before first show. */

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Store } from "@tauri-apps/plugin-store";
import { syncDisplayScale } from "./displayScale";
import { withReaderJsonLock } from "./readerJsonLock";
import { withStoreWriteLock } from "./storeWriteLock";
import { STORE_KEY_READER_WINDOW } from "./settingsStore";

const SAVE_MS = 300;

export type WindowState = {
  x: number;
  y: number;
  width: number;
  height: number;
  maximized: boolean;
};

export type WindowStateOptions = {
  key?: string;
  minWidth?: number;
  minHeight?: number;
};

let storeRef: Store | null = null;
let storeKey = STORE_KEY_READER_WINDOW;
let minWidth = 720;
let minHeight = 480;
let saveTimer = 0;
let normal: Pick<WindowState, "x" | "y" | "width" | "height"> | null = null;
let listening = false;

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function isState(value: unknown): value is WindowState {
  if (!value || typeof value !== "object") return false;
  const item = value as Record<string, unknown>;
  return (
    typeof item.x === "number" &&
    typeof item.y === "number" &&
    typeof item.width === "number" &&
    typeof item.height === "number" &&
    typeof item.maximized === "boolean" &&
    Number.isFinite(item.x) &&
    Number.isFinite(item.y) &&
    Number.isFinite(item.width) &&
    Number.isFinite(item.height)
  );
}

async function readGeometry(): Promise<WindowState> {
  const win = getCurrentWindow();
  const factor = await win.scaleFactor();
  const pos = await win.outerPosition();
  // setSize restores inner size; outerSize includes the Win32 frame and grows each launch.
  const size = await win.innerSize();
  const maximized = await win.isMaximized();
  return {
    x: Math.round(pos.x / factor),
    y: Math.round(pos.y / factor),
    width: Math.round(size.width / factor),
    height: Math.round(size.height / factor),
    maximized,
  };
}

function clampState(state: WindowState): WindowState {
  return {
    ...state,
    width: Math.max(minWidth, state.width),
    height: Math.max(minHeight, state.height),
  };
}

export async function persistWindowState() {
  if (!storeRef) return;
  await withStoreWriteLock(async () => {
    try {
      if (await getCurrentWindow().isMinimized()) return;
      const current = await readGeometry();
      if (!current.maximized) {
        normal = {
          x: current.x,
          y: current.y,
          width: current.width,
          height: current.height,
        };
      }
      const base = normal ?? current;
      const payload = clampState({
        x: base.x,
        y: base.y,
        width: base.width,
        height: base.height,
        maximized: current.maximized,
      });
      // Write only this window's geometry key — never rewrite peer keys from a stale cache.
      if (inTauri()) {
        await invoke("patch_reader_store_key", { key: storeKey, value: payload });
        await storeRef!.reload({ ignoreDefaults: true });
        return;
      }
      await withReaderJsonLock(async () => {
        await storeRef!.reload({ ignoreDefaults: true });
        await storeRef!.set(storeKey, payload);
        await storeRef!.save();
      });
    } catch (error) {
      console.error("persist window state failed", error);
    }
  });
}

function schedulePersist() {
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    void persistWindowState();
  }, SAVE_MS);
}

export async function initWindowState(store: Store, options: WindowStateOptions = {}) {
  storeRef = store;
  storeKey = options.key ?? STORE_KEY_READER_WINDOW;
  minWidth = options.minWidth ?? 720;
  minHeight = options.minHeight ?? 480;
  // Geometry is restored on the Rust side before the window is shown.
  try {
    const saved = await store.get<unknown>(storeKey);
    if (isState(saved)) {
      const clamped = clampState(saved);
      normal = {
        x: clamped.x,
        y: clamped.y,
        width: clamped.width,
        height: clamped.height,
      };
    } else {
      const current = await readGeometry();
      if (!current.maximized) {
        normal = {
          x: current.x,
          y: current.y,
          width: current.width,
          height: current.height,
        };
      }
    }
  } catch (error) {
    console.error("init window state failed", error);
  }

  if (listening) return;
  listening = true;
  const win = getCurrentWindow();
  await win.onResized(() => schedulePersist());
  await win.onMoved(() => schedulePersist());
  await win.onScaleChanged(() => {
    syncDisplayScale();
    schedulePersist();
  });
}
