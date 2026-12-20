import { invoke } from "@tauri-apps/api/core";
import type { Store } from "@tauri-apps/plugin-store";
import { withReaderJsonLock } from "./readerJsonLock";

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

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Replace one top-level `reader.json` key. Peers reload via the file watcher. */
export async function patchReaderStoreKey(
  store: Store,
  key: string,
  value: unknown,
): Promise<void> {
  if (inTauri()) {
    await invoke("patch_reader_store_key", { key, value });
    try {
      await store.reload({ ignoreDefaults: true });
    } catch {
      // ignore
    }
    return;
  }
  await withReaderJsonLock(async () => {
    await store.reload({ ignoreDefaults: true });
    await store.set(key, value);
    await store.save();
  });
}

export async function readPasswordBookFromDisk(store: Store): Promise<unknown> {
  await store.reload({ ignoreDefaults: true });
  return store.get(STORE_KEY_PASSWORD_BOOK);
}
