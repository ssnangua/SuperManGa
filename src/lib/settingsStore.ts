import { invoke } from "@tauri-apps/api/core";

/** App-wide prefs in `reader.json` (update, proxy, translation services, shell). */
export const STORE_KEY_APP = "app";
/** Reader-window prefs in `reader.json`. */
export const STORE_KEY_READER = "reader";
/** UI theme shared by every window. */
export const STORE_KEY_THEME = "theme";
/** UI locale shared by every window. */
export const STORE_KEY_LOCALE = "locale";
/** Shared archive/PDF password list. */
export const STORE_KEY_PASSWORD_BOOK = "passwordBook";
/** Recent-open list in `history.json`. */
export const STORE_KEY_HISTORY = "entries";
/** Reader / convert / log window geometry. */
export const STORE_KEY_READER_WINDOW = "readerWindow";
export const STORE_KEY_CONVERT_WINDOW = "convertWindow";
export const STORE_KEY_LOG_WINDOW = "logWindow";

export type ReaderStoreSnapshot = Record<string, unknown>;

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Read `reader.json`. Missing file returns `null` and does not create it. */
export async function readReaderStore(): Promise<ReaderStoreSnapshot | null> {
  if (!inTauri()) return null;
  const raw = await invoke<ReaderStoreSnapshot | null>("read_reader_store");
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  return raw;
}

/** Merge top-level keys into `reader.json`. `app` / `reader` merge nested fields. */
export async function patchReaderStore(patch: Record<string, unknown>): Promise<void> {
  if (!inTauri()) return;
  if (!Object.keys(patch).length) return;
  await invoke("patch_reader_store", { patch });
}

/** Replace one top-level `reader.json` key. Peers reload via the file watcher. */
export async function patchReaderStoreKey(key: string, value: unknown): Promise<void> {
  if (!inTauri()) return;
  await invoke("patch_reader_store_key", { key, value });
}

export async function readPasswordBookFromDisk(): Promise<unknown> {
  const root = await readReaderStore();
  return root?.[STORE_KEY_PASSWORD_BOOK];
}

/** Read `history.json` entries. Missing file returns an empty list and does not create it. */
export async function readHistoryEntries(): Promise<unknown> {
  if (!inTauri()) return [];
  const raw = await invoke<Record<string, unknown> | null>("read_history_store");
  if (!raw || typeof raw !== "object") return [];
  return raw[STORE_KEY_HISTORY] ?? [];
}

/** Write `history.json` from the list being saved, creating the file on this write. */
export async function writeHistoryEntries(entries: unknown): Promise<void> {
  if (!inTauri()) return;
  await invoke("write_history_store", { entries });
}
