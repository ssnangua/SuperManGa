/** Cross-process lock for `reader.json` RMW (pairs with Rust lock_reader_json). */

import { invoke } from "@tauri-apps/api/core";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Hold the reader.json lock for the duration of `fn` (reload → patch → save). */
export async function withReaderJsonLock<T>(fn: () => Promise<T>): Promise<T> {
  if (!inTauri()) return fn();
  await invoke("lock_reader_json");
  try {
    return await fn();
  } finally {
    try {
      await invoke("unlock_reader_json");
    } catch {
      // ignore unlock errors on teardown
    }
  }
}
