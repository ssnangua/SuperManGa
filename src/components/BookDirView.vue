<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  BOOK_DIR_COVER_READY,
  beginBookCoverPick,
  bookCoverPickNeedsExtract,
  breadcrumbCrumbs,
  coverAssetUrl,
  coverKeyBase,
  endBookCoverPick,
  fetchFileTypeIcon,
  listBookCoverPages,
  listBookDir,
  pathsEqual,
  pathExtension,
  peekBookCover,
  setBookCoverPage,
  typeIconAssetUrl,
  typeIconEpoch,
  type BookDirEntry,
  type CoverPage,
  type CoverPeek,
} from "../lib/bookDir";
import {
  bookDirPath,
  bookDirHasCurrent,
  bookDirLocateRequest,
  bookDirCoverPickActive,
  bookDirCoverPickExitRequest,
  bookDirCoverPickOpening,
  bookDirOpen,
  chromeOverlay,
  chromeTop,
  comic,
  inTauri,
  openComic,
  pathParent,
  setBookDirPath,
  settings,
  thumbSizeScrubbing,
} from "../reader";
import { notifyError } from "../lib/appToast";
import AppButton from "./AppButton.vue";
import AppIcon from "./AppIcon.vue";
import AppMenu from "./AppMenu.vue";
import AppPageThumbGrid from "./AppPageThumbGrid.vue";
import AppVirtualGrid from "./AppVirtualGrid.vue";

const { t, locale } = useI18n();

const THUMB_GAP_X = 12;
const THUMB_GAP_Y = 14;
const THUMB_PAD = 5;
const THUMB_BORDER = 2;
const THUMB_INNER_GAP = 6;
const LOAD_IDLE_MS = 120;

type CoverState = "idle" | "loading" | "ready" | "locked" | "empty";

const gridRef = ref<InstanceType<typeof AppVirtualGrid> | null>(null);
const columns = ref(4);
const gridWidth = ref(0);
const entries = ref<BookDirEntry[]>([]);
const coverUrl = reactive<Record<string, string>>({});
/** Protocol key for the base layer (`covers/…`). */
const coverKey = reactive<Record<string, string>>({});
/** Compacted WebP stacked above the raw base (PageMedia-style). */
const coverOverlayUrl = reactive<Record<string, string>>({});
const coverOverlayKey = reactive<Record<string, string>>({});
const coverOverlayReady = reactive<Record<string, boolean>>({});
const coverState = reactive<Record<string, CoverState>>({});
const typeIconUrl = reactive<Record<string, string>>({});
const typeIconFailed = reactive<Record<string, boolean>>({});
/** System default folder icon for name prefix (not thumb glyph). */
const FOLDER_ICON_KEY = "folder";
const folderIconUrl = ref("");
const folderIconFailed = ref(false);
let unlistenCoverReady: UnlistenFn | null = null;

const navStack = ref<string[]>([]);
const navIndex = ref(-1);
/** Skip history rewrite while applying back/forward. */
let navFromHistory = false;
/** Single-click selection (Explorer-style); double-click opens / enters. */
const selectedPath = ref("");

/** After list load: comic = locate open book; top = enter child; entry = reveal folder when going up. */
type ListScrollIntent =
  | { type: "comic" }
  | { type: "top" }
  | { type: "entry"; path: string };
let listScrollIntent: ListScrollIntent = { type: "comic" };

const ctx = ref<{
  x: number;
  y: number;
  entry: BookDirEntry;
} | null>(null);

type CoverPickState = {
  path: string;
  name: string;
  pages: CoverPage[];
};
const coverPick = ref<CoverPickState | null>(null);
const pickGridRef = ref<InstanceType<typeof AppPageThumbGrid> | null>(null);
let coverPickEpoch = 0;
/** Bumps per comic so a slower cover encode cannot replace a newer pick. */
const coverWriteGen: Record<string, number> = {};
const ctxMenuRef = ref<InstanceType<typeof AppMenu> | null>(null);
const CTX_PAD = 8;

let resizeObserver: ResizeObserver | null = null;
let loadIdleTimer = 0;
let loadEpoch = 0;
let listEpoch = 0;

const thumbSize = computed(() => Math.max(1, settings.bookDirThumbSize));

function estimateRowStride(size: number, showName: boolean) {
  const inner = Math.max(1, size - 2 * THUMB_PAD - 2 * THUMB_BORDER);
  let h = 2 * THUMB_PAD + 2 * THUMB_BORDER + inner;
  if (showName) h += THUMB_INNER_GAP + Math.ceil(11 * 1.3 * 2);
  return h + THUMB_GAP_Y;
}

const rowStride = computed(() =>
  estimateRowStride(thumbSize.value, settings.bookDirThumbShowName),
);

const canGoUp = computed(() => !!coverPick.value || pathParent(bookDirPath.value) != null);
const canGoBack = computed(() => !!coverPick.value || navIndex.value > 0);
const canGoForward = computed(() => navIndex.value >= 0 && navIndex.value < navStack.value.length - 1);

const crumbs = computed(() => {
  const list = breadcrumbCrumbs(bookDirPath.value);
  const pick = coverPick.value;
  if (!pick) return list;
  return [...list, { label: pick.name, path: pick.path }];
});
/** First visible crumb index; ancestors before this are collapsed behind “…”. */
const crumbStart = ref(0);
const crumbPathRef = ref<HTMLElement | null>(null);
const crumbMeasureRef = ref<HTMLElement | null>(null);
const crumbMoreOpen = ref(false);
const crumbMorePos = ref({ x: 0, y: 0 });
let crumbPathRo: ResizeObserver | null = null;

const hiddenCrumbs = computed(() => crumbs.value.slice(0, crumbStart.value));
const visibleCrumbs = computed(() => crumbs.value.slice(crumbStart.value));

const itemCount = computed(() => entries.value.length);

function entryAt(index: number): BookDirEntry | null {
  return entries.value[index] ?? null;
}

function isCurrent(entry: BookDirEntry): boolean {
  return !!comic.value && pathsEqual(comic.value.path, entry.path);
}

function isSelected(entry: BookDirEntry): boolean {
  return !!selectedPath.value && pathsEqual(entry.path, selectedPath.value);
}

function isCoverPending(path: string): boolean {
  const state = coverState[path];
  return !state || state === "idle" || state === "loading";
}

/** Listing already peeked a cover; reuse that instead of re-reading the book. */
function entryHasCover(path: string): boolean {
  return coverState[path] === "ready" && !!coverUrl[path];
}

function coverPickSrc(index: number): string {
  const page = coverPick.value?.pages[index];
  if (!page) return "";
  return coverAssetUrl(`covers/pick/${page.index}`, coverPickEpoch);
}

function coverPickName(index: number): string {
  return coverPick.value?.pages[index]?.name ?? "";
}

function measureColumns() {
  const el = gridRef.value?.scrollEl ?? null;
  if (!el) return;
  const styles = getComputedStyle(el);
  const pad =
    (Number.parseFloat(styles.paddingLeft) || 0)
    + (Number.parseFloat(styles.paddingRight) || 0);
  // Use the pre-scrollbar width so a long cover-picker list cannot lock the
  // directory listing into fewer columns after returning.
  const gutter = Math.max(0, el.offsetWidth - el.clientWidth);
  const available = Math.max(0, el.clientWidth - pad + gutter);
  const size = thumbSize.value;
  const cols = Math.max(1, Math.floor((available + THUMB_GAP_X) / (size + THUMB_GAP_X)));
  columns.value = cols;
  gridWidth.value = Math.min(
    available,
    cols * size + Math.max(0, cols - 1) * THUMB_GAP_X,
  );
  gridRef.value?.syncViewport();
}

function indexOfCurrentComic(): number {
  const book = comic.value;
  if (!book) return -1;
  const i = entries.value.findIndex((entry) => pathsEqual(entry.path, book.path));
  return i;
}

function indexOfEntryPath(path: string): number {
  return entries.value.findIndex((entry) => pathsEqual(entry.path, path));
}

/** Direct child of `parent` on the path toward `deeper` (Explorer-style focus when going up). */
function directChildToward(parent: string, deeper: string): string | null {
  let cur = deeper.trim();
  if (!cur || pathsEqual(parent, cur)) return null;
  for (let n = 0; n < 256; n++) {
    const p = pathParent(cur);
    if (!p) return null;
    if (pathsEqual(p, parent)) return cur;
    cur = p;
  }
  return null;
}

function intentForNav(from: string, to: string): ListScrollIntent {
  if (!from.trim() || !to.trim() || pathsEqual(from, to)) return { type: "comic" };
  const childOfTo = directChildToward(to, from);
  if (childOfTo) return { type: "entry", path: childOfTo };
  if (directChildToward(from, to)) return { type: "top" };
  return { type: "top" };
}

function prepareNavScroll(nextDir: string) {
  listScrollIntent = intentForNav(bookDirPath.value, nextDir);
}

function afterLayout(fn: () => void) {
  void nextTick(() => {
    requestAnimationFrame(() => {
      requestAnimationFrame(fn);
    });
  });
}

/** Edge inset when bringing a tile into view (align auto). */
const LIST_SCROLL_PAD = 16;

async function scrollGridToIndex(
  index: number,
  options?: { align?: "center" | "auto"; behavior?: ScrollBehavior; padding?: number },
) {
  if (index < 0) return;
  measureColumns();
  // Let AppVirtualGrid pick up the new columnCount before computing Y.
  await nextTick();
  const grid = gridRef.value;
  if (!grid) return;
  grid.syncViewport();
  // Flex stage may still report 0 height on the first open frame — wait one more.
  const host = grid.scrollEl;
  if (host && host.clientHeight < 2) {
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
    measureColumns();
    await nextTick();
    grid.syncViewport();
  }
  const align = options?.align ?? "center";
  const behavior = options?.behavior ?? "auto";
  const padding = align === "auto" ? (options?.padding ?? LIST_SCROLL_PAD) : 0;
  await grid.scrollToIndex(index, { align, behavior, padding });
  // scrollIntoView(nearest) would flatten auto-align back to the rim — only use for center.
  if (behavior !== "smooth" && align === "center") {
    await nextTick();
    const scroller = grid.scrollEl;
    const node = scroller?.querySelector<HTMLElement>(
      `.app-virtual-grid-cell[data-index="${index}"]`,
    );
    node?.scrollIntoView({ block: "center", inline: "nearest" });
    grid.syncViewport();
  } else if (behavior !== "smooth") {
    await nextTick();
    grid.syncViewport();
  }
}

async function locateCurrent(behavior: ScrollBehavior = "auto") {
  await scrollGridToIndex(indexOfCurrentComic(), { align: "center", behavior });
}

async function locateEntry(path: string, behavior: ScrollBehavior = "auto") {
  // Keep in view with edge inset (Explorer: select previous folder when going up).
  await scrollGridToIndex(indexOfEntryPath(path), {
    align: "auto",
    behavior,
    padding: LIST_SCROLL_PAD,
  });
}

async function scrollListToTop() {
  measureColumns();
  await nextTick();
  const grid = gridRef.value;
  const el = grid?.scrollEl;
  if (!el) return;
  el.scrollTop = 0;
  grid.syncViewport();
}

async function applyListScrollIntent(intent: ListScrollIntent) {
  if (intent.type === "top") {
    selectedPath.value = "";
    await scrollListToTop();
    return;
  }
  if (intent.type === "entry") {
    selectedPath.value = intent.path;
    await locateEntry(intent.path);
    return;
  }
  // Current book uses `.on` only — do not also mark it selected.
  selectedPath.value = "";
  await locateCurrent();
}

function coverPasswords(): string[] {
  return settings.passwordBookEnabled && settings.passwordBook.length
    ? [...settings.passwordBook]
    : [];
}

function finishCoverPickSession() {
  if (!inTauri()) return;
  void endBookCoverPick().catch(() => {});
}

function exitCoverPick(restoreList = true) {
  if (!coverPick.value && !bookDirCoverPickActive.value) return;
  coverPickEpoch += 1;
  coverPick.value = null;
  bookDirCoverPickActive.value = false;
  bookDirCoverPickOpening.value = false;
  finishCoverPickSession();
  if (!restoreList) return;
  selectedPath.value = "";
  afterLayout(() => {
    measureColumns();
    void applyListScrollIntent({ type: "comic" });
    scheduleCoverLoad();
  });
}

async function refreshList() {
  exitCoverPick(false);
  const dir = bookDirPath.value;
  if (!dir) {
    entries.value = [];
    return;
  }
  const epoch = ++listEpoch;
  const intent = listScrollIntent;
  listScrollIntent = { type: "comic" };
  try {
    const next = await listBookDir(dir);
    if (epoch !== listEpoch) return;
    entries.value = next;
    afterLayout(() => {
      if (epoch !== listEpoch) return;
      measureColumns();
      void applyListScrollIntent(intent);
      scheduleCoverLoad();
    });
  } catch (error) {
    if (epoch !== listEpoch) return;
    console.error(error);
    entries.value = [];
  }
}

function syncNavToDir(dir: string) {
  const trimmed = dir.trim();
  if (!trimmed) {
    navStack.value = [];
    navIndex.value = -1;
    return;
  }
  const cur = navIndex.value >= 0 ? navStack.value[navIndex.value] : "";
  if (cur && pathsEqual(cur, trimmed)) return;
  navStack.value = [trimmed];
  navIndex.value = 0;
}

function pushNav(dir: string) {
  const trimmed = dir.trim();
  if (!trimmed) return;
  const cur = navIndex.value >= 0 ? navStack.value[navIndex.value] : "";
  if (cur && pathsEqual(cur, trimmed)) {
    setBookDirPath(trimmed);
    return;
  }
  if (navIndex.value < navStack.value.length - 1) {
    navStack.value = navStack.value.slice(0, navIndex.value + 1);
  }
  navStack.value.push(trimmed);
  navIndex.value = navStack.value.length - 1;
  prepareNavScroll(trimmed);
  setBookDirPath(trimmed);
}

function goBack() {
  if (coverPick.value) {
    exitCoverPick();
    return;
  }
  if (!canGoBack.value) return;
  navFromHistory = true;
  navIndex.value -= 1;
  const next = navStack.value[navIndex.value]!;
  prepareNavScroll(next);
  setBookDirPath(next);
  void nextTick(() => {
    navFromHistory = false;
  });
}

function goForward() {
  if (coverPick.value) exitCoverPick();
  if (!canGoForward.value) return;
  navFromHistory = true;
  navIndex.value += 1;
  const next = navStack.value[navIndex.value]!;
  prepareNavScroll(next);
  setBookDirPath(next);
  void nextTick(() => {
    navFromHistory = false;
  });
}

function goUp() {
  if (coverPick.value) {
    exitCoverPick();
    return;
  }
  const parent = pathParent(bookDirPath.value);
  if (parent) pushNav(parent);
}

function goCrumb(path: string) {
  if (coverPick.value) {
    if (pathsEqual(path, coverPick.value.path)) return;
    if (pathsEqual(path, bookDirPath.value)) {
      exitCoverPick();
      return;
    }
    exitCoverPick(false);
  }
  pushNav(path);
}

function closeCrumbMore() {
  crumbMoreOpen.value = false;
}

function toggleCrumbMore(event: MouseEvent) {
  if (crumbMoreOpen.value) {
    closeCrumbMore();
    return;
  }
  const btn = event.currentTarget as HTMLElement;
  const rect = btn.getBoundingClientRect();
  crumbMorePos.value = { x: rect.left, y: rect.bottom + 2 };
  crumbMoreOpen.value = true;
}

function goCrumbFromMore(path: string) {
  closeCrumbMore();
  goCrumb(path);
}

/** Prefer full last segment; hide leading ancestors when the trail overflows (Explorer-style). */
function updateCrumbCollapse() {
  const pathEl = crumbPathRef.value;
  const measureEl = crumbMeasureRef.value;
  const list = crumbs.value;
  if (!pathEl || !measureEl || list.length === 0) {
    crumbStart.value = 0;
    return;
  }
  const avail = pathEl.clientWidth;
  if (avail <= 0) return;

  const gap = 2; // match .crumb-path gap
  const moreW = measureEl.querySelector<HTMLElement>(".crumb-more")?.offsetWidth ?? 0;
  const moreSepW =
    measureEl.querySelector<HTMLElement>(".crumb-more-sep")?.offsetWidth ?? 0;
  const sepW =
    measureEl.querySelector<HTMLElement>("[data-crumb-sep-i]")?.offsetWidth ?? moreSepW;
  const crumbW: number[] = [];
  for (let i = 0; i < list.length; i++) {
    const el = measureEl.querySelector<HTMLElement>(`[data-crumb-i="${i}"]`);
    crumbW.push(el?.offsetWidth ?? 0);
  }
  const n = list.length;

  function trailWidth(start: number) {
    if (start <= 0) {
      let w = crumbW[0] ?? 0;
      for (let i = 1; i < n; i++) w += gap + sepW + gap + (crumbW[i] ?? 0);
      return w;
    }
    let w = moreW + gap + moreSepW + gap + (crumbW[start] ?? 0);
    for (let i = start + 1; i < n; i++) w += gap + sepW + gap + (crumbW[i] ?? 0);
    return w;
  }

  let start = n - 1;
  for (let i = 0; i < n; i++) {
    if (trailWidth(i) <= avail + 0.5) {
      start = i;
      break;
    }
  }
  crumbStart.value = start;
}

function onTileClick(index: number) {
  closeCtx();
  const entry = entryAt(index);
  if (!entry) return;
  selectedPath.value = entry.path;
}

/** Click empty list chrome (padding, gaps, leftover row space) to clear Explorer-style selection. */
function onGridClick(event: MouseEvent) {
  const target = event.target;
  if (!(target instanceof Element)) return;
  if (target.closest(".thumb")) return;
  const host = gridRef.value?.scrollEl;
  if (host) {
    const rect = host.getBoundingClientRect();
    if (event.clientX >= rect.left + host.clientWidth) return;
    if (event.clientY >= rect.top + host.clientHeight) return;
  }
  closeCtx();
  selectedPath.value = "";
}

function onTileDblClick(index: number) {
  closeCtx();
  const entry = entryAt(index);
  if (!entry) return;
  selectedPath.value = entry.path;
  if (entry.kind === "dir") {
    pushNav(entry.path);
    return;
  }
  void openAndClose(entry.path);
}

async function openAndClose(path: string) {
  bookDirOpen.value = false;
  await openComic(path);
}

function onContextMenu(event: MouseEvent, index: number) {
  if (coverPick.value) return;
  const entry = entryAt(index);
  if (!entry) return;
  event.preventDefault();
  event.stopPropagation();
  selectedPath.value = entry.path;
  ctx.value = { x: event.clientX, y: event.clientY, entry };
  void nextTick(() => clampCtxMenu());
}

async function ctxPickCover() {
  const entry = ctx.value?.entry;
  const allowed = !!entry && entryHasCover(entry.path);
  closeCtx();
  if (!entry || !allowed) return;
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  const epoch = ++coverPickEpoch;
  const path = entry.path;
  const name = entry.name;
  const passwords = coverPasswords();
  const localeValue = String(locale.value);
  const pdfRasterize = settings.pdfRasterize;
  const readSubfolder = settings.readSubfolder;
  // Enter the picker immediately so a long extract cannot pin the directory view.
  coverPick.value = { path, name, pages: [] };
  bookDirCoverPickActive.value = true;
  selectedPath.value = "";
  try {
    const needsExtract = await bookCoverPickNeedsExtract({
      path,
      passwords,
      locale: localeValue,
      pdfRasterize,
    });
    if (epoch !== coverPickEpoch) return;
    if (needsExtract) bookDirCoverPickOpening.value = true;
    await beginBookCoverPick({
      path,
      passwords,
      locale: localeValue,
      pdfRasterize,
      readSubfolder,
    });
    if (epoch !== coverPickEpoch) return;
    const pages = await listBookCoverPages({
      path,
      passwords,
      locale: localeValue,
      pdfRasterize,
      readSubfolder,
    });
    if (epoch !== coverPickEpoch) return;
    if (!pages.length) {
      exitCoverPick();
      return;
    }
    coverPick.value = { path, name, pages };
  } catch (error) {
    if (epoch !== coverPickEpoch) return;
    notifyError(String(error));
    exitCoverPick();
  } finally {
    if (epoch === coverPickEpoch) bookDirCoverPickOpening.value = false;
  }
}

function applyChosenCover(path: string, peeked: CoverPeek) {
  const nextKey = peeked.key?.trim();
  if (!nextKey) return;
  // Same `{key}.webp` is overwritten in place; bust so the tile does not keep
  // the previously decoded cover.
  const url = coverAssetUrl(nextKey, Date.now());
  if (coverState[path] === "ready" && coverUrl[path]) {
    coverOverlayKey[path] = nextKey;
    coverOverlayUrl[path] = url;
    coverOverlayReady[path] = false;
    return;
  }
  coverKey[path] = nextKey;
  coverUrl[path] = url;
  delete coverOverlayUrl[path];
  delete coverOverlayKey[path];
  delete coverOverlayReady[path];
  coverState[path] = "ready";
}

function applyCoverPick(index: number) {
  const pick = coverPick.value;
  if (!pick) return;
  const page = pick.pages[index];
  if (!page) return;
  const restorePath = pick.path;
  const pageIndex = page.index;
  const passwords = coverPasswords();
  const localeValue = String(locale.value);
  const pdfRasterize = settings.pdfRasterize;
  const readSubfolder = settings.readSubfolder;
  const gen = (coverWriteGen[restorePath] ?? 0) + 1;
  coverWriteGen[restorePath] = gen;
  const prevKey = coverKey[restorePath];
  const prevUrl = coverUrl[restorePath];
  const prevState = coverState[restorePath];
  // Return immediately; hide the old cover and show the listing shimmer.
  coverState[restorePath] = "loading";
  delete coverUrl[restorePath];
  delete coverOverlayUrl[restorePath];
  delete coverOverlayKey[restorePath];
  delete coverOverlayReady[restorePath];
  exitCoverPick(false);
  selectedPath.value = restorePath;
  afterLayout(() => {
    measureColumns();
    void locateEntry(restorePath);
    scheduleCoverLoad();
  });
  void setBookCoverPage({
    path: restorePath,
    index: pageIndex,
    passwords,
    locale: localeValue,
    pdfRasterize,
    readSubfolder,
  })
    .then((peeked) => {
      if (coverWriteGen[restorePath] !== gen) return;
      applyChosenCover(restorePath, peeked);
    })
    .catch((error) => {
      if (coverWriteGen[restorePath] !== gen) return;
      if (prevUrl) {
        if (prevKey) coverKey[restorePath] = prevKey;
        coverUrl[restorePath] = prevUrl;
        coverState[restorePath] = prevState ?? "ready";
      } else {
        delete coverKey[restorePath];
        coverState[restorePath] = "idle";
        scheduleCoverLoad();
      }
      notifyError(String(error));
    });
}

function closeCtx() {
  ctx.value = null;
}

function ctxMenuEl(): HTMLElement | null {
  const raw = ctxMenuRef.value as unknown;
  if (raw instanceof HTMLElement) return raw;
  if (raw && typeof raw === "object" && "$el" in raw) {
    const el = (raw as { $el: unknown }).$el;
    return el instanceof HTMLElement ? el : null;
  }
  return null;
}

function clampCtxMenu() {
  const menu = ctxMenuEl();
  const state = ctx.value;
  if (!menu || !state) return;
  const pad = CTX_PAD;
  // Clamp to the list viewport (not the full window — dock sits above .workspace).
  const host = gridRef.value?.scrollEl ?? null;
  const bounds = host?.getBoundingClientRect();
  const left = (bounds?.left ?? 0) + pad;
  const top = (bounds?.top ?? 0) + pad;
  const right = (bounds?.right ?? window.innerWidth) - pad;
  const bottom = (bounds?.bottom ?? window.innerHeight) - pad;
  const rect = menu.getBoundingClientRect();
  let x = state.x;
  let y = state.y;
  if (x + rect.width > right) x = Math.max(left, right - rect.width);
  if (x < left) x = left;
  if (y + rect.height > bottom) {
    // Prefer opening upward from the cursor when bottom space is short.
    y = Math.max(top, state.y - rect.height);
  }
  if (y + rect.height > bottom) y = Math.max(top, bottom - rect.height);
  if (y < top) y = top;
  if (x === state.x && y === state.y) return;
  ctx.value = { ...state, x, y };
}

function ctxEnter() {
  const entry = ctx.value?.entry;
  closeCtx();
  if (entry?.kind === "dir") pushNav(entry.path);
}

function ctxOpen() {
  const entry = ctx.value?.entry;
  closeCtx();
  if (entry) void openAndClose(entry.path);
}

async function ctxReveal() {
  const entry = ctx.value?.entry;
  closeCtx();
  if (!entry) return;
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  try {
    await revealItemInDir(entry.path);
  } catch (error) {
    notifyError(String(error));
  }
}

function scheduleCoverLoad() {
  window.clearTimeout(loadIdleTimer);
  loadIdleTimer = window.setTimeout(() => {
    void loadVisibleCovers();
  }, LOAD_IDLE_MS);
}

async function loadVisibleCovers() {
  if (coverPick.value) return;
  const grid = gridRef.value;
  if (!grid) return;
  const indices = grid.getLoadIndices(1) ?? [];
  const epoch = ++loadEpoch;
  const passwords = coverPasswords();
  for (const index of indices) {
    if (epoch !== loadEpoch) return;
    const entry = entryAt(index);
    if (!entry) continue;
    if (entry.kind === "file") void ensureTypeIcon(entry);
    else void ensureFolderIcon();
    const state = coverState[entry.path];
    if (state === "ready" || state === "loading" || state === "locked" || state === "empty") {
      continue;
    }
    coverState[entry.path] = "loading";
    try {
      const peeked = await peekBookCover({
        path: entry.path,
        passwords,
        locale: String(locale.value),
        pdfRasterize: settings.pdfRasterize,
      });
      // Always commit this entry — a newer loadEpoch must not leave it stuck in "loading".
      coverKey[entry.path] = peeked.key;
      coverUrl[entry.path] = coverAssetUrl(peeked.key);
      delete coverOverlayUrl[entry.path];
      delete coverOverlayKey[entry.path];
      delete coverOverlayReady[entry.path];
      coverState[entry.path] = "ready";
    } catch (error) {
      const message = String(error ?? "");
      if (message.includes("password_required") || message.includes("password_incorrect")) {
        coverState[entry.path] = "locked";
      } else {
        coverState[entry.path] = "empty";
      }
    }
    if (epoch !== loadEpoch) return;
  }
}

async function ensureTypeIcon(entry: BookDirEntry) {
  const ext = pathExtension(entry.path);
  if (!ext || typeIconUrl[ext] || typeIconFailed[ext]) return;
  try {
    const peeked = await fetchFileTypeIcon(ext);
    typeIconUrl[ext] = typeIconAssetUrl(peeked.key);
  } catch {
    typeIconFailed[ext] = true;
  }
}

async function ensureFolderIcon() {
  if (folderIconUrl.value || folderIconFailed.value) return;
  try {
    const peeked = await fetchFileTypeIcon(FOLDER_ICON_KEY);
    folderIconUrl.value = typeIconAssetUrl(peeked.key);
  } catch {
    folderIconFailed.value = true;
  }
}

function rebindTypeIconUrls() {
  for (const ext of Object.keys(typeIconFailed)) delete typeIconFailed[ext];
  folderIconFailed.value = false;
  for (const ext of Object.keys(typeIconUrl)) {
    typeIconUrl[ext] = typeIconAssetUrl(`icons/${ext}.png`);
  }
  if (folderIconUrl.value) {
    folderIconUrl.value = typeIconAssetUrl(`icons/${FOLDER_ICON_KEY}.png`);
  }
}

function applyCompactedCover(peeked: CoverPeek) {
  const nextKey = peeked.key?.trim();
  if (!nextKey) return;
  const base = coverKeyBase(nextKey);
  if (!base) return;
  const url = coverAssetUrl(nextKey);
  for (const path of Object.keys(coverKey)) {
    const cur = coverKey[path];
    if (!cur || coverKeyBase(cur) !== base) continue;
    // Already on WebP base, or overlay already targeting this key.
    if (cur === nextKey || coverOverlayKey[path] === nextKey) continue;
    coverOverlayKey[path] = nextKey;
    coverOverlayUrl[path] = url;
    coverOverlayReady[path] = false;
  }
}

function onCoverOverlayLoad(path: string, event: Event) {
  if (!coverOverlayUrl[path]) return;
  const img = event.target as HTMLImageElement | null;
  const reveal = () => {
    // Paint overlay for a frame while raw base stays fully opaque underneath —
    // never blank the base in the same turn as the reveal (that was the flash).
    requestAnimationFrame(() => {
      if (!coverOverlayUrl[path]) return;
      coverOverlayReady[path] = true;
      requestAnimationFrame(() => {
        const url = coverOverlayUrl[path];
        const key = coverOverlayKey[path];
        if (!url) return;
        if (key) coverKey[path] = key;
        // Promote base under the already-visible overlay (raw file may be gone).
        if (coverUrl[path] !== url) coverUrl[path] = url;
      });
    });
  };
  if (img && typeof img.decode === "function") {
    void img.decode().then(reveal).catch(reveal);
  } else {
    reveal();
  }
}

function onCoverOverlayError(path: string) {
  delete coverOverlayUrl[path];
  delete coverOverlayKey[path];
  delete coverOverlayReady[path];
}

function onGridScroll() {
  closeCtx();
  scheduleCoverLoad();
}

function onVisibleIndices() {
  scheduleCoverLoad();
}

function onDocPointerDown(event: PointerEvent) {
  const target = event.target as HTMLElement | null;
  if (ctx.value && !target?.closest?.(".book-dir-ctx")) closeCtx();
  if (
    crumbMoreOpen.value
    && !target?.closest?.(".book-dir-crumb-more, .crumb-more")
  ) {
    closeCrumbMore();
  }
}

watch(bookDirPath, (dir) => {
  closeCtx();
  closeCrumbMore();
  if (!navFromHistory) {
    const cur = navIndex.value >= 0 ? navStack.value[navIndex.value] : "";
    if (!cur || !pathsEqual(cur, dir)) syncNavToDir(dir);
  }
  void refreshList();
});

watch(
  crumbs,
  () => {
    void nextTick(() => updateCrumbCollapse());
  },
  { flush: "post" },
);

watch(
  () => [settings.bookDirThumbSize, settings.bookDirThumbShowName] as const,
  () => {
    measureColumns();
  },
);

function bindListingObserver() {
  resizeObserver?.disconnect();
  const el = gridRef.value?.scrollEl ?? null;
  if (!el) return;
  resizeObserver = new ResizeObserver(() => measureColumns());
  resizeObserver.observe(el);
}

watch(coverPick, (pick) => {
  afterLayout(() => {
    if (pick) {
      pickGridRef.value?.layoutGrid();
      void pickGridRef.value?.scrollToIndex(0, { align: "auto" });
      return;
    }
    bindListingObserver();
    measureColumns();
    scheduleCoverLoad();
  });
});

watch(
  [entries, comic],
  () => {
    bookDirHasCurrent.value = indexOfCurrentComic() >= 0;
  },
  { immediate: true },
);

watch(bookDirLocateRequest, () => {
  if (coverPick.value) exitCoverPick(false);
  void nextTick(() => {
    void locateCurrent("smooth");
  });
});

watch(bookDirCoverPickExitRequest, () => {
  exitCoverPick();
});

watch(typeIconEpoch, () => {
  rebindTypeIconUrls();
});

function onWinResize() {
  if (ctx.value) clampCtxMenu();
}

onMounted(() => {
  syncNavToDir(bookDirPath.value);
  void ensureFolderIcon();
  void refreshList();
  void nextTick(() => {
    measureColumns();
    updateCrumbCollapse();
    bindListingObserver();
    const pathEl = crumbPathRef.value;
    if (pathEl && typeof ResizeObserver !== "undefined") {
      crumbPathRo = new ResizeObserver(() => updateCrumbCollapse());
      crumbPathRo.observe(pathEl);
    }
  });
  window.addEventListener("pointerdown", onDocPointerDown, true);
  window.addEventListener("resize", onWinResize);
  if (inTauri()) {
    void listen<CoverPeek>(BOOK_DIR_COVER_READY, (event) => {
      applyCompactedCover(event.payload);
    }).then((unlisten) => {
      unlistenCoverReady = unlisten;
    });
  }
});

onBeforeUnmount(() => {
  window.clearTimeout(loadIdleTimer);
  resizeObserver?.disconnect();
  crumbPathRo?.disconnect();
  crumbPathRo = null;
  window.removeEventListener("pointerdown", onDocPointerDown, true);
  window.removeEventListener("resize", onWinResize);
  unlistenCoverReady?.();
  unlistenCoverReady = null;
  bookDirHasCurrent.value = false;
  bookDirCoverPickActive.value = false;
  bookDirCoverPickOpening.value = false;
  finishCoverPickSession();
});
</script>

<template>
  <div class="book-dir">
    <nav
      class="book-dir-crumbs"
      :class="{
        'chrome-float': chromeOverlay,
        reveal: chromeOverlay && chromeTop,
      }"
      aria-label="path"
    >
      <div class="crumb-nav" role="group">
        <AppButton
          icon="arrowLeft"
          :disabled="!canGoBack"
          :title="t('bookDirBack')"
          :aria-label="t('bookDirBack')"
          @click="goBack"
        />
        <AppButton
          icon="arrowRight"
          :disabled="!canGoForward"
          :title="t('bookDirForward')"
          :aria-label="t('bookDirForward')"
          @click="goForward"
        />
        <AppButton
          icon="arrowUp"
          :disabled="!canGoUp"
          :title="t('bookDirUp')"
          :aria-label="t('bookDirUp')"
          @click="goUp"
        />
      </div>
      <span class="crumb-nav-sep" aria-hidden="true" />
      <div ref="crumbPathRef" class="crumb-path">
        <div
          ref="crumbMeasureRef"
          class="crumb-path crumb-path--measure"
          aria-hidden="true"
        >
          <button type="button" class="crumb crumb-more" tabindex="-1">…</button>
          <span class="crumb-sep crumb-more-sep">/</span>
          <template v-for="(crumb, i) in crumbs" :key="`m-${crumb.path}`">
            <span
              v-if="i > 0"
              class="crumb-sep"
              :data-crumb-sep-i="i"
            >/</span>
            <button
              type="button"
              class="crumb"
              :data-crumb-i="i"
              tabindex="-1"
            >
              <span class="crumb-label">{{ crumb.label }}</span>
            </button>
          </template>
        </div>
        <button
          v-if="crumbStart > 0"
          type="button"
          class="crumb crumb-more"
          :title="hiddenCrumbs.map((c) => c.label).join(' / ')"
          :aria-expanded="crumbMoreOpen"
          aria-haspopup="menu"
          @click="toggleCrumbMore"
        >
          …
        </button>
        <span v-if="crumbStart > 0" class="crumb-sep">/</span>
        <template v-for="(crumb, i) in visibleCrumbs" :key="crumb.path">
          <span v-if="i > 0" class="crumb-sep">/</span>
          <button
            type="button"
            class="crumb"
            :class="{ on: crumbStart + i === crumbs.length - 1 }"
            :disabled="crumbStart + i === crumbs.length - 1"
            :title="crumb.path"
            @click="goCrumb(crumb.path)"
          >
            <span class="crumb-label">{{ crumb.label }}</span>
          </button>
        </template>
      </div>
    </nav>

    <AppPageThumbGrid
      v-if="coverPick"
      :key="`${coverPick.path}:${coverPickEpoch}`"
      ref="pickGridRef"
      class="book-dir-grid"
      :item-count="coverPick.pages.length"
      :thumb-size="settings.thumbSize"
      :show-index="settings.thumbShowIndex"
      :show-name="settings.thumbShowName"
      :background-color="settings.backgroundColor"
      :image-src="coverPickSrc"
      :page-name="coverPickName"
      :scrubbing="thumbSizeScrubbing"
      compensate-gutter
      @choose="applyCoverPick"
    />
    <AppVirtualGrid
      v-else
      ref="gridRef"
      class="book-dir-grid"
      :item-count="itemCount"
      :column-count="columns"
      :item-width="thumbSize"
      :row-stride="rowStride"
      :gap-x="THUMB_GAP_X"
      :gap-y="THUMB_GAP_Y"
      :track-width="gridWidth || undefined"
      :overscan="3"
      @scroll="onGridScroll"
      @visible-indices="onVisibleIndices"
      @click="onGridClick"
    >
      <template #default="{ index }">
        <button
          v-if="entryAt(index)"
          type="button"
          class="thumb"
          :class="{
            on: isCurrent(entryAt(index)!),
            selected: isSelected(entryAt(index)!),
            dir: entryAt(index)!.kind === 'dir',
          }"
          @click="onTileClick(index)"
          @dblclick="onTileDblClick(index)"
          @contextmenu="onContextMenu($event, index)"
        >
          <span
            class="thumb-frame"
            :style="{ background: settings.backgroundColor }"
          >
            <template
              v-if="coverState[entryAt(index)!.path] === 'ready' && coverUrl[entryAt(index)!.path]"
            >
              <img
                class="thumb-img base"
                :src="coverUrl[entryAt(index)!.path]"
                alt=""
                draggable="false"
                decoding="async"
              />
              <img
                v-if="coverOverlayUrl[entryAt(index)!.path]"
                class="thumb-img overlay"
                :class="{ show: !!coverOverlayReady[entryAt(index)!.path] }"
                :src="coverOverlayUrl[entryAt(index)!.path]"
                alt=""
                draggable="false"
                decoding="sync"
                @load="onCoverOverlayLoad(entryAt(index)!.path, $event)"
                @error="onCoverOverlayError(entryAt(index)!.path)"
              />
            </template>
            <AppIcon
              v-else-if="coverState[entryAt(index)!.path] === 'locked'"
              name="lock"
              class="thumb-glyph"
            />
            <AppIcon
              v-else-if="
                coverState[entryAt(index)!.path] === 'empty'
                  && entryAt(index)!.kind === 'dir'
              "
              name="folderOpen"
              class="thumb-glyph"
            />
            <span
              v-if="isCoverPending(entryAt(index)!.path)"
              class="thumb-shimmer"
              aria-hidden="true"
            />
          </span>
          <span
            v-if="settings.bookDirThumbShowName"
            class="thumb-name"
            :title="entryAt(index)!.path"
          >
            <img
              v-if="
                entryAt(index)!.kind === 'file'
                  && typeIconUrl[pathExtension(entryAt(index)!.path)]
              "
              class="type-icon"
              :src="typeIconUrl[pathExtension(entryAt(index)!.path)]"
              alt=""
              draggable="false"
            />
            <span
              v-else-if="entryAt(index)!.kind === 'file'"
              class="type-icon"
              aria-hidden="true"
            />
            <img
              v-else-if="entryAt(index)!.kind === 'dir' && folderIconUrl"
              class="type-icon"
              :src="folderIconUrl"
              alt=""
              draggable="false"
            />
            <AppIcon
              v-else-if="entryAt(index)!.kind === 'dir'"
              name="folderOpen"
              class="type-icon"
            />
            <span class="thumb-name-text">{{ entryAt(index)!.name }}</span>
          </span>
        </button>
      </template>
    </AppVirtualGrid>

    <Teleport to="body">
      <AppMenu
        v-if="crumbMoreOpen && hiddenCrumbs.length"
        class="book-dir-crumb-more"
        :style="{ left: `${crumbMorePos.x}px`, top: `${crumbMorePos.y}px` }"
      >
        <button
          v-for="crumb in hiddenCrumbs"
          :key="crumb.path"
          type="button"
          role="menuitem"
          :title="crumb.path"
          @click="goCrumbFromMore(crumb.path)"
        >
          <AppIcon name="folderOpen" />
          <span class="label">{{ crumb.label }}</span>
        </button>
      </AppMenu>
      <AppMenu
        v-if="ctx"
        ref="ctxMenuRef"
        class="book-dir-ctx"
        :style="{ left: `${ctx.x}px`, top: `${ctx.y}px` }"
      >
        <button type="button" role="menuitem" @click="ctxOpen">
          <AppIcon name="open" />
          <span class="label">{{ t("bookDirOpenItem") }}</span>
        </button>
        <button
          v-if="ctx.entry.kind === 'dir'"
          type="button"
          role="menuitem"
          @click="ctxEnter"
        >
          <AppIcon name="enter" />
          <span class="label">{{ t("bookDirEnter") }}</span>
        </button>
        <div class="sep" />
        <button
          type="button"
          role="menuitem"
          :disabled="!entryHasCover(ctx.entry.path)"
          @click="ctxPickCover"
        >
          <AppIcon name="image" />
          <span class="label">{{ t("bookDirPickCover") }}</span>
        </button>
        <button type="button" role="menuitem" @click="ctxReveal">
          <span class="menu-ico" aria-hidden="true" />
          <span class="label">{{ t("showInExplorer") }}</span>
        </button>
      </AppMenu>
    </Teleport>
  </div>
</template>

<style scoped>
.book-dir {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: var(--bg);
}

.book-dir-crumbs {
  box-sizing: border-box;
  height: 32px;
  overflow: hidden;
  flex: 0 0 auto;
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 2px;
  padding: 2px 10px;
  border-bottom: 1px solid var(--line);
  background: color-mix(in srgb, var(--panel) 88%, transparent);
  color: var(--chrome-ink);
}

/* Fullscreen / minimalist: ride with the menubar (same reveal), sit just under it. */
.book-dir-crumbs.chrome-float {
  position: absolute;
  top: 32px;
  left: 0;
  right: 0;
  z-index: var(--z-titlebar);
  background: var(--chrome);
  opacity: 0;
  visibility: hidden;
  pointer-events: none;
  transform: translateY(-8px);
  transition:
    opacity 140ms ease-out,
    transform 140ms ease-out,
    visibility 140ms ease-out;
}

.book-dir-crumbs.chrome-float.reveal {
  opacity: 1;
  visibility: visible;
  pointer-events: auto;
  transform: translateY(0);
}

.crumb-nav {
  flex: 0 0 auto;
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

/* Match toolbar icon buttons. */
.book-dir-crumbs :deep(button.app-button--icon) {
  position: relative;
  width: 28px;
  height: 28px;
  padding: 0;
  color: var(--chrome-ink);
}

.book-dir-crumbs :deep(button.app-button--icon:hover:not(:disabled)) {
  color: var(--chrome-active);
  border: none;
  background: transparent;
}

.crumb-nav-sep {
  flex: 0 0 auto;
  width: 1px;
  height: 16px;
  margin: 0 8px 0 6px;
  background: var(--chrome-sep);
}

.crumb-path {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  height: 100%;
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 2px;
  overflow: hidden;
}

.crumb-path--measure {
  position: absolute;
  left: 0;
  top: 0;
  width: max-content;
  max-width: none;
  height: auto;
  overflow: visible;
  visibility: hidden;
  pointer-events: none;
  z-index: -1;
}

/* Match toolbar current page (page-pager / page-current). */
.crumb {
  flex: 0 0 auto;
  display: inline-flex;
  align-items: center;
  min-width: 0;
  height: 28px;
  margin: 0;
  padding: 0 2px;
  border: none;
  border-radius: 4px;
  background: transparent;
  font-size: 12px;
  line-height: 1;
  color: var(--chrome-ink);
  cursor: pointer;
}

.crumb:hover:not(:disabled) {
  background: transparent;
  color: var(--chrome-ink);
}

.crumb:hover:not(:disabled) .crumb-label {
  color: var(--chrome-active);
}

.crumb.on,
.crumb:disabled {
  cursor: default;
}

/* Last visible segment may shrink only if it alone still overflows. */
.crumb-path > .crumb.on {
  flex: 0 1 auto;
}

.crumb-label {
  box-sizing: border-box;
  display: inline-block;
  max-width: none;
  height: 22px;
  margin: 0;
  padding: 0 4px;
  overflow: hidden;
  font: inherit;
  font-size: 12px;
  line-height: 22px;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: inherit;
}

.crumb.on .crumb-label {
  color: var(--chrome-active);
  max-width: 100%;
}

.crumb-more {
  flex: 0 0 auto;
  letter-spacing: 0.05em;
}

.crumb-sep {
  flex: 0 0 auto;
  color: var(--chrome-ink);
  font-size: 12px;
  line-height: 22px;
  user-select: none;
}

.book-dir-crumb-more {
  position: fixed;
  top: auto;
  left: auto;
  z-index: var(--z-menu);
  min-width: 120px;
  max-width: min(360px, 80vw);
}

.book-dir-grid {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  padding: 16px;
  overflow-x: hidden;
}

.thumb {
  box-sizing: border-box;
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 6px;
  padding: 5px;
  margin: 0;
  border: 2px solid transparent;
  border-radius: 2px;
  background: transparent;
  color: #f0f0f0;
  cursor: pointer;
}

html.theme-light .thumb {
  color: #1a1a1a;
}

.thumb:hover:not(:disabled),
.thumb.selected:not(:disabled),
.thumb.on:not(:disabled) {
  border-color: color-mix(in srgb, var(--accent) 55%, transparent);
  /* Keep label color; global `button.on` / `:hover` would otherwise paint --accent. */
  color: #f0f0f0;
}

/* Stronger than .selected (which uses :not and would otherwise win). */
.thumb.on:not(:disabled),
.thumb.on.selected:not(:disabled) {
  border-color: var(--accent);
  color: #f0f0f0;
}

html.theme-light .thumb:hover:not(:disabled),
html.theme-light .thumb.selected:not(:disabled),
html.theme-light .thumb.on:not(:disabled),
html.theme-light .thumb.on.selected:not(:disabled) {
  color: #1a1a1a;
}

.thumb:disabled {
  opacity: 0.45;
  cursor: default;
}

.thumb-frame {
  position: relative;
  width: 100%;
  aspect-ratio: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  overflow: hidden;
  background: var(--img);
  /* box-shadow: 0 1px 4px rgba(0, 0, 0, 0.28); */
}

.thumb-img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: contain;
}

.thumb-img.base {
  position: relative;
  z-index: 0;
}

.thumb-img.overlay {
  position: absolute;
  inset: 0;
  z-index: 1;
  opacity: 0;
  pointer-events: none;
}

.thumb-img.overlay.show {
  opacity: 1;
}

.thumb-glyph {
  --icon-size: 36%;
  opacity: 0.72;
}

.thumb-shimmer {
  position: absolute;
  inset: 0;
  z-index: 1;
  pointer-events: none;
  background-color: color-mix(in srgb, var(--img) 55%, transparent);
  background-image: linear-gradient(
    90deg,
    transparent 0%,
    color-mix(in srgb, var(--img-flow) 70%, transparent) 45%,
    transparent 90%
  );
  background-size: 200% 100%;
  animation: img-flow 1.2s linear infinite;
}

@keyframes img-flow {
  0% {
    background-position: 100% 0;
  }
  100% {
    background-position: -100% 0;
  }
}

.thumb-name {
  width: 100%;
  min-height: calc(1.3em * 2);
  display: flex;
  align-items: flex-start;
  justify-content: center;
  gap: 4px;
  overflow: hidden;
  font-size: 11px;
  line-height: 1.3;
  opacity: 0.82;
  color: inherit;
}

.type-icon {
  flex: none;
  width: 14px;
  height: 14px;
  margin-top: calc((1.3em - 14px) / 2);
  --icon-size: 14px;
  object-fit: contain;
}

.thumb-name-text {
  min-width: 0;
  display: -webkit-box;
  line-clamp: 2;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  overflow-wrap: anywhere;
  text-align: start;
}

.book-dir-ctx {
  position: fixed;
  top: auto;
  left: auto;
  z-index: var(--z-menu);
  min-width: 120px;
}
</style>
