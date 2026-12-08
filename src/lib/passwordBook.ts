/** Shared password-book list helpers (exact strings; no trim on non-empty lines). */

import type { Store } from "@tauri-apps/plugin-store";

import { readSettingsFromStore } from "./settingsStore";

export function normalizePasswordBook(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  const out: string[] = [];
  const seen = new Set<string>();
  for (const entry of raw) {
    if (typeof entry !== "string" || entry === "") continue;
    if (seen.has(entry)) continue;
    seen.add(entry);
    out.push(entry);
  }
  return out;
}

/** Split textarea: keep spaces on non-empty lines; drop blank lines. */
export function parsePasswordBookLines(text: string): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const line of text.split(/\r?\n/)) {
    if (line === "") continue;
    if (seen.has(line)) continue;
    seen.add(line);
    out.push(line);
  }
  return out;
}

/** Prepend `password` (exact); remove prior duplicate. */
export function prependPassword(book: string[], password: string): string[] {
  if (password === "") return normalizePasswordBook(book);
  return [password, ...book.filter((entry) => entry !== password)];
}

export function removePasswordAt(book: string[], index: number): string[] {
  if (index < 0 || index >= book.length) return book.slice();
  return book.filter((_, i) => i !== index);
}

export function removePasswordValue(book: string[], password: string): string[] {
  return book.filter((entry) => entry !== password);
}

/** Reload store and read shared `settings.passwordBook` from disk. */
export async function readPasswordBookFromStore(store: Store): Promise<string[]> {
  const saved = await readSettingsFromStore(store);
  return normalizePasswordBook(saved.passwordBook);
}
