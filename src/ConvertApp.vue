<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { load, type Store } from "@tauri-apps/plugin-store";

import AppModal from "./components/AppModal.vue";
import Icon from "./components/Icon.vue";
import SwitchToggle from "./components/SwitchToggle.vue";
import { APP_UI_SYNC_EVENT, type AppUiSync } from "./lib/appLog";
import { getReaderStorePath } from "./lib/cacheDir";
import { isLocale } from "./i18n";

const { t, locale } = useI18n();

const CONVERT_PREFS_KEY = "convert";
const CONVERT_PREFS_SAVE_MS = 200;

type ConvertPrefs = {
  pdfRasterize: boolean;
  deleteSource: boolean;
  encryptEnabled: boolean;
  encryptPassword: string;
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
const encryptInput = ref<HTMLInputElement | null>(null);
const listBody = ref<HTMLElement | null>(null);
const headScrollbarPad = ref(0);
const converting = ref(false);
const dropActive = ref(false);

const passwordOpen = ref(false);
const passwordWrong = ref(false);
const passwordValue = ref("");
const revealPassword = ref(false);
const passwordInput = ref<HTMLInputElement | null>(null);
let passwordResolve: ((value: string | null) => void) | null = null;

let nextId = 1;
let unlistenProgress: UnlistenFn | null = null;
let unlistenUi: UnlistenFn | null = null;
let unlistenDrop: UnlistenFn | null = null;
let queueRunning = false;
let listBodyObserver: ResizeObserver | null = null;
let prefsStore: Store | null = null;
let prefsReady = false;
let applyingPrefs = false;
let prefsSaveTimer = 0;

function syncHeadScrollbarPad() {
  const el = listBody.value;
  if (!el) {
    headScrollbarPad.value = 0;
    return;
  }
  const hasY = el.scrollHeight > el.clientHeight + 1;
  headScrollbarPad.value = hasY ? Math.max(0, el.offsetWidth - el.clientWidth) : 0;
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
    const row = listBody.value?.querySelector<HTMLElement>("tr.is-active");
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
  document.documentElement.classList.toggle("theme-light", theme === "light");
  document.documentElement.style.colorScheme = theme;
  void getCurrentWindow().setTheme(theme);
}

function readConvertPrefs(value: unknown): Partial<ConvertPrefs> | null {
  if (!value || typeof value !== "object") return null;
  const raw = value as Record<string, unknown>;
  const next: Partial<ConvertPrefs> = {};
  if (typeof raw.pdfRasterize === "boolean") next.pdfRasterize = raw.pdfRasterize;
  if (typeof raw.deleteSource === "boolean") next.deleteSource = raw.deleteSource;
  if (typeof raw.encryptEnabled === "boolean") next.encryptEnabled = raw.encryptEnabled;
  if (typeof raw.encryptPassword === "string") next.encryptPassword = raw.encryptPassword;
  return next;
}

async function saveConvertPrefs() {
  if (!prefsStore) return;
  const payload: ConvertPrefs = {
    pdfRasterize: pdfRasterize.value,
    deleteSource: deleteSource.value,
    encryptEnabled: encryptEnabled.value,
    encryptPassword: encryptPassword.value,
  };
  try {
    await prefsStore.set(CONVERT_PREFS_KEY, payload);
    await prefsStore.save();
  } catch {
    // ignore
  }
}

function scheduleSaveConvertPrefs() {
  if (!prefsReady) return;
  window.clearTimeout(prefsSaveTimer);
  prefsSaveTimer = window.setTimeout(() => {
    void saveConvertPrefs();
  }, CONVERT_PREFS_SAVE_MS);
}

async function hydrateUi() {
  try {
    const storePath = await getReaderStorePath();
    const store = await load(storePath, { autoSave: false, defaults: {} });
    prefsStore = store;
    const settings = (await store.get("settings")) as
      | { theme?: string; language?: string }
      | null;
    if (settings?.theme === "light" || settings?.theme === "dark") {
      applyTheme(settings.theme);
    }
    if (settings?.language && isLocale(settings.language)) {
      locale.value = settings.language;
    }
    const prefs = readConvertPrefs(await store.get(CONVERT_PREFS_KEY));
    if (prefs) {
      applyingPrefs = true;
      try {
        if (typeof prefs.pdfRasterize === "boolean") pdfRasterize.value = prefs.pdfRasterize;
        if (typeof prefs.deleteSource === "boolean") deleteSource.value = prefs.deleteSource;
        if (typeof prefs.encryptEnabled === "boolean") encryptEnabled.value = prefs.encryptEnabled;
        if (typeof prefs.encryptPassword === "string") encryptPassword.value = prefs.encryptPassword;
        await nextTick();
      } finally {
        applyingPrefs = false;
      }
    }
  } catch {
    // ignore
  } finally {
    prefsReady = true;
  }
}

const CONVERT_EXTS = new Set([
  "zip",
  "cbr",
  "rar",
  "7z",
  "pdf",
  "epub",
  "mobi",
  "azw3",
  "azw",
]);

function pathExt(path: string) {
  const name = fileName(path);
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1).toLowerCase();
}

function isConvertiblePath(path: string) {
  return CONVERT_EXTS.has(pathExt(path));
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

function askPassword(wrong: boolean): Promise<string | null> {
  return new Promise((resolve) => {
    if (passwordResolve) passwordResolve(null);
    passwordWrong.value = wrong;
    passwordValue.value = "";
    passwordOpen.value = true;
    passwordResolve = resolve;
    void nextTick(() => {
      passwordInput.value?.focus();
      passwordInput.value?.select();
    });
  });
}

function submitPassword() {
  const resolve = passwordResolve;
  passwordResolve = null;
  passwordOpen.value = false;
  resolve?.(passwordValue.value);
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

async function convertOne(item: QueueItem): Promise<void> {
  let password: string | undefined;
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
        item.status = "waitingPassword";
        const next = await askPassword(message === PASSWORD_INCORRECT);
        if (next == null) {
          item.status = "cancelled";
          return;
        }
        password = next;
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
  refreshWindowTitle();
  unlistenProgress = await listen<ConvertProgress>("convert-progress", (event) => {
    applyProgress(event.payload);
    scrollActiveIntoView();
  });
  unlistenUi = await listen<AppUiSync>(APP_UI_SYNC_EVENT, (event) => {
    const payload = event.payload;
    if (payload.theme === "light" || payload.theme === "dark") {
      applyTheme(payload.theme);
    }
    if (payload.locale && isLocale(payload.locale)) {
      locale.value = payload.locale;
    }
  });
  unlistenDrop = await getCurrentWindow().onDragDropEvent((event) => {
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
      enqueuePaths(event.payload.paths ?? []);
    }
  });
});

watch(locale, () => {
  refreshWindowTitle();
});

watch(encryptEnabled, (enabled, wasEnabled) => {
  // Only when the user flips off → on; skip restore / window open.
  if (!enabled || wasEnabled !== false || applyingPrefs || !prefsReady) return;
  void nextTick(() => {
    encryptInput.value?.focus();
    encryptInput.value?.select();
  });
});

watch(
  [pdfRasterize, deleteSource, encryptEnabled, encryptPassword],
  () => {
    scheduleSaveConvertPrefs();
  },
);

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
  if (prefsReady) void saveConvertPrefs();
  listBodyObserver?.disconnect();
  listBodyObserver = null;
  unlistenProgress?.();
  unlistenUi?.();
  unlistenDrop?.();
  if (passwordResolve) passwordResolve(null);
});
</script>

<template>
  <div class="convert-app">
    <div class="convert-list-wrap">
      <template v-if="items.length">
        <div
          class="convert-list-head"
          :style="{ paddingRight: headScrollbarPad ? `${headScrollbarPad}px` : undefined }"
        >
          <table class="convert-table">
            <colgroup>
              <col class="col-name" />
              <col class="col-status" />
            </colgroup>
            <thead>
              <tr>
                <th class="col-name">{{ t("convertColName") }}</th>
                <th class="col-status">{{ t("convertColStatus") }}</th>
              </tr>
            </thead>
          </table>
        </div>
        <div ref="listBody" class="convert-list-body">
          <table class="convert-table">
            <colgroup>
              <col class="col-name" />
              <col class="col-status" />
            </colgroup>
            <tbody>
              <tr
                v-for="item in items"
                :key="item.id"
                :class="{ 'is-active': isActiveStatus(item.status) }"
              >
                <td class="col-name" :title="item.path">{{ item.name }}</td>
                <td
                  class="col-status"
                  :class="{
                    ok: item.status === 'done',
                    skipped: item.status === 'skipped',
                    cancelled: item.status === 'cancelled',
                    err: item.status === 'error',
                    active: isActiveStatus(item.status),
                  }"
                >
                  <Icon v-if="item.status === 'done'" name="checked" class="convert-status-check" />
                  <template v-else>{{ statusText(item) }}</template>
                </td>
              </tr>
            </tbody>
          </table>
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

    <footer class="convert-bar">
      <div class="convert-bar-left">
        <label class="convert-switch">
          <SwitchToggle v-model="pdfRasterize" size="sm" :disabled="controlsDisabled" />
          <span>{{ t("pdfRasterize") }}</span>
        </label>
        <label class="convert-switch">
          <SwitchToggle v-model="deleteSource" size="sm" :disabled="controlsDisabled" />
          <span>{{ t("convertDeleteSource") }}</span>
        </label>
        <label class="convert-encrypt">
          <SwitchToggle v-model="encryptEnabled" size="sm" :disabled="controlsDisabled" />
          <span>{{ t("convertEncrypt") }}</span>
          <input
            v-if="encryptEnabled"
            ref="encryptInput"
            v-model="encryptPassword"
            class="convert-encrypt-input"
            type="text"
            :disabled="controlsDisabled"
            :placeholder="t('convertEncryptPlaceholder')"
            autocomplete="off"
            spellcheck="false"
          />
        </label>
      </div>
      <button type="button" :disabled="controlsDisabled || !items.length" @click="clearList">
        {{ t("convertClear") }}
      </button>
    </footer>

    <div v-if="dropActive" class="drop-overlay" aria-hidden="true">
      <div class="drop-overlay-frame">
        <strong>{{ t("convertDropHint") }}</strong>
      </div>
    </div>

    <AppModal
      v-model="passwordOpen"
      :title="t('pdfPasswordTitle')"
      :mask-closable="false"
      :close-on-esc="true"
      :body-scroll="false"
      max-width="440px"
      panel-class="pdf-password-dialog"
      @update:model-value="(open) => { if (!open) cancelPassword(); }"
    >
      <p class="pdf-password-msg">
        {{ passwordWrong ? t("pdfPasswordWrong") : t("pdfPasswordRequired") }}
      </p>
      <input
        ref="passwordInput"
        v-model="passwordValue"
        class="pdf-password-input"
        :type="revealPassword ? 'text' : 'password'"
        :placeholder="t('pdfPasswordPlaceholder')"
        autocomplete="off"
        spellcheck="false"
        @keydown.enter.prevent="submitPassword"
      />
      <template #footer>
        <div class="app-modal-actions">
          <label class="checkbox pdf-password-reveal">
            <input v-model="revealPassword" type="checkbox" />
            <span class="checkbox-label">{{ t("revealPassword") }}</span>
          </label>
          <div class="app-modal-actions-end">
            <button type="button" class="ghost" @click="cancelPassword">{{ t("cancel") }}</button>
            <button type="button" class="primary" @click="submitPassword">{{ t("ok") }}</button>
          </div>
        </div>
      </template>
    </AppModal>
  </div>
</template>

<style>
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

.convert-list-head .convert-table th {
  border-bottom: none;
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

.convert-table {
  width: 100%;
  table-layout: fixed;
  border-collapse: collapse;
  font-size: 13px;
}

.convert-table col.col-name {
  width: 62%;
}

.convert-table col.col-status {
  width: 38%;
}

.convert-table th,
.convert-table td {
  padding: 8px 12px;
  border-bottom: 1px solid var(--line);
  text-align: left;
  vertical-align: top;
}

.convert-table th.col-status,
.convert-table td.col-status {
  text-align: right;
}

.convert-table th {
  background: var(--chrome);
  color: var(--muted);
  font-weight: 600;
}

.convert-table .col-name {
  word-break: break-all;
}

.convert-table .col-status {
  color: var(--muted);
  text-align: right;
  white-space: nowrap;
}

.convert-table .col-status.active {
  color: var(--accent);
}

.convert-table .col-status.ok {
  color: var(--success);
}

.convert-table .col-status.skipped {
  color: var(--muted);
}

.convert-table .col-status.cancelled {
  color: var(--warning);
}

.convert-table .col-status.err {
  color: var(--danger);
  white-space: normal;
  word-break: break-word;
}

.convert-table .col-status .convert-status-check,
.convert-table .col-status .convert-status-check.asset-icon,
.convert-table .col-status .convert-status-check.asset-icon svg {
  display: inline-block;
  width: 16px;
  height: 16px;
  vertical-align: -3px;
}

.convert-bar {
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 12px;
  border-top: 1px solid var(--line);
  background: var(--chrome);
  overflow: hidden;
}

.convert-bar-left {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 16px;
  min-width: 0;
  flex: 1 1 auto;
  overflow: hidden;
}

.convert-bar > button {
  flex: 0 0 auto;
}

.convert-switch {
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

.convert-encrypt {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex: 0 1 auto;
  min-width: 0;
  font-size: 13px;
  color: var(--ink);
  user-select: none;
  white-space: nowrap;
}

/* Beat global input[type="text"] { line-height: 18px } so the bar doesn't grow. */
.convert-encrypt input.convert-encrypt-input {
  width: 100px;
  min-width: 0;
  max-width: 100%;
  box-sizing: border-box;
  height: calc(1.2em + 2 * var(--control-pad-y) + 2px);
  padding-block: 0;
  font-size: inherit;
  line-height: calc(1.2em + 2 * var(--control-pad-y));
  background-color: var(--bg);
}

.app-modal-panel.pdf-password-dialog {
  max-height: min(90vh, 320px);
}

.app-modal-panel.pdf-password-dialog .app-modal-body {
  gap: 12px;
}

.app-modal-panel.pdf-password-dialog .pdf-password-msg {
  margin: 0;
  font-size: 14px;
  line-height: 1.55;
  word-break: break-word;
}

.app-modal-panel.pdf-password-dialog .pdf-password-input {
  width: 100%;
  box-sizing: border-box;
  padding: 8px 10px;
  font-size: 14px;
  line-height: 1.4;
  border-radius: 6px;
  border: 1px solid var(--line);
  background: var(--field);
  color: var(--ink);
}

.app-modal-panel.pdf-password-dialog .pdf-password-input:focus {
  outline: none;
  border-color: color-mix(in srgb, var(--accent) 55%, var(--line));
}

.app-modal-panel.pdf-password-dialog .pdf-password-reveal {
  flex-shrink: 0;
  font-size: 13px;
}

.app-modal-panel.pdf-password-dialog button.primary:not(:disabled) {
  background: var(--accent);
  color: #fff;
  border-color: var(--accent);
}
</style>
