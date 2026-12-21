import { invoke } from "@tauri-apps/api/core";
import { ref } from "vue";

export type BookDirEntry = {
  name: string;
  path: string;
  kind: "dir" | "file" | string;
};

export type CoverPeek = { key: string };
export type CoverPage = { index: number; name: string };
export type TypeIconPeek = { key: string };

/** Fired when a raw cover has been compacted to WebP (raw deleted). */
export const BOOK_DIR_COVER_READY = "book-dir-cover-ready";

/**
 * Reader-openable extensions + folder sentinel — warm / refresh these on idle.
 * Keep in sync with `OPENABLE_EXTS` in `book_dir.rs`.
 */
export const TYPE_ICON_WARM_KEYS = [
  "folder",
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

/** Bumped after a forced disk refresh so WebView reloads overwritten PNGs. */
export const typeIconEpoch = ref(0);

/** Strip `covers/` + `.webp` / `.src.ext` → stable cache id. */
export function coverKeyBase(key: string): string {
  const name = key.replace(/^covers\//i, "").split("/").pop() ?? key;
  return name.replace(/\.webp$/i, "").replace(/\.src\.[^.]+$/i, "");
}

export function coverAssetUrl(key: string, bust?: string | number): string {
  if (!key) return "";
  const origin = /Windows|Android/i.test(navigator.userAgent)
    ? "http://cover.localhost"
    : "cover://localhost";
  const path = key
    .replace(/\\/g, "/")
    .split("/")
    .filter(Boolean)
    .map((part) => encodeURIComponent(part))
    .join("/");
  const url = `${origin}/${path}`;
  if (bust == null || bust === "") return url;
  return `${url}?v=${encodeURIComponent(String(bust))}`;
}

/** Cover protocol URL for a type-icon key, with optional epoch cache-bust. */
export function typeIconAssetUrl(key: string): string {
  const base = coverAssetUrl(key);
  if (!base) return "";
  const epoch = typeIconEpoch.value;
  return epoch > 0 ? `${base}?e=${epoch}` : base;
}

export async function listBookDir(dir: string): Promise<BookDirEntry[]> {
  return invoke<BookDirEntry[]>("list_book_dir", { dir });
}

export async function peekBookCover(options: {
  path: string;
  passwords?: string[];
  locale: string;
  pdfRasterize?: boolean;
}): Promise<CoverPeek> {
  return invoke<CoverPeek>("peek_book_cover", {
    path: options.path,
    passwords: options.passwords ?? null,
    locale: options.locale,
    pdfRasterize: options.pdfRasterize ?? false,
  });
}

export async function listBookCoverPages(options: {
  path: string;
  passwords?: string[];
  locale: string;
  pdfRasterize?: boolean;
  readSubfolder?: boolean;
}): Promise<CoverPage[]> {
  return invoke<CoverPage[]>("list_book_cover_pages", {
    path: options.path,
    passwords: options.passwords ?? null,
    locale: options.locale,
    pdfRasterize: options.pdfRasterize ?? false,
    readSubfolder: options.readSubfolder ?? false,
  });
}

export async function bookCoverPickNeedsExtract(options: {
  path: string;
  passwords?: string[];
  locale: string;
  pdfRasterize?: boolean;
}): Promise<boolean> {
  return invoke<boolean>("book_cover_pick_needs_extract", {
    path: options.path,
    passwords: options.passwords ?? null,
    locale: options.locale,
    pdfRasterize: options.pdfRasterize ?? false,
  });
}

export async function beginBookCoverPick(options: {
  path: string;
  passwords?: string[];
  locale: string;
  pdfRasterize?: boolean;
  readSubfolder?: boolean;
}): Promise<void> {
  await invoke("begin_book_cover_pick", {
    path: options.path,
    passwords: options.passwords ?? null,
    locale: options.locale,
    pdfRasterize: options.pdfRasterize ?? false,
    readSubfolder: options.readSubfolder ?? false,
  });
}

export async function endBookCoverPick(): Promise<void> {
  await invoke("end_book_cover_pick");
}

export async function setBookCoverPage(options: {
  path: string;
  index: number;
  passwords?: string[];
  locale: string;
  pdfRasterize?: boolean;
  readSubfolder?: boolean;
}): Promise<CoverPeek> {
  return invoke<CoverPeek>("set_book_cover_page", {
    path: options.path,
    index: options.index,
    passwords: options.passwords ?? null,
    locale: options.locale,
    pdfRasterize: options.pdfRasterize ?? false,
    readSubfolder: options.readSubfolder ?? false,
  });
}

/** Shell type icon by extension, or sentinel `"folder"` for the system folder icon. */
export async function fetchFileTypeIcon(
  ext: string,
  opts?: { force?: boolean },
): Promise<TypeIconPeek> {
  return invoke<TypeIconPeek>("file_type_icon", {
    ext,
    force: opts?.force ?? false,
  });
}

function idleYield(timeoutMs = 2000): Promise<void> {
  return new Promise((resolve) => {
    const ric = (
      window as Window & {
        requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number;
      }
    ).requestIdleCallback;
    if (typeof ric === "function") {
      ric(() => resolve(), { timeout: timeoutMs });
      return;
    }
    window.setTimeout(() => resolve(), 0);
  });
}

/**
 * Re-extract shell icons for supported types (association changes) during idle.
 * Cheap on Windows (`SHGetFileInfo` + small PNG); no-ops where unavailable.
 */
export async function refreshSupportedTypeIconsIdle(): Promise<void> {
  for (const key of TYPE_ICON_WARM_KEYS) {
    await idleYield();
    try {
      await fetchFileTypeIcon(key, { force: true });
    } catch {
      // Platform may not provide shell icons; leave existing cache / blank UI.
    }
  }
  typeIconEpoch.value += 1;
}

/** Breadcrumb crumbs from filesystem root to `dir` (inclusive). */
export function breadcrumbCrumbs(dir: string): { label: string; path: string }[] {
  const raw = dir.trim();
  if (!raw) return [];
  const win = raw.includes("\\") || /^[A-Za-z]:/.test(raw);
  let normalized = raw.replace(/\\/g, "/");
  const crumbs: { label: string; path: string }[] = [];

  if (win) {
    const m = /^([A-Za-z]:)(?:\/(.*))?$/.exec(normalized);
    if (!m) return [{ label: raw, path: raw }];
    const drive = m[1];
    const drivePath = `${drive}\\`;
    crumbs.push({ label: drive, path: drivePath });
    const rest = (m[2] ?? "").replace(/\/+$/, "");
    if (!rest) return crumbs;
    let acc = drive;
    for (const part of rest.split("/").filter(Boolean)) {
      acc = `${acc}\\${part}`;
      crumbs.push({ label: part, path: acc });
    }
    return crumbs;
  }

  if (normalized.startsWith("/")) {
    crumbs.push({ label: "/", path: "/" });
    const rest = normalized.replace(/^\/+/, "").replace(/\/+$/, "");
    if (!rest) return crumbs;
    let acc = "";
    for (const part of rest.split("/").filter(Boolean)) {
      acc = `${acc}/${part}`;
      crumbs.push({ label: part, path: acc });
    }
    return crumbs;
  }

  return [{ label: raw, path: raw }];
}

export function pathExtension(path: string): string {
  const name = path.replace(/\\/g, "/").split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

export function pathsEqual(a: string, b: string): boolean {
  const norm = (p: string) =>
    p
      .replace(/\\/g, "/")
      .replace(/\/+$/, "")
      .toLowerCase();
  return norm(a) === norm(b);
}
