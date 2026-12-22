import { invoke } from "@tauri-apps/api/core";

export const ARCHIVE_EXTS = [
  "zip",
  "cbz",
  "rar",
  "cbr",
  "7z",
  "epub",
  "pdf",
  "mobi",
  "azw3",
  "azw",
] as const;

const ARCHIVE_EXT_SET = new Set<string>(ARCHIVE_EXTS);

export function pathExtension(path: string): string {
  const name = path.replace(/\\/g, "/").split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

/** Drop/open whitelist: known comic extensions, or a real directory (no-ext files rejected). */
export async function isOpenableComicPath(path: string): Promise<boolean> {
  const trimmed = path.trim();
  if (!trimmed) return false;
  const ext = pathExtension(trimmed);
  if (ARCHIVE_EXT_SET.has(ext)) return true;
  if (ext) return false;
  try {
    return await invoke<boolean>("path_is_dir", { path: trimmed });
  } catch {
    return false;
  }
}

export async function firstOpenableComicPath(paths: string[]): Promise<string | undefined> {
  for (const path of paths) {
    if (await isOpenableComicPath(path)) return path.trim();
  }
  return undefined;
}
