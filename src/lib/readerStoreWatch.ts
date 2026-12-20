/** Listen for `reader.json` changes detected by the Rust store watcher. */

import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export const READER_STORE_CHANGED_EVENT = "reader-store-changed";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Subscribe to config-file changes. Returns an unlisten function (noop outside Tauri). */
export async function listenReaderStoreChanged(
  onChange: () => void,
): Promise<UnlistenFn> {
  if (!inTauri()) return () => {};
  return listen(READER_STORE_CHANGED_EVENT, () => {
    onChange();
  });
}
