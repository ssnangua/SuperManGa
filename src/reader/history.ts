import { ref } from "vue";
import { readHistoryEntries, writeHistoryEntries } from "../lib/settingsStore";
import { settings } from "./settings";
import { normalizeComicViewPrefs } from "./view";
import type { HistoryItem } from "./types";

export function clampOffset(value: number | undefined): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

export const history = ref<HistoryItem[]>([]);
let historyPersistChain: Promise<void> = Promise.resolve();

function normalizeHistoryItem(raw: Partial<HistoryItem> & { path?: string }): HistoryItem | null {
  const path = typeof raw.path === "string" ? raw.path.trim() : "";
  if (!path) return null;
  const index = typeof raw.index === "number" && Number.isFinite(raw.index) ? Math.max(0, Math.floor(raw.index)) : 0;
  const offset = clampOffset(raw.offset);
  const title = typeof raw.title === "string" ? raw.title : "";
  const updatedAt =
    typeof raw.updatedAt === "number" && Number.isFinite(raw.updatedAt) ? Math.max(0, raw.updatedAt) : 0;
  const view = normalizeComicViewPrefs(raw.view);
  return view
    ? { path, index, offset, title, updatedAt, view }
    : { path, index, offset, title, updatedAt };
}

export function normalizeHistoryList(raw: HistoryItem[] | null | undefined): HistoryItem[] {
  if (!Array.isArray(raw)) return [];
  const out: HistoryItem[] = [];
  for (const entry of raw) {
    const item = normalizeHistoryItem(entry ?? {});
    if (item) out.push(item);
  }
  return out;
}

export function sortHistoryList(items: HistoryItem[], limit: number): HistoryItem[] {
  return [...items]
    .sort((a, b) => b.updatedAt - a.updatedAt || a.path.localeCompare(b.path))
    .slice(0, Math.max(0, limit));
}

/** Insert or replace one entry on the shared disk list (by path / newer `updatedAt`). */
function upsertHistoryEntry(disk: HistoryItem[], item: HistoryItem, limit: number): HistoryItem[] {
  const next = disk.filter((entry) => entry.path !== item.path);
  const prev = disk.find((entry) => entry.path === item.path);
  if (prev && prev.updatedAt > item.updatedAt) {
    return sortHistoryList(disk, limit);
  }
  next.push(item);
  return sortHistoryList(next, limit);
}

/** Missing `history.json` means an empty list. Do not create the file on read. */
export async function readHistoryEntriesFromStore(): Promise<HistoryItem[]> {
  return normalizeHistoryList(await readHistoryEntries() as HistoryItem[]);
}

async function writeHistoryEntriesToStore(items: HistoryItem[]) {
  await writeHistoryEntries(items);
}

export async function writeHistoryList(items: HistoryItem[]) {
  historyPersistChain = historyPersistChain.catch(() => {}).then(async () => {
    const limit = Math.max(0, settings.historyCount);
    const next = sortHistoryList(items, limit);
    history.value = next;
    await writeHistoryEntriesToStore(next);
  });
  await historyPersistChain;
}

export async function mutateHistoryOnDisk(mutate: (disk: HistoryItem[]) => HistoryItem[]) {
  historyPersistChain = historyPersistChain.catch(() => {}).then(async () => {
    const limit = Math.max(0, settings.historyCount);
    const disk = await readHistoryEntriesFromStore();
    const next = sortHistoryList(mutate(disk), limit);
    history.value = next;
    await writeHistoryEntriesToStore(next);
  });
  await historyPersistChain;
}

/** Reload disk, merge a single entry, write back — never the whole in-memory list. */
export async function persistHistoryEntry(item: HistoryItem) {
  await mutateHistoryOnDisk((disk) => upsertHistoryEntry(disk, item, settings.historyCount));
}

export async function clearHistory() {
  await writeHistoryList([]);
}

export async function removeHistory(path: string) {
  await mutateHistoryOnDisk((disk) => disk.filter((item) => item.path !== path));
}

/** Re-read shared history from disk (e.g. when opening the Recent menu). */
export async function refreshHistoryFromStore() {
  history.value = sortHistoryList(await readHistoryEntriesFromStore(), settings.historyCount);
}
