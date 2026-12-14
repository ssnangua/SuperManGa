import { invoke } from "@tauri-apps/api/core";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Resolved absolute data root for this launch. */
export async function getCacheDir(): Promise<string> {
  if (!inTauri()) return "";
  return invoke<string>("get_cache_dir");
}

/** Default data root for this launch (Windows: exe-adjacent; else OS app data). Not a custom pin. */
export async function getDefaultDataDir(): Promise<string> {
  if (!inTauri()) return "";
  return invoke<string>("get_default_data_dir");
}

/** Absolute path to reader.json inside the data root. */
export async function getReaderStorePath(): Promise<string> {
  if (!inTauri()) return "reader.json";
  return invoke<string>("get_reader_store_path");
}

/** Absolute path to history.json inside the data root. */
export async function getHistoryStorePath(): Promise<string> {
  if (!inTauri()) return "history.json";
  return invoke<string>("get_history_store_path");
}

/** Empty path clears custom and returns to default. */
export async function setCacheDir(path: string): Promise<string> {
  if (!inTauri()) return path;
  return invoke<string>("set_cache_dir", { path });
}

export async function migrateCacheDir(from: string, to: string): Promise<string> {
  if (!inTauri()) return to;
  return invoke<string>("migrate_cache_dir", { from, to });
}

export async function comicCacheStatus(): Promise<{ bytes: number }> {
  if (!inTauri()) return { bytes: 0 };
  return invoke<{ bytes: number }>("comic_cache_status");
}

export async function clearComicCache(): Promise<void> {
  if (!inTauri()) return;
  await invoke("clear_comic_cache");
}

export async function coverCacheStatus(): Promise<{ bytes: number }> {
  if (!inTauri()) return { bytes: 0 };
  return invoke<{ bytes: number }>("cover_cache_status");
}

export async function clearCoverCache(): Promise<void> {
  if (!inTauri()) return;
  await invoke("clear_cover_cache");
}

export async function ocrCacheStatus(): Promise<{ bytes: number }> {
  if (!inTauri()) return { bytes: 0 };
  return invoke<{ bytes: number }>("ocr_cache_status");
}

export async function clearOcrCache(): Promise<void> {
  if (!inTauri()) return;
  await invoke("clear_ocr_cache");
}
