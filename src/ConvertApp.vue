<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import AppButton from "./components/AppButton.vue";
import AppInput from "./components/AppInput.vue";
import AppModal from "./components/AppModal.vue";
import AppIcon from "./components/AppIcon.vue";
import PasswordBookDialog from "./components/PasswordBookDialog.vue";
import AppPasswordInput from "./components/AppPasswordInput.vue";
import AppSwitch from "./components/AppSwitch.vue";
import { listenReaderStoreChanged } from "./lib/readerStoreWatch";
import {
  normalizePasswordBook,
  prependPassword,
  readPasswordBookFromDiskList,
} from "./lib/passwordBook";
import {
  patchReaderStoreKey,
  readReaderStore,
  STORE_KEY_CONVERT_WINDOW,
  STORE_KEY_PASSWORD_BOOK,
  STORE_KEY_THEME,
} from "./lib/settingsStore";
import { initWindowState } from "./lib/windowState";
import { applyDocumentTheme } from "./lib/uiThemeHint";
import { isLocale } from "./i18n";

const { t, locale } = useI18n();

const CONVERT_PREFS_KEY = "convert";
const CONVERT_PREFS_SAVE_MS = 200;

type ConvertPrefs = {
  pdfRasterize: boolean;
  deleteSource: boolean;
  encryptEnabled: boolean;
  encryptPassword: string;
  passwordBookEnabled: boolean;
  alwaysOnTop: boolean;
  recursiveSubdirs: boolean;
};

type ConvertPhase =
  | ""
  | "processing"
  | "unpacking"
  | "extracting"
  | "rasterizing"
  | "packing"
  | "deleting"
  | "waitingPassword"
  | "done"
  | "skipped"
  | "cancelled"
  | "error";

type QueueItem = {
  id: number;
  path: string;
  name: string;
  status: ConvertPhase;
  done: number;
  total: number;
  error: string;
};

type ConvertProgress = {
  path: string;
  phase: string;
  done: number;
  total: number;
  error?: string | null;
};

type ConvertResult = {
  path: string;
  outcome: string;
  output?: string | null;
};

const PASSWORD_REQUIRED = "password_required";
const PASSWORD_INCORRECT = "password_incorrect";

const items = ref<QueueItem[]>([]);
const pdfRasterize = ref(false);
const deleteSource = ref(true);
const encryptEnabled = ref(false);
const encryptPassword = ref("");
const encryptInput = ref<{ focus: () => void; select: () => void } | null>(null);
const passwordBookEnabled = ref(true);
const alwaysOnTop = ref(true);
const recursiveSubdirs = ref(false);
const passwordBookOpen = ref(false);
const settingsOpen = ref(false);
const settingsPane = ref<HTMLElement | null>(null);
const settingsHasYScroll = ref(false);
const listBody = ref<HTMLElement | null>(null);
const headScrollbarPad = ref(0);
let settingsBodyObserver: ResizeObserver | null = null;
const converting = ref(false);
const dropActive = ref(false);

const passwordOpen = ref(false);
const passwordWrong = ref(false);
const passwordValue = ref("");
const addToPasswordBook = ref(false);
const passwordInput = ref<InstanceType<typeof AppPasswordInput> | null>(null);
let passwordResolve: ((value: { password: string; addToPasswordBook: boolean } | null) => void) | null =
  null;
const passwordBookStatus = ref<{ id: number; text: string } | null>(null);

let nextId = 1;
let unlistenProgress: UnlistenFn | null = null;
let unlistenUi: UnlistenFn | null = null;
let unlistenDrop: UnlistenFn | null = null;
let queueRunning = false;
let listBodyObserver: ResizeObserver | null = null;
/** True only after a real user edit of convert prefs — never from hydrate. */
let convertPrefsDirty = false;
let prefsSaveTimer = 0;
let stopConvertPrefsWatch: (() => void) | null = null;

function convertPrefsPayload(): ConvertPrefs {
  return {
    pdfRasterize: pdfRasterize.value,
    deleteSource: deleteSource.value,
    encryptEnabled: encryptEnabled.value,
    encryptPassword: encryptPassword.value,
    passwordBookEnabled: passwordBookEnabled.value,
    alwaysOnTop: alwaysOnTop.value,
    recursiveSubdirs: recursiveSubdirs.value,
  };
}

function syncHeadScrollbarPad() {
  const el = listBody.value;
  if (!el) {
    headScrollbarPad.value = 0;
    return;
  }
  const hasY = el.scrollHeight > el.clientHeight + 1;
  headScrollbarPad.value = hasY ? Math.max(0, el.offsetWidth - el.clientWidth) : 0;
}

function settingsScrollEl(): HTMLElement | null {
  return settingsPane.value?.closest(".app-modal-body") as HTMLElement | null;
}

function syncSettingsScrollPad() {
  const el = settingsScrollEl();
  settingsHasYScroll.value = !!el && el.scrollHeight > el.clientHeight + 1;
}

function bindSettingsBodyObserver(open: boolean) {
  settingsBodyObserver?.disconnect();
  settingsBodyObserver = null;
  if (!open) {
    settingsHasYScroll.value = false;
    return;
  }
  void nextTick(() => {
    const el = settingsScrollEl();
    if (!el) {
      settingsHasYScroll.value = false;
      return;
    }
    settingsBodyObserver = new ResizeObserver(() => syncSettingsScrollPad());
    settingsBodyObserver.observe(el);
    if (settingsPane.value) settingsBodyObserver.observe(settingsPane.value);
    syncSettingsScrollPad();
  });
}

const controlsDisabled = computed(() => converting.value || passwordOpen.value);

function fileName(path: string) {
  const norm = path.replace(/\\/g, "/");
  const parts = norm.split("/");
  return parts[parts.length - 1] || path;
}

/** Explorer-like name order (digit runs compared numerically). */
function naturalNameCompare(a: string, b: string): number {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
}

function sortQueueItems(list: QueueItem[]) {
  list.sort(
    (left, right) =>
      naturalNameCompare(left.name, right.name) || naturalNameCompare(left.path, right.path),
  );
}

async function setWindowTitle(title: string) {
  document.title = title;
  try {
    await getCurrentWindow().setTitle(title);
  } catch {
    // ignore
  }
}

function refreshWindowTitle() {
  if (!converting.value) {
    void setWindowTitle(t("convertToCbz"));
    return;
  }
  const index = items.value.findIndex((item) => isActiveStatus(item.status));
  if (index < 0) {
    void setWindowTitle(t("convertToCbz"));
    return;
  }
  void setWindowTitle(
    t("convertBusyTitle", {
      current: index + 1,
      total: items.value.length,
    }),
  );
}

function scrollActiveIntoView() {
  void nextTick(() => {
    const row = listBody.value?.querySelector<HTMLElement>(".convert-row.is-active");
    row?.scrollIntoView({ block: "nearest" });
    syncHeadScrollbarPad();
  });
}

function bindListBodyObserver(el: HTMLElement | null) {
  listBodyObserver?.disconnect();
  listBodyObserver = null;
  if (!el) {
    headScrollbarPad.value = 0;
    return;
  }
  listBodyObserver = new ResizeObserver(() => syncHeadScrollbarPad());
  listBodyObserver.observe(el);
  syncHeadScrollbarPad();
}

function phaseLabel(item: QueueItem): string {
  switch (item.status) {
    case "processing":
      return t("convertPhaseProcessing");
    case "unpacking":
      return t("convertPhaseUnpacking");
    case "extracting":
      return t("convertPhaseExtracting");
    case "rasterizing":
      return t("convertPhaseRasterizing");
    case "packing":
      return t("convertPhasePacking");
    case "deleting":
      return t("convertPhaseDeleting");
    case "waitingPassword":
      return t("convertPhaseWaitingPassword");
    case "done":
      return "";
    case "skipped":
      return t("convertPhaseSkipped");
    case "cancelled":
      return t("convertPhaseCancelled");
    case "error":
      return item.error || t("convertPhaseError");
    default:
      return "";
  }
}

function isActiveStatus(status: ConvertPhase): boolean {
  return (
    status === "processing" ||
    status === "unpacking" ||
    status === "extracting" ||
    status === "rasterizing" ||
    status === "packing" ||
    status === "deleting" ||
    status === "waitingPassword"
  );
}

function statusText(item: QueueItem): string {
  if (passwordBookStatus.value?.id === item.id) {
    return passwordBookStatus.value.text;
  }
  const label = phaseLabel(item);
  if (
    (item.status === "unpacking" ||
      item.status === "extracting" ||
      item.status === "rasterizing" ||
      item.status === "packing") &&
    item.total > 0
  ) {
    const pct = Math.min(100, Math.floor((item.done / item.total) * 100));
    return `${label} ${pct}%`;
  }
  return label;
}

function applyTheme(theme: "dark" | "light") {
  applyDocumentTheme(theme);
  void getCurrentWindow().setTheme(theme);
}

async function applyAlwaysOnTop(on: boolean) {
  try {
    await getCurrentWindow().setAlwaysOnTop(on);
  } catch {
    // ignore (e.g. permission missing in non-tauri)
  }
}

function readConvertPrefs(value: unknown): Partial<ConvertPrefs> | null {
  if (!value || typeof value !== "object") return null;
  const raw = value as Record<string, unknown>;
  const next: Partial<ConvertPrefs> = {};
  if (typeof raw.pdfRasterize === "boolean") next.pdfRasterize = raw.pdfRasterize;
  if (typeof raw.deleteSource === "boolean") next.deleteSource = raw.deleteSource;
  if (typeof raw.encryptEnabled === "boolean") next.encryptEnabled = raw.encryptEnabled;
  if (typeof raw.encryptPassword === "string") next.encryptPassword = raw.encryptPassword;
  if (typeof raw.passwordBookEnabled === "boolean") {
    next.passwordBookEnabled = raw.passwordBookEnabled;
  }
  if (typeof raw.alwaysOnTop === "boolean") next.alwaysOnTop = raw.alwaysOnTop;
  if (typeof raw.recursiveSubdirs === "boolean") next.recursiveSubdirs = raw.recursiveSubdirs;
  return next;
}

async function saveConvertPrefs() {
  if (!convertPrefsDirty) return;
  try {
    // Only the `convert` key — never rewrite theme/locale/settings owned by the reader.
    await patchReaderStoreKey(CONVERT_PREFS_KEY, convertPrefsPayload());
    convertPrefsDirty = false;
  } catch {
    // ignore
  }
}

function scheduleSaveConvertPrefs() {
  convertPrefsDirty = true;
  window.clearTimeout(prefsSaveTimer);
  prefsSaveTimer = window.setTimeout(() => {
    void saveConvertPrefs();
  }, CONVERT_PREFS_SAVE_MS);
}

/** Bind after hydrate so restore assignments cannot mark dirty / schedule save. */
function bindConvertPrefsUserWatch() {
  stopConvertPrefsWatch?.();
  stopConvertPrefsWatch = watch(
    [
      pdfRasterize,
      deleteSource,
      encryptEnabled,
      encryptPassword,
      passwordBookEnabled,
      alwaysOnTop,
      recursiveSubdirs,
    ],
    () => {
      scheduleSaveConvertPrefs();
    },
  );
}

async function hydrateUi() {
  try {
    const root = await readReaderStore();
    if (root) {
      const savedTheme = root[STORE_KEY_THEME];
      if (savedTheme === "light" || savedTheme === "dark") {
        applyTheme(savedTheme);
      }
      const savedLocale = root.locale;
      if (typeof savedLocale === "string" && isLocale(savedLocale)) {
        locale.value = savedLocale;
      }
      const prefs = readConvertPrefs(root[CONVERT_PREFS_KEY]);
      if (prefs) {
        if (typeof prefs.pdfRasterize === "boolean") pdfRasterize.value = prefs.pdfRasterize;
        if (typeof prefs.deleteSource === "boolean") deleteSource.value = prefs.deleteSource;
        if (typeof prefs.encryptEnabled === "boolean") encryptEnabled.value = prefs.encryptEnabled;
        if (typeof prefs.encryptPassword === "string") encryptPassword.value = prefs.encryptPassword;
        if (typeof prefs.passwordBookEnabled === "boolean") {
          passwordBookEnabled.value = prefs.passwordBookEnabled;
        }
        if (typeof prefs.alwaysOnTop === "boolean") {
          alwaysOnTop.value = prefs.alwaysOnTop;
        }
        if (typeof prefs.recursiveSubdirs === "boolean") {
          recursiveSubdirs.value = prefs.recursiveSubdirs;
        }
        await nextTick();
      }
    }
    convertPrefsDirty = false;
    await applyAlwaysOnTop(alwaysOnTop.value);
  } catch {
    // ignore
  }
}

async function loadPasswordBookForDialog() {
  return readPasswordBookFromDiskList();
}

async function savePasswordBookForDialog(book: string[]) {
  await patchReaderStoreKey(STORE_KEY_PASSWORD_BOOK, normalizePasswordBook(book));
}

async function persistPasswordBookEntry(password: string) {
  if (password === "") return;
  const current = await readPasswordBookFromDiskList();
  await patchReaderStoreKey(
    STORE_KEY_PASSWORD_BOOK,
    prependPassword(current, password),
  );
}

const CONVERT_EXTS = [
  "zip",
  "cbr",
  "rar",
  "7z",
  "pdf",
  "epub",
  "mobi",
  "azw3",
  "azw",
] as const;
const CONVERT_EXT_SET = new Set<string>(CONVERT_EXTS);

function pathExt(path: string) {
  const name = fileName(path);
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

function isConvertiblePath(path: string) {
  return CONVERT_EXT_SET.has(pathExt(path));
}

let pickingSources = false;

async function enqueueCollectedPaths(paths: string[]) {
  if (!paths.length) return;
  try {
    const collected = await invoke<string[]>("list_convert_sources", {
      paths,
      recursive: recursiveSubdirs.value,
    });
    enqueuePaths(collected);
  } catch {
    enqueuePaths(paths);
  }
}

async function pickConvertFiles() {
  if (pickingSources || passwordOpen.value) return;
  pickingSources = true;
  try {
    const selected = await open({
      multiple: true,
      filters: [{ name: "Comic", extensions: [...CONVERT_EXTS] }],
    });
    if (Array.isArray(selected)) enqueuePaths(selected);
    else if (typeof selected === "string") enqueuePaths([selected]);
  } catch {
    // Dialog cancelled or unavailable outside Tauri.
  } finally {
    pickingSources = false;
  }
}

async function pickConvertDirectory() {
  if (pickingSources || passwordOpen.value) return;
  pickingSources = true;
  try {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") await enqueueCollectedPaths([selected]);
  } catch {
    // Dialog cancelled or unavailable outside Tauri.
  } finally {
    pickingSources = false;
  }
}

function enqueuePaths(paths: string[]) {
  const existing = new Set(items.value.map((item) => item.path));
  const batch: QueueItem[] = [];
  for (const path of paths) {
    const trimmed = path.trim();
    if (!trimmed || existing.has(trimmed) || !isConvertiblePath(trimmed)) continue;
    existing.add(trimmed);
    batch.push({
      id: nextId++,
      path: trimmed,
      name: fileName(trimmed),
      status: "",
      done: 0,
      total: 0,
      error: "",
    });
  }
  if (!batch.length) return;
  // Sort only this drop batch, then append — do not reorder the whole queue.
  sortQueueItems(batch);
  items.value.push(...batch);
  refreshWindowTitle();
  void pumpQueue();
}

function clearList() {
  if (controlsDisabled.value) return;
  items.value = [];
  refreshWindowTitle();
}

function askPassword(
  wrong: boolean,
): Promise<{ password: string; addToPasswordBook: boolean } | null> {
  return new Promise((resolve) => {
    if (passwordResolve) passwordResolve(null);
    passwordWrong.value = wrong;
    passwordValue.value = "";
    addToPasswordBook.value = false;
    passwordOpen.value = true;
    passwordResolve = resolve;
    void nextTick(() => {
      passwordInput.value?.setRevealed(true);
      passwordInput.value?.focusSelect();
    });
  });
}

function submitPassword() {
  const resolve = passwordResolve;
  passwordResolve = null;
  passwordOpen.value = false;
  resolve?.({
    password: passwordValue.value,
    addToPasswordBook: passwordBookEnabled.value && addToPasswordBook.value,
  });
}

function cancelPassword() {
  const resolve = passwordResolve;
  passwordResolve = null;
  passwordOpen.value = false;
  resolve?.(null);
}

function isPasswordError(message: string) {
  return message === PASSWORD_REQUIRED || message === PASSWORD_INCORRECT;
}

function findItem(path: string) {
  return items.value.find((item) => item.path === path);
}

function applyProgress(progress: ConvertProgress) {
  const item = findItem(progress.path);
  if (!item) return;
  if (progress.phase === "error" && progress.error) {
    item.status = "error";
    item.error = progress.error;
    return;
  }
  if (progress.phase === "done") {
    item.status = "done";
    item.done = progress.done;
    item.total = progress.total;
    return;
  }
  if (progress.phase === "skipped") {
    item.status = "skipped";
    return;
  }
  item.status = progress.phase as ConvertPhase;
  item.done = progress.done;
  item.total = progress.total;
  if (progress.error) item.error = progress.error;
}

type PasswordBookTryOutcome =
  | { status: "hit"; password: string }
  | { status: "not_encrypted" }
  | { status: "failed" };

async function tryPasswordBookForItem(
  item: QueueItem,
  passwords: string[],
): Promise<PasswordBookTryOutcome> {
  if (!passwords.length) return { status: "failed" };
  const total = passwords.length;
  passwordBookStatus.value = {
    id: item.id,
    text: t("passwordBookTrying", { current: 1, total }),
  };
  const unlisten = await listen<{ current: number; total: number }>(
    "password-book-progress",
    (event) => {
      const current = Math.max(1, event.payload.current || 1);
      const progressTotal = Math.max(total, event.payload.total || total);
      passwordBookStatus.value = {
        id: item.id,
        text: t("passwordBookTrying", { current, total: progressTotal }),
      };
    },
  );
  try {
    const result = await invoke<{ password: string | null }>("try_archive_passwords", {
      path: item.path,
      passwords,
      locale: locale.value,
    });
    if (result.password == null) return { status: "not_encrypted" };
    return { status: "hit", password: result.password };
  } catch (error) {
    const message =
      typeof error === "string"
        ? error
        : error && typeof error === "object" && "message" in error
          ? String((error as { message: unknown }).message)
          : String(error);
    if (isPasswordError(message)) return { status: "failed" };
    throw error;
  } finally {
    unlisten();
    if (passwordBookStatus.value?.id === item.id) {
      passwordBookStatus.value = null;
    }
  }
}

async function convertOne(item: QueueItem): Promise<void> {
  let password: string | undefined;
  let triedPasswordBook = false;
  let passwordFromBook = false;
  let addManualToBook = false;
  while (true) {
    try {
      const result = await invoke<ConvertResult>("convert_one_to_cbz", {
        path: item.path,
        locale: locale.value,
        password: password ?? null,
        pdfRasterize: pdfRasterize.value,
        deleteSource: deleteSource.value,
        encryptPassword:
          encryptEnabled.value && encryptPassword.value.trim()
            ? encryptPassword.value.trim()
            : null,
      });
      if (
        password &&
        passwordBookEnabled.value &&
        (passwordFromBook || addManualToBook)
      ) {
        await persistPasswordBookEntry(password);
      }
      if (result.outcome === "skipped") {
        item.status = "skipped";
      } else {
        item.status = "done";
      }
      return;
    } catch (error) {
      const message =
        typeof error === "string"
          ? error
          : error && typeof error === "object" && "message" in error
            ? String((error as { message: unknown }).message)
            : String(error);
      if (isPasswordError(message)) {
        if (
          message === PASSWORD_REQUIRED &&
          !triedPasswordBook &&
          passwordBookEnabled.value
        ) {
          triedPasswordBook = true;
          try {
            const book = await readPasswordBookFromDiskList();
            if (book.length) {
              const outcome = await tryPasswordBookForItem(item, book);
              if (outcome.status === "hit") {
                password = outcome.password;
                passwordFromBook = true;
                continue;
              }
              if (outcome.status === "not_encrypted") {
                password = undefined;
                continue;
              }
            }
          } catch (bookError) {
            item.status = "error";
            item.error =
              typeof bookError === "string"
                ? bookError
                : bookError && typeof bookError === "object" && "message" in bookError
                  ? String((bookError as { message: unknown }).message)
                  : String(bookError);
            return;
          }
        }
        item.status = "waitingPassword";
        const next = await askPassword(message === PASSWORD_INCORRECT);
        if (next == null) {
          item.status = "cancelled";
          return;
        }
        password = next.password;
        addManualToBook = passwordBookEnabled.value && next.addToPasswordBook;
        passwordFromBook = false;
        continue;
      }
      item.status = "error";
      item.error = message;
      return;
    }
  }
}

async function pumpQueue() {
  if (queueRunning) return;
  queueRunning = true;
  converting.value = true;
  try {
    while (true) {
      const next = items.value.find((item) => item.status === "");
      if (!next) break;
      next.status = "processing";
      refreshWindowTitle();
      scrollActiveIntoView();
      await convertOne(next);
    }
  } finally {
    converting.value = false;
    queueRunning = false;
    refreshWindowTitle();
    // New drops may have arrived while finishing.
    if (items.value.some((item) => item.status === "")) {
      void pumpQueue();
    }
  }
}

onMounted(async () => {
  await hydrateUi();
  await initWindowState({
    key: STORE_KEY_CONVERT_WINDOW,
    minWidth: 600,
    minHeight: 400,
  });
  // Watch only after restore — open/close with no edits must not touch disk.
  bindConvertPrefsUserWatch();
  watch(alwaysOnTop, (on) => {
    void applyAlwaysOnTop(on);
  });
  refreshWindowTitle();
  unlistenProgress = await listen<ConvertProgress>("convert-progress", (event) => {
    applyProgress(event.payload);
    scrollActiveIntoView();
  });
  // Config sync: reader.json changed → apply theme/locale.
  unlistenUi = await listenReaderStoreChanged(() => {
    void (async () => {
      try {
        const root = await readReaderStore();
        if (!root) return;
        const savedTheme = root[STORE_KEY_THEME];
        if (savedTheme === "light" || savedTheme === "dark") {
          applyTheme(savedTheme);
        }
        const savedLocale = root.locale;
        if (typeof savedLocale === "string" && isLocale(savedLocale)) {
          locale.value = savedLocale;
        }
      } catch {
        // ignore
      }
    })();
  });
  const win = getCurrentWindow();
  unlistenDrop = await win.onDragDropEvent((event) => {
    if (event.payload.type === "enter" || event.payload.type === "over") {
      dropActive.value = true;
      return;
    }
    if (event.payload.type === "leave") {
      dropActive.value = false;
      return;
    }
    if (event.payload.type === "drop") {
      dropActive.value = false;
      void enqueueCollectedPaths(event.payload.paths ?? []);
    }
  });
  let closeFlushed = false;
  void win.onCloseRequested(async (event) => {
    if (closeFlushed) return;
    window.clearTimeout(prefsSaveTimer);
    if (!convertPrefsDirty) {
      closeFlushed = true;
      return;
    }
    event.preventDefault();
    try {
      await saveConvertPrefs();
    } catch {
      // ignore
    }
    closeFlushed = true;
    try {
      await win.close();
    } catch {
      // Already gone.
    }
  });
});

watch(locale, () => {
  refreshWindowTitle();
});

watch(encryptEnabled, (enabled, wasEnabled) => {
  // Only when the user flips off → on; skip restore / window open.
  if (enabled && wasEnabled === false) {
    void nextTick(() => {
      encryptInput.value?.focus();
      encryptInput.value?.select();
    });
  }
  if (settingsOpen.value) void nextTick(() => syncSettingsScrollPad());
});

watch(settingsOpen, (open) => {
  bindSettingsBodyObserver(open);
});

watch(listBody, (el) => {
  bindListBodyObserver(el);
});

watch(
  () => items.value.length,
  () => {
    void nextTick(() => syncHeadScrollbarPad());
  },
);

onBeforeUnmount(() => {
  window.clearTimeout(prefsSaveTimer);
  stopConvertPrefsWatch?.();
  stopConvertPrefsWatch = null;
  listBodyObserver?.disconnect();
  listBodyObserver = null;
  settingsBodyObserver?.disconnect();
  settingsBodyObserver = null;
  unlistenProgress?.();
  unlistenUi?.();
  unlistenDrop?.();
  if (passwordResolve) passwordResolve(null);
});
</script>

<template>
  <div class="convert-app">
    <header class="convert-bar convert-bar--top">
      <div class="convert-bar-left">
        <AppButton type="primary" :disabled="passwordOpen" @click="pickConvertFiles">
          {{ t("convertSelectFiles") }}
        </AppButton>
        <AppButton plain :disabled="passwordOpen" @click="pickConvertDirectory">
          {{ t("convertSelectDirectory") }}
        </AppButton>
        <label class="convert-bar-switch">
          <AppSwitch
            v-model="recursiveSubdirs"
            size="sm"
            :aria-label="t('convertRecursiveSubdirs')"
          />
          <span>{{ t("convertRecursiveSubdirs") }}</span>
        </label>
      </div>
      <div class="convert-bar-right">
        <label class="convert-bar-switch">
          <AppSwitch v-model="alwaysOnTop" size="sm" :aria-label="t('convertAlwaysOnTop')" />
          <span>{{ t("convertAlwaysOnTop") }}</span>
        </label>
      </div>
    </header>
    <div class="convert-list-wrap">
      <template v-if="items.length">
        <div
          class="convert-list-head"
          :style="{ paddingRight: headScrollbarPad ? `${headScrollbarPad}px` : undefined }"
        >
          <div class="convert-row convert-row--head">
            <span class="convert-row-name">{{ t("convertColName") }}</span>
            <span class="convert-row-status">{{ t("convertColStatus") }}</span>
          </div>
        </div>
        <div ref="listBody" class="convert-list-body">
          <div
            v-for="item in items"
            :key="item.id"
            class="convert-row"
            :class="{ 'is-active': isActiveStatus(item.status) }"
          >
            <span class="convert-row-name" :title="item.path">{{ item.name }}</span>
            <span
              class="convert-row-status"
              :class="{
                ok: item.status === 'done',
                skipped: item.status === 'skipped',
                cancelled: item.status === 'cancelled',
                err: item.status === 'error',
                active: isActiveStatus(item.status),
              }"
            >
              <AppIcon v-if="item.status === 'done'" name="checked" class="convert-status-check" />
              <template v-else>{{ statusText(item) }}</template>
            </span>
          </div>
        </div>
      </template>
      <div v-else class="convert-empty">
        <strong>{{ t("convertDropHint") }}</strong>
        <ul class="convert-empty-formats">
          <li>{{ t("convertFormatZip") }}</li>
          <li>{{ t("convertFormatArchive") }}</li>
          <li>{{ t("convertFormatEbook") }}</li>
        </ul>
      </div>
    </div>

    <footer class="convert-bar convert-bar--bottom">
      <AppButton plain icon="setting" @click="settingsOpen = true">
        {{ t("settings") }}
      </AppButton>
      <AppButton
        plain
        type="warning"
        type-on-hover
        icon="clean"
        :disabled="controlsDisabled || !items.length"
        @click="clearList"
      >
        {{ t("convertClear") }}
      </AppButton>
    </footer>

    <AppModal
      v-model="settingsOpen"
      :title="t('settingsTitle')"
      max-width="640px"
      panel-class="convert-settings-dialog"
      :mask-closable="false"
    >
      <div
        ref="settingsPane"
        class="convert-settings"
        :class="{ 'has-y-scroll': settingsHasYScroll }"
      >
        <div class="settings-body">
          <div class="settings-row">
            <div class="settings-row-main">
              <span class="settings-label">{{ t("passwordBookEnabled") }}</span>
              <div class="settings-row-controls">
                <AppButton
                  v-if="passwordBookEnabled"
                  plain
                  :disabled="controlsDisabled"
                  @click="passwordBookOpen = true"
                >
                  {{ t("passwordBookManage") }}
                </AppButton>
                <AppSwitch v-model="passwordBookEnabled" :disabled="controlsDisabled" />
              </div>
            </div>
            <p class="settings-hint">{{ t("passwordBookEnabledHint") }}</p>
          </div>
        </div>
        <div class="settings-body">
          <div class="settings-row">
            <div class="settings-row-main">
              <span class="settings-label">{{ t("pdfRasterize") }}</span>
              <AppSwitch v-model="pdfRasterize" :disabled="controlsDisabled" />
            </div>
            <p class="settings-hint settings-hint-preline">{{ t("pdfRasterizeHint") }}</p>
          </div>
        </div>
        <div class="settings-body">
          <div class="settings-row">
            <div class="settings-row-main">
              <span class="settings-label">{{ t("convertEncrypt") }}</span>
              <div class="settings-row-controls">
                <AppInput
                  v-if="encryptEnabled"
                  ref="encryptInput"
                  v-model="encryptPassword"
                  class="convert-encrypt-input"
                  type="text"
                  :disabled="controlsDisabled"
                  :placeholder="t('convertEncryptPlaceholder')"
                  autocomplete="off"
                  :spellcheck="false"
                />
                <AppSwitch v-model="encryptEnabled" :disabled="controlsDisabled" />
              </div>
            </div>
          </div>
        </div>
        <div class="settings-body">
          <div class="settings-row">
            <div class="settings-row-main">
              <span class="settings-label">{{ t("convertDeleteSource") }}</span>
              <AppSwitch v-model="deleteSource" :disabled="controlsDisabled" />
            </div>
          </div>
        </div>
      </div>
    </AppModal>

    <div v-if="dropActive" class="drop-overlay" aria-hidden="true">
      <div class="drop-overlay-frame">
        <strong>{{ t("convertDropHint") }}</strong>
      </div>
    </div>

    <AppModal
      v-model="passwordOpen"
      :title="t('filePasswordTitle')"
      :mask-closable="false"
      :close-on-esc="true"
      :body-scroll="false"
      max-width="440px"
      panel-class="file-password-dialog"
      @update:model-value="(open) => { if (!open) cancelPassword(); }"
    >
      <AppPasswordInput
        ref="passwordInput"
        v-model="passwordValue"
        :placeholder="passwordWrong ? t('filePasswordWrong') : t('filePasswordPlaceholder')"
        persist-key="supermanga.filePromptShowPassword"
        @keydown="(event) => { if (event.key === 'Enter') { event.preventDefault(); submitPassword(); } }"
      />
      <template #footer>
        <div class="app-modal-actions">
          <label v-if="passwordBookEnabled" class="file-password-add-book">
            <AppSwitch
              v-model="addToPasswordBook"
              size="sm"
              :aria-label="t('passwordBookAddOnOpen')"
            />
            <span>{{ t("passwordBookAddOnOpen") }}</span>
          </label>
          <div class="app-modal-actions-end">
            <AppButton plain @click="cancelPassword">{{ t("cancel") }}</AppButton>
            <AppButton type="primary" @click="submitPassword">{{ t("ok") }}</AppButton>
          </div>
        </div>
      </template>
    </AppModal>

    <PasswordBookDialog
      v-model="passwordBookOpen"
      :load-book="loadPasswordBookForDialog"
      :save-book="savePasswordBookForDialog"
    />
  </div>
</template>

<style>
/* Convert window entry: html/body + panel-class chrome for nested dialogs. */
html,
body,
#app {
  margin: 0;
  height: 100%;
  overflow: hidden;
  background: var(--bg);
  color: var(--ink);
}

.convert-app {
  display: flex;
  flex-direction: column;
  height: 100%;
  position: relative;
}

.convert-list-wrap {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.convert-list-head {
  flex: 0 0 auto;
  box-sizing: border-box;
  background: var(--chrome);
  border-bottom: 1px solid var(--line);
}

.convert-list-body {
  flex: 1 1 auto;
  min-height: 0;
  overflow: auto;
}

.convert-empty {
  margin: auto;
  height: 100%;
  display: flex;
  flex-direction: column;
  gap: 12px;
  align-items: center;
  justify-content: center;
  text-align: center;
  max-width: 500px;
  padding: 24px;
  color: var(--muted);
  font-size: 14px;
}

.convert-empty strong {
  color: var(--ink);
  font-size: 22px;
  font-weight: 700;
}

.convert-empty-formats {
  margin: 0;
  padding-left: 1.25em;
  text-align: left;
  line-height: 1.7;
  list-style: disc;
}

.convert-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--line);
  font-size: 13px;
}

.convert-row--head {
  border-bottom: none;
  color: var(--muted);
  font-weight: 600;
}

.convert-row-name {
  flex: 1 1 auto;
  min-width: 0;
  word-break: break-all;
}

.convert-row-status {
  flex: 0 0 auto;
  max-width: min(280px, 45%);
  color: var(--muted);
  text-align: right;
  white-space: nowrap;
}

.convert-row-status.active {
  color: var(--accent);
}

.convert-row-status.ok {
  color: var(--success);
}

.convert-row-status.skipped {
  color: var(--muted);
}

.convert-row-status.cancelled {
  color: var(--warning);
}

.convert-row-status.err {
  color: var(--danger);
  white-space: normal;
  word-break: break-word;
}

.convert-row-status .convert-status-check,
.convert-row-status .convert-status-check.app-icon,
.convert-row-status .convert-status-check.app-icon svg {
  display: block;
  width: 16px;
  height: 16px;
}

.convert-bar {
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 12px;
  background: var(--chrome);
}

.convert-bar--top {
  flex-wrap: nowrap;
  overflow: hidden;
  border-bottom: 1px solid var(--line);
}

.convert-bar--bottom {
  justify-content: space-between;
  overflow: hidden;
  border-top: 1px solid var(--line);
}

.convert-bar-left,
.convert-bar-right {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 12px;
  min-width: 0;
}

.convert-bar-left {
  flex: 1 1 auto;
  overflow: hidden;
}

.convert-bar-right {
  flex: 0 0 auto;
}

.convert-bar-switch {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex: 0 0 auto;
  font-size: 13px;
  color: var(--ink);
  cursor: pointer;
  user-select: none;
  white-space: nowrap;
}

.convert-bar .app-button {
  flex: 0 0 auto;
}

.convert-settings {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.convert-settings.has-y-scroll {
  /* Leave room between cards and the classic scrollbar (match settings tab scroller). */
  padding-right: 12px;
}

.convert-settings .settings-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 16px;
  background: var(--bg);
  border-radius: 8px;
}

.convert-settings .settings-row {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.convert-settings .settings-row-main {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: nowrap;
  gap: 16px;
  min-width: 0;
}

.convert-settings .settings-label {
  font-size: 14px;
  color: var(--ink);
  flex: 1 1 0;
  min-width: 0;
}

.convert-settings .settings-row-main > :last-child {
  flex: 0 0 auto;
  margin-left: auto;
}

.convert-settings .settings-row-controls {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  flex: 0 0 auto;
  margin-left: auto;
}

.convert-settings .settings-hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--muted);
}

.convert-settings .settings-hint-preline {
  white-space: pre-line;
}

.convert-settings .convert-encrypt-input {
  width: 140px;
  max-width: 40vw;
  box-sizing: border-box;
  flex: 0 0 auto;
}

.app-modal-backdrop .app-modal-panel.convert-settings-dialog {
  background: var(--surface);
  max-height: min(90vh, 560px);
}

.app-modal-panel.convert-settings-dialog .app-modal-body {
  gap: 0;
}

.app-modal-panel.file-password-dialog {
  max-height: min(90vh, 320px);
}

.app-modal-panel.file-password-dialog .app-modal-body {
  gap: 12px;
}

.app-modal-panel.file-password-dialog .file-password-add-book {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
  font-size: 13px;
  color: var(--ink);
  cursor: pointer;
  user-select: none;
}
</style>
