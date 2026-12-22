<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { computed, nextTick, onBeforeUnmount, ref, watch } from "vue";
import { confirm, open } from "@tauri-apps/plugin-dialog";
import { type MessageKey } from "../i18n";
import { notifyError, notifyInfo, notifySuccess } from "../lib/appToast";
import {
  clearComicCache,
  clearCoverCache,
  clearOcrCache,
  comicCacheStatus,
  coverCacheStatus,
  getCacheDir,
  getDefaultDataDir,
  migrateCacheDir,
  ocrCacheStatus,
  setCacheDir,
} from "../lib/cacheDir";
import { sameFsPath } from "../lib/fsPath";
import {
  clearNeuralResults,
  fetchDataManifest,
  neuralResultsStatus,
} from "../lib/render/assets";
import { clearNeuralUpscaleCache } from "../lib/render/neural";
import { checkForUpdates, updateUi } from "../lib/updateCheck";
import {
  ASSOC_GROUPS,
  applyFileAssociations,
  closeComic,
  comic,
  downloadNetworkConfig,
  globalBusy,
  globalBusyText,
  inTauri,
  refreshShellIntegration,
  reloadPasswordBookFromDisk,
  savePasswordBookList,
  setContextMenuEnabled,
  settings,
  settingsActiveTab,
  settingsOpen,
  type SettingsTabId,
} from "../reader";
import AppCheckbox from "./AppCheckbox.vue";
import AppModal from "./AppModal.vue";
import AppHexColorInput from "./AppHexColorInput.vue";
import AppIcon from "./AppIcon.vue";
import NeuralSettingsPanel from "./NeuralSettingsPanel.vue";
import PasswordBookDialog from "./PasswordBookDialog.vue";
import ProxySettingsPanel from "./ProxySettingsPanel.vue";
import AppRadioGroup from "./AppRadioGroup.vue";
import AppSwitch from "./AppSwitch.vue";
import TranslationSettingsPanel from "./TranslationSettingsPanel.vue";
import AppButton from "./AppButton.vue";
import AppInput from "./AppInput.vue";
const { t } = useI18n();

const passwordBookOpen = ref(false);

async function loadPasswordBookForDialog() {
  return reloadPasswordBookFromDisk();
}

async function savePasswordBookForDialog(book: string[]) {
  await savePasswordBookList(book);
}

const shellSupported = ref(false);
const assocBusy = ref(false);
const assocSelected = ref<string[]>([]);
const cacheDirDraft = ref("");
const tabScroller = ref<HTMLElement | null>(null);
const settingsHasYScroll = ref(false);
let tabScrollerObserver: ResizeObserver | null = null;
const manifestBusy = ref(false);
const comicCacheBytes = ref(0);
const coverCacheBytes = ref(0);
const upscaledCacheBytes = ref(0);
const ocrCacheBytes = ref(0);

function formatBytes(value: number) {
  if (value <= 0) return "";
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`;
  if (value < 1024 * 1024 * 1024) return `${(value / (1024 * 1024)).toFixed(1)} MB`;
  return `${(value / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

function syncSettingsScrollPad() {
  const el = tabScroller.value;
  settingsHasYScroll.value = !!el && el.scrollHeight > el.clientHeight + 1;
}

function bindTabScrollerObserver(open: boolean) {
  tabScrollerObserver?.disconnect();
  tabScrollerObserver = null;
  if (!open) {
    settingsHasYScroll.value = false;
    return;
  }
  void nextTick(() => {
    const el = tabScroller.value;
    if (!el) {
      settingsHasYScroll.value = false;
      return;
    }
    tabScrollerObserver = new ResizeObserver(() => syncSettingsScrollPad());
    tabScrollerObserver.observe(el);
    for (const child of el.children) {
      if (child instanceof HTMLElement) tabScrollerObserver.observe(child);
    }
    syncSettingsScrollPad();
  });
}

function resetTabScroll() {
  void nextTick(() => {
    if (tabScroller.value) tabScroller.value.scrollTop = 0;
    syncSettingsScrollPad();
  });
}

const settingsTabs = computed(() => {
  const tabs: { id: SettingsTabId; label: string }[] = [
    { id: "general", label: t("settingsTabGeneral") },
    { id: "reading", label: t("settingsTabReading") },
    { id: "neural", label: t("settingsTabNeural") },
    { id: "translate", label: t("settingsTabTranslate") },
    { id: "proxy", label: t("settingsTabProxy") },
  ];
  if (shellSupported.value) {
    tabs.push({ id: "system", label: t("settingsTabSystem") });
  }
  return tabs;
});

const contextMenuOn = computed({
  get: () => settings.contextMenu,
  set: (value: boolean) => {
    void toggleContextMenu(value);
  },
});

const scrollTrackOptions = computed(() => [
  { id: "off", label: t("scrollTrackOff") },
  { id: "page", label: t("scrollTrackPage") },
  { id: "jump", label: t("scrollTrackJump") },
]);

const playScrollModeOptions = computed(() => [
  { id: "smooth", label: t("playScrollSmooth") },
  { id: "interval", label: t("playScrollInterval") },
]);

const playIntervalStepModeOptions = computed(() => [
  { id: "screen", label: t("playStepScreen") },
  { id: "custom", label: t("playStepCustom") },
]);

const playIntervalModel = computed({
  get: () =>
    settings.playScrollMode === "interval" ? settings.playIntervalMs : settings.playSmoothInterval,
  set: (value: number) => {
    if (settings.playScrollMode === "interval") settings.playIntervalMs = value;
    else settings.playSmoothInterval = value;
  },
});

const spreadAlignOptions = computed(() => [
  { id: "top", label: t("spreadAlignTop") },
  { id: "center", label: t("spreadAlignCenter") },
  { id: "bottom", label: t("spreadAlignBottom") },
]);

async function refreshCacheDir() {
  if (!inTauri()) return;
  try {
    const resolved = await getCacheDir();
    settings.cacheDir = resolved;
    cacheDirDraft.value = resolved;
  } catch {
    cacheDirDraft.value = settings.cacheDir || "";
  }
}

async function refreshDataCacheSizes() {
  if (!inTauri()) {
    comicCacheBytes.value = 0;
    coverCacheBytes.value = 0;
    upscaledCacheBytes.value = 0;
    ocrCacheBytes.value = 0;
    return;
  }
  const [comicStatus, coverStatus, upscaledStatus, ocrStatus] = await Promise.all([
    comicCacheStatus().catch(() => ({ bytes: 0 })),
    coverCacheStatus().catch(() => ({ bytes: 0 })),
    neuralResultsStatus().catch(() => ({ bytes: 0 })),
    ocrCacheStatus().catch(() => ({ bytes: 0 })),
  ]);
  comicCacheBytes.value = comicStatus.bytes;
  coverCacheBytes.value = coverStatus.bytes;
  upscaledCacheBytes.value = upscaledStatus.bytes;
  ocrCacheBytes.value = ocrStatus.bytes;
}

async function confirmClearCache(messageKey: MessageKey): Promise<boolean> {
  const message = t(messageKey);
  if (!inTauri()) return window.confirm(message);
  return confirm(message, {
    title: t("prompt"),
    kind: "warning",
    okLabel: t("ok"),
    cancelLabel: t("cancel"),
  });
}

async function onClearComicCache() {
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  if (!(await confirmClearCache("comicCacheConfirm"))) return;
  try {
    if (comic.value) await closeComic();
    await clearComicCache();
    await refreshDataCacheSizes();
    notifySuccess(t("comicCacheCleared"));
  } catch (error) {
    notifyError(String(error));
  }
}

async function onClearCoverCache() {
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  if (!(await confirmClearCache("coverCacheConfirm"))) return;
  try {
    await clearCoverCache();
    await refreshDataCacheSizes();
    notifySuccess(t("coverCacheCleared"));
  } catch (error) {
    notifyError(String(error));
  }
}

async function onClearUpscaledCache() {
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  if (!(await confirmClearCache("upscaledImageCacheConfirm"))) return;
  try {
    await clearNeuralResults();
    clearNeuralUpscaleCache();
    await refreshDataCacheSizes();
    notifySuccess(t("upscaledImageCacheCleared"));
  } catch (error) {
    notifyError(String(error));
  }
}

async function onClearOcrCache() {
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  if (!(await confirmClearCache("ocrCacheConfirm"))) return;
  try {
    await clearOcrCache();
    await refreshDataCacheSizes();
    notifySuccess(t("ocrCacheCleared"));
  } catch (error) {
    notifyError(String(error));
  }
}

async function onFetchDataManifest() {
  if (manifestBusy.value) return;
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  manifestBusy.value = true;
  try {
    const result = await fetchDataManifest(downloadNetworkConfig());
    if (result?.updated) notifySuccess(t("fetchDataManifestDone"));
    else notifyInfo(t("fetchDataManifestUnchanged"));
  } catch (error) {
    notifyError(String(error));
  } finally {
    manifestBusy.value = false;
  }
}

async function pickCacheDir() {
  if (!inTauri()) {
    notifyError(t("desktopOnly"));
    return;
  }
  const selected = await open({ directory: true, multiple: false });
  if (typeof selected === "string") {
    cacheDirDraft.value = selected;
    await applyCacheDir(selected);
  }
}

async function applyCacheDir(next: string) {
  const trimmed = next.trim();
  const from = settings.cacheDir || (await getCacheDir());
  const defaultDir = await getDefaultDataDir();
  // Empty input restores the launch default (Windows portable / OS app data).
  const target = trimmed || defaultDir;
  if (sameFsPath(target, from)) {
    cacheDirDraft.value = from;
    return;
  }
  globalBusy.value = true;
  globalBusyText.value = t("assetBusy");
  try {
    const resolved = await migrateCacheDir(from, target);
    // Pin only when different from default; equal path clears the locator.
    const finalPath = await setCacheDir(sameFsPath(resolved, defaultDir) ? "" : resolved);
    settings.cacheDir = finalPath;
    cacheDirDraft.value = finalPath;
    await refreshDataCacheSizes();
    notifySuccess(t("cacheMoved"));
  } catch (error) {
    notifyError(String(error));
    cacheDirDraft.value = settings.cacheDir || from;
  } finally {
    globalBusy.value = false;
    globalBusyText.value = "";
  }
}

async function onCacheBlur() {
  await applyCacheDir(cacheDirDraft.value);
}

async function resetCacheDir() {
  const defaultDir = await getDefaultDataDir();
  cacheDirDraft.value = defaultDir;
  await applyCacheDir(defaultDir);
}

watch(settingsOpen, async (open) => {
  bindTabScrollerObserver(open);
  if (!open) return;
  resetTabScroll();
  if (!inTauri()) {
    shellSupported.value = false;
    if (settingsActiveTab.value === "system") settingsActiveTab.value = "general";
    return;
  }
  void refreshCacheDir();
  void refreshDataCacheSizes();
  try {
    const shell = await refreshShellIntegration();
    shellSupported.value = shell.supported;
    settings.contextMenu = shell.contextMenu;
    settings.fileAssociations = shell.associations;
    assocSelected.value = [...shell.associations];
  } catch {
    shellSupported.value = false;
  }
  if (settingsActiveTab.value === "system" && !shellSupported.value) {
    settingsActiveTab.value = "general";
  }
});

watch(settingsActiveTab, (tab) => {
  resetTabScroll();
  // Tab pane swap changes scroll height; re-observe the new pane root.
  if (settingsOpen.value) bindTabScrollerObserver(true);
  if (settingsOpen.value && tab === "general") void refreshDataCacheSizes();
});

onBeforeUnmount(() => {
  tabScrollerObserver?.disconnect();
  tabScrollerObserver = null;
});

function groupChecked(exts: readonly string[]) {
  return exts.every((ext) => assocSelected.value.includes(ext));
}

function groupSome(exts: readonly string[]) {
  const n = exts.filter((ext) => assocSelected.value.includes(ext)).length;
  return n > 0 && n < exts.length;
}

function toggleExt(ext: string, on: boolean) {
  if (on) {
    if (!assocSelected.value.includes(ext)) assocSelected.value = [...assocSelected.value, ext];
    return;
  }
  assocSelected.value = assocSelected.value.filter((item) => item !== ext);
}

function toggleGroup(exts: readonly string[]) {
  if (groupChecked(exts)) {
    assocSelected.value = assocSelected.value.filter((item) => !exts.includes(item));
    return;
  }
  assocSelected.value = [...new Set([...assocSelected.value, ...exts])];
}

function suggestAssoc() {
  assocSelected.value = [...ASSOC_GROUPS[0]!.exts];
}

function selectAllAssoc() {
  assocSelected.value = ASSOC_GROUPS.flatMap((group) => [...group.exts]);
}

function deselectAllAssoc() {
  assocSelected.value = [];
}

async function toggleContextMenu(enabled: boolean) {
  try {
    await setContextMenuEnabled(enabled);
  } catch (e) {
    notifyError(e instanceof Error ? e.message : String(e));
  }
}

async function applyAssociations() {
  if (!inTauri() || assocBusy.value) return;
  assocBusy.value = true;
  try {
    await applyFileAssociations(assocSelected.value);
    notifySuccess(t("fileAssocApplied"));
  } catch (e) {
    notifyError(e instanceof Error ? e.message : String(e));
  } finally {
    assocBusy.value = false;
  }
}
</script>

<template>
  <AppModal
    v-model="settingsOpen"
    :title="t('settingsTitle')"
    max-width="640px"
    panel-class="settings-dialog settings-dialog-main"
    :body-scroll="false"
    :mask-closable="false"
  >
    <div class="settings-layout">
      <div class="app-tabs" role="tablist">
        <button
          v-for="tab in settingsTabs"
          :key="tab.id"
          class="app-tab"
          type="button"
          role="tab"
          :class="{ on: settingsActiveTab === tab.id }"
          :aria-selected="settingsActiveTab === tab.id"
          @click="settingsActiveTab = tab.id"
        >
          {{ tab.label }}
        </button>
      </div>

      <div
        ref="tabScroller"
        class="app-tab-scroller"
        :class="{ 'has-y-scroll': settingsHasYScroll }"
      >
        <div v-if="settingsActiveTab === 'general'" class="app-tab-pane" role="tabpanel">
          <div class="settings-body">
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("autoLoadHistory") }}</span>
                <AppSwitch v-model="settings.autoLoadHistory" />
              </div>
              <p class="settings-hint">{{ t("autoLoadHistoryHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("syncCurrentFile") }}</span>
                <AppSwitch v-model="settings.syncCurrentFile" />
              </div>
              <p class="settings-hint">{{ t("syncCurrentFileHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("historyCount") }}</span>
                <AppInput
                  v-model.number="settings.historyCount"
                  type="number"
                  min="0"
                 />
              </div>
              <p class="settings-hint">{{ t("historyCountHint") }}</p>
            </div>
          </div>
          <div class="settings-body">
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("readSubfolder") }}</span>
                <AppSwitch v-model="settings.readSubfolder" />
              </div>
              <p class="settings-hint">{{ t("readSubfolderHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("pdfRasterize") }}</span>
                <AppSwitch v-model="settings.pdfRasterize" />
              </div>
              <p class="settings-hint settings-hint-preline">{{ t("pdfRasterizeHint") }}</p>
            </div>
          </div>
          <div class="settings-body">
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("passwordBookEnabled") }}</span>
                <div class="settings-row-controls">
                  <AppButton
                    v-if="settings.passwordBookEnabled"
                    plain
                    @click="passwordBookOpen = true"
                  >
                    {{ t("passwordBookManage") }}
                  </AppButton>
                  <AppSwitch v-model="settings.passwordBookEnabled" />
                </div>
              </div>
              <p class="settings-hint">{{ t("passwordBookEnabledHint") }}</p>
            </div>
          </div>
          <div class="settings-body">
            <div class="form-row form-row-label-wide">
              <span>{{ t("cacheDir") }}</span>
              <div class="cache-dir-controls">
                <AppInput
                  v-model="cacheDirDraft"
                  type="text"
                  @keydown.enter.prevent="onCacheBlur"
                  @blur="onCacheBlur"
                >
                  <template #append>
                    <AppButton
                      plain
                      :title="t('chooseDirectory')"
                      @click="pickCacheDir"
                    >
                      <AppIcon name="folderOpen" />
                    </AppButton>
                  </template>
                </AppInput>
                <AppButton
                  plain
                  class="cache-dir-reset"
                  @click="resetCacheDir"
                >
                  {{ t("cacheDirReset") }}
                </AppButton>
              </div>
            </div>
            <div class="form-row form-row-label-wide">
              <span>{{ t("comicCache") }}</span>
              <div class="action-with-size">
                <span v-if="comicCacheBytes > 0" class="size-hint muted">{{ formatBytes(comicCacheBytes) }}</span>
                <AppButton
                  plain
                  type="warning"
                  type-on-hover
                  :disabled="comicCacheBytes <= 0"
                  @click="onClearComicCache"
                >
                  {{ t("clearCache") }}
                </AppButton>
              </div>
            </div>
            <p class="settings-hint">{{ t("comicCacheHint") }}</p>
            <div class="form-row form-row-label-wide">
              <span>{{ t("coverCache") }}</span>
              <div class="action-with-size">
                <span v-if="coverCacheBytes > 0" class="size-hint muted">{{ formatBytes(coverCacheBytes) }}</span>
                <AppButton
                  plain
                  type="warning"
                  type-on-hover
                  :disabled="coverCacheBytes <= 0"
                  @click="onClearCoverCache"
                >
                  {{ t("clearCache") }}
                </AppButton>
              </div>
            </div>
            <div class="form-row form-row-label-wide">
              <span>{{ t("upscaledImageCache") }}</span>
              <div class="action-with-size">
                <span v-if="upscaledCacheBytes > 0" class="size-hint muted">{{ formatBytes(upscaledCacheBytes) }}</span>
                <AppButton
                  plain
                  type="warning"
                  type-on-hover
                  :disabled="upscaledCacheBytes <= 0"
                  @click="onClearUpscaledCache"
                >
                  {{ t("clearCache") }}
                </AppButton>
              </div>
            </div>
            <div class="form-row form-row-label-wide">
              <span>{{ t("ocrCache") }}</span>
              <div class="action-with-size">
                <span v-if="ocrCacheBytes > 0" class="size-hint muted">{{ formatBytes(ocrCacheBytes) }}</span>
                <AppButton
                  plain
                  type="warning"
                  type-on-hover
                  :disabled="ocrCacheBytes <= 0"
                  @click="onClearOcrCache"
                >
                  {{ t("clearCache") }}
                </AppButton>
              </div>
            </div>
          </div>
          <div class="settings-body">
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("fetchDataManifestOnStartup") }}</span>
                <div class="settings-row-controls">
                  <AppButton
                    v-if="!settings.fetchDataManifestOnStartup"
                    :disabled="manifestBusy"
                    @click="onFetchDataManifest"
                  >
                    <span v-if="manifestBusy" class="busy-label">
                      <AppIcon name="loadingDotsRotate" />
                      {{ t("fetchDataManifest") }}
                    </span>
                    <template v-else>{{ t("fetchDataManifest") }}</template>
                  </AppButton>
                  <AppSwitch v-model="settings.fetchDataManifestOnStartup" />
                </div>
              </div>
              <p class="settings-hint">{{ t("fetchDataManifestOnStartupHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("checkUpdateOnStartup") }}</span>
                <div class="settings-row-controls">
                  <AppButton
                    v-if="!settings.checkUpdateOnStartup"
                    :disabled="updateUi.phase === 'checking' || updateUi.phase === 'downloading'"
                    @click="void checkForUpdates()"
                  >
                    <span v-if="updateUi.phase === 'checking'" class="busy-label">
                      <AppIcon name="loadingDotsRotate" />
                      {{ t("checkForUpdates") }}
                    </span>
                    <template v-else>{{ t("checkForUpdates") }}</template>
                  </AppButton>
                  <AppSwitch v-model="settings.checkUpdateOnStartup" />
                </div>
              </div>
            </div>
          </div>
        </div>

        <div v-else-if="settingsActiveTab === 'reading'" class="app-tab-pane" role="tabpanel">
          <div class="settings-body">
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("backgroundColor") }}</span>
                <AppHexColorInput v-model="settings.backgroundColor" />
              </div>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("stagePadX") }}</span>
                <AppInput
                  v-model.number="settings.stagePadX"
                  type="number"
                  min="0"
                  max="400"
                 />
              </div>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("stagePadY") }}</span>
                <AppInput
                  v-model.number="settings.stagePadY"
                  type="number"
                  min="0"
                  max="400"
                 />
              </div>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("spreadGap") }}</span>
                <AppInput
                  v-model.number="settings.spreadGap"
                  type="number"
                  min="0"
                  max="200"
                 />
              </div>
              <p class="settings-hint">{{ t("spreadGapHint") }}</p>
            </div>
          </div>

          <div class="settings-body">
            <h3 class="settings-section-title">{{ t("settingsBlockScroll") }}</h3>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("showScrollbar") }}</span>
                <AppSwitch v-model="settings.showScrollbar" />
              </div>
              <p class="settings-hint">{{ t("showScrollbarHint") }}</p>
            </div>
            <div v-if="settings.showScrollbar" class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("scrollTrack") }}</span>
                <AppRadioGroup
                  v-model="settings.scrollTrack"
                  :options="scrollTrackOptions"
                  :aria-label="t('scrollTrack')"
                />
              </div>
              <p class="settings-hint">{{ t("scrollTrackHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("smoothScroll") }}</span>
                <AppSwitch v-model="settings.smoothScroll" />
              </div>
              <p class="settings-hint">{{ t("smoothScrollHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("scrollDelta") }}</span>
                <AppInput
                  v-model.number="settings.scrollDelta"
                  type="number"
                  min="1"
                  max="400"
                 />
              </div>
              <p class="settings-hint">{{ t("scrollDeltaHint") }}</p>
            </div>
          </div>

          <div class="settings-body">
            <h3 class="settings-section-title">
              <AppIcon name="play" />
              {{ t("settingsBlockPlay") }}
            </h3>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("playScrollMode") }}</span>
                <AppRadioGroup
                  v-model="settings.playScrollMode"
                  :options="playScrollModeOptions"
                  :aria-label="t('playScrollMode')"
                />
              </div>
              <p class="settings-hint">{{ t("playScrollModeHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("playStep") }}</span>
                <AppInput
                  v-if="settings.playScrollMode === 'smooth'"
                  v-model.number="settings.playSmoothStep"
                  type="number"
                  min="1"
                  max="400"
                 />
                <div v-else class="play-step-controls">
                  <span class="play-step-slot">
                    <AppInput
                      v-if="settings.playIntervalStepMode === 'custom'"
                      v-model.number="settings.playIntervalStep"
                      type="number"
                      min="1"
                      max="2000"
                     />
                  </span>
                  <AppRadioGroup
                    v-model="settings.playIntervalStepMode"
                    :options="playIntervalStepModeOptions"
                    :aria-label="t('playStep')"
                  />
                </div>
              </div>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("playInterval") }}</span>
                <AppInput
                  v-model.number="playIntervalModel"
                  type="number"
                  min="1"
                  :max="settings.playScrollMode === 'interval' ? 10000 : 1000"
                 />
              </div>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("playAfterScrollPage") }}</span>
                <AppInput
                  v-model.number="settings.playAfterScrollPageMs"
                  type="number"
                  min="0"
                  max="60000"
                 />
              </div>
              <p class="settings-hint">{{ t("playAfterScrollPageHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("playNoScrollPage") }}</span>
                <AppInput
                  v-model.number="settings.playNoScrollPageMs"
                  type="number"
                  min="1"
                  max="60000"
                 />
              </div>
              <p class="settings-hint">{{ t("playNoScrollPageHint") }}</p>
            </div>
          </div>

          <div class="settings-body">
            <h3 class="settings-section-title">
              <AppIcon name="modeDouble" />
              {{ t("settingsBlockSpread") }}
            </h3>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("spreadEqualHeight") }}</span>
                <AppSwitch v-model="settings.spreadEqualHeight" />
              </div>
              <p class="settings-hint">{{ t("spreadEqualHeightHint") }}</p>
            </div>
            <div v-if="!settings.spreadEqualHeight" class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("spreadAlign") }}</span>
                <AppRadioGroup
                  v-model="settings.spreadAlign"
                  :options="spreadAlignOptions"
                  :aria-label="t('spreadAlign')"
                />
              </div>
              <p class="settings-hint">{{ t("spreadAlignHint") }}</p>
            </div>
          </div>

          <div class="settings-body">
            <h3 class="settings-section-title">
              <AppIcon name="minimalist" />
              {{ t("settingsBlockMinimalist") }}
            </h3>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("showSeek") }}</span>
                <AppSwitch v-model="settings.minimalistShowSeek" />
              </div>
              <p class="settings-hint">{{ t("showSeekHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("showPageNum") }}</span>
                <AppSwitch v-model="settings.minimalistShowPage" />
              </div>
              <p class="settings-hint">{{ t("showPageHint") }}</p>
            </div>
          </div>

          <div class="settings-body">
            <h3 class="settings-section-title">
              <AppIcon name="full" />
              {{ t("settingsBlockFullscreen") }}
            </h3>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("showSeek") }}</span>
                <AppSwitch v-model="settings.fullscreenShowSeek" />
              </div>
              <p class="settings-hint">{{ t("showSeekHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("showPageNum") }}</span>
                <AppSwitch v-model="settings.fullscreenShowPage" />
              </div>
              <p class="settings-hint">{{ t("showPageHint") }}</p>
            </div>
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("showClock") }}</span>
                <AppSwitch v-model="settings.fullscreenShowTime" />
              </div>
              <p class="settings-hint">{{ t("showClockHint") }}</p>
            </div>
          </div>
        </div>

        <NeuralSettingsPanel
          v-else-if="settingsActiveTab === 'neural'"
          :active="settingsOpen && settingsActiveTab === 'neural'"
        />
        <TranslationSettingsPanel v-else-if="settingsActiveTab === 'translate'" />
        <ProxySettingsPanel
          v-else-if="settingsActiveTab === 'proxy'"
          :active="settingsOpen && settingsActiveTab === 'proxy'"
        />

        <div
          v-else-if="settingsActiveTab === 'system' && shellSupported"
          class="app-tab-pane"
          role="tabpanel"
        >
          <div class="settings-body">
            <div class="settings-row">
              <div class="settings-row-main">
                <span class="settings-label">{{ t("contextMenuAdd") }}</span>
                <AppSwitch v-model="contextMenuOn" />
              </div>
              <p class="settings-hint">{{ t("contextMenuHint") }}</p>
            </div>
          </div>
          <div class="settings-body">
            <h3 class="settings-section-title">{{ t("fileAssociations") }}</h3>
            <p class="settings-hint">{{ t("fileAssocHint") }}</p>
            <div class="assoc-groups">
              <div v-for="group in ASSOC_GROUPS" :key="group.id" class="assoc-group">
                <AppCheckbox
                  :model-value="groupChecked(group.exts)"
                  :indeterminate="groupSome(group.exts)"
                  :label="t(group.labelKey as MessageKey)"
                  @update:model-value="toggleGroup(group.exts)"
                />
                <div class="assoc-group-exts">
                  <AppCheckbox
                    v-for="ext in group.exts"
                    :key="ext"
                    :model-value="assocSelected.includes(ext)"
                    :label="`.${ext}`"
                    @update:model-value="toggleExt(ext, $event)"
                  />
                </div>
              </div>
            </div>
            <div class="assoc-actions">
              <AppButton @click="suggestAssoc">{{ t("assocSuggest") }}</AppButton>
              <AppButton @click="selectAllAssoc">{{ t("selectAll") }}</AppButton>
              <AppButton @click="deselectAllAssoc">{{ t("deselectAll") }}</AppButton>
              <AppButton
                type="primary"
                :disabled="assocBusy"
                @click="applyAssociations"
              >
                {{ t("apply") }}
              </AppButton>
            </div>
          </div>
        </div>
      </div>
    </div>
  </AppModal>

  <PasswordBookDialog
    v-model="passwordBookOpen"
    :load-book="loadPasswordBookForDialog"
    :save-book="savePasswordBookForDialog"
  />
</template>

<style>
/* Unscoped on purpose: shared settings layout (.settings-body, .form-row, titles/hints)
   is reused by NeuralSettingsPanel / RuntimeSettingsBlock / asset dialogs. */
.app-modal-panel.settings-dialog,
.app-modal-panel.shortcuts-dialog,
.app-modal-panel.assets-dialog,
.app-modal-panel.shortcut-record-dialog {
  max-height: calc(100% - 32px);
}

.app-modal-backdrop .app-modal-panel.settings-dialog {
  background: var(--surface);
}

.app-modal-backdrop .app-modal-panel.settings-dialog-main {
  height: min(640px, calc(100vh - 48px));
  max-height: min(640px, calc(100vh - 48px));
}

.app-modal-panel.settings-dialog .app-modal-body {
  gap: 0;
}

.settings-layout {
  display: flex;
  flex-direction: column;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
}

.app-tabs {
  display: flex;
  flex: none;
  align-items: stretch;
  gap: 4px;
  min-width: 0;
  border-bottom: 1px solid var(--line);
}

button.app-tab {
  box-sizing: border-box;
  border: none;
  border-bottom: 2px solid transparent;
  border-radius: 0;
  background: transparent;
  color: var(--chrome-ink);
  font-size: 14px;
  font-weight: 400;
  padding: 8px 12px;
  line-height: 1.2;
  white-space: nowrap;
}

button.app-tab:hover:not(:disabled) {
  color: var(--chrome-active);
  background: transparent;
  border-color: transparent;
  border-bottom-color: transparent;
}

button.app-tab.on:not(:disabled) {
  color: var(--accent);
  font-weight: 600;
  background: transparent;
  border-color: transparent;
  border-bottom-color: var(--accent);
}

.app-tab-scroller {
  flex: 1 1 auto;
  min-height: 0;
  overflow-x: hidden;
  overflow-y: auto;
  padding: 16px 0 0;
  display: flex;
  flex-direction: column;
}

.app-tab-scroller.has-y-scroll {
  padding-right: 12px;
}

.app-tab-pane {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.settings-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 16px;
  background: var(--bg);
  border-radius: 8px;
}

.settings-section-title {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  color: var(--ink);
}

.settings-section-title .app-icon,
.settings-section-title .app-icon svg {
  width: 16px;
  height: 16px;
}

.settings-row {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.settings-row-main {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: nowrap;
  gap: 16px;
  min-width: 0;
}

.settings-label {
  font-size: 14px;
  color: var(--ink);
  flex: 1 1 0;
  min-width: 0;
}

.settings-row-main > :last-child {
  flex: 0 0 auto;
  margin-left: auto;
}

.settings-row-controls {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  flex: 0 0 auto;
  margin-left: auto;
}

.app-modal-panel.settings-dialog .settings-row-controls > button {
  width: auto;
  white-space: nowrap;
}

.app-modal-panel.settings-dialog .settings-row-controls .busy-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.app-modal-panel.settings-dialog
  .settings-row-main
  > :is(input[type="text"], input[type="password"], select, .app-select) {
  width: 140px;
}

.app-modal-panel.settings-dialog .settings-row-main > input[type="number"],
.app-modal-panel.settings-dialog .settings-row-main > .app-input[type="number"] {
  width: 80px;
}

/* Proxy tab: remaining-width fields. */
.app-modal-panel.settings-dialog .proxy-settings-panel .proxy-text-input {
  flex: 1 1 65%;
  width: auto;
  min-width: 0;
  max-width: 100%;
}

.app-modal-panel.settings-dialog .proxy-settings-panel .proxy-stretch-input {
  flex: 1 1 auto;
  width: auto;
  min-width: 0;
  max-width: 100%;
}

.app-modal-panel.settings-dialog .proxy-settings-panel .proxy-text-input--port {
  width: 120px;
  max-width: 100%;
  flex: 0 0 120px;
}

.app-modal-panel.settings-dialog .proxy-settings-panel .proxy-field {
  flex: 1 1 65%;
  min-width: 0;
  max-width: 100%;
}

.app-modal-panel.settings-dialog .proxy-settings-panel .proxy-select {
  width: 100%;
}

.app-modal-panel .form-row .app-select,
.app-modal-panel .form-row .settings-controls-row {
  width: 100%;
  min-width: 0;
  box-sizing: border-box;
  justify-self: stretch;
}

.settings-controls-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.settings-controls-row .app-select,
.settings-controls-row .app-suggest-input {
  flex: 1 1 auto;
  min-width: 0;
}

.settings-controls-row > button {
  flex: 0 0 auto;
  white-space: nowrap;
}

.app-modal-panel.settings-dialog .proxy-settings-panel .proxy-test-suggest {
  flex: 1 1 auto;
  min-width: 0;
  width: auto;
  max-width: none;
}

.play-step-controls {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  flex: none;
}

.play-step-slot {
  display: flex;
  width: 80px;
  flex: none;
}

.play-step-slot > input[type="number"],
.play-step-slot > .app-input[type="number"] {
  width: 80px;
}

.settings-hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--muted);
}

.settings-error {
  margin: 0;
  color: var(--danger);
  font-size: 12px;
}

.assoc-groups {
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.assoc-group-exts {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 16px;
  padding: 8px 0 0 22px;
}

.assoc-actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 8px;
}

.app-modal-panel.settings-dialog .assoc-actions button {
  font-size: 14px;
  padding: 6px 14px;
  background: var(--field);
}

.neural-settings,
.settings-form {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.neural-models {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

/* Shared by NeuralSettingsPanel / RuntimeSettingsBlock / Proxy head rows. */
.asset-row {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  justify-content: space-between;
  padding: 0;
  border-top: none;
}

.asset-row .settings-section-title {
  flex: 1 1 auto;
  min-width: 0;
}

.runtime-settings-row,
.neural-models .asset-row {
  align-items: center;
}

.neural-models .asset-row:last-child {
  padding-bottom: 0;
}

.asset-actions {
  display: flex;
  flex-direction: column;
  gap: 6px;
  flex: 0 0 auto;
}

.busy-label {
  display: inline-flex;
  align-items: flex-end;
  justify-content: center;
  gap: 6px;
}

.busy-label .app-icon,
.busy-label .app-icon svg {
  width: 22px;
  height: 14px;
}

/* Beat `.app-modal-panel label { display:flex; space-between }` + fixed 180px inputs */
.app-modal-panel .form-row {
  display: grid;
  grid-template-columns: 7.5rem minmax(0, 1fr);
  gap: 12px;
  align-items: center;
  justify-content: stretch;
  font-size: 14px;
}

.app-modal-panel .form-row.form-row-label-wide {
  grid-template-columns: 11rem minmax(0, 1fr);
}

.app-modal-panel .form-row > span:first-child {
  color: var(--ink);
  line-height: 1.35;
  white-space: nowrap;
  text-align: left;
}

.app-modal-panel
  .form-row:not(.check)
  :is(
    input[type="text"],
    input[type="number"],
    input[type="password"],
    input[type="url"],
    select
  ) {
  width: 100%;
  max-width: none;
  min-width: 0;
  box-sizing: border-box;
}

.app-modal-panel .form-row .cache-dir-controls,
.app-modal-panel .form-row .proxy-test-row,
.app-modal-panel .form-row .password-row,
.app-modal-panel .form-row .neural-hf-mirror-input,
.app-modal-panel .form-row .app-suggest-input,
.app-modal-panel .form-row .app-input-group {
  width: 100%;
  min-width: 0;
  box-sizing: border-box;
  justify-self: stretch;
}

.cache-dir-controls {
  display: flex;
  align-items: stretch;
  gap: 8px;
  min-width: 0;
}

.cache-dir-controls > .app-input-group {
  flex: 1 1 auto;
  min-width: 0;
}

.cache-dir-reset {
  flex: 0 0 auto;
  align-self: stretch;
  white-space: nowrap;
}

.app-modal-panel .form-row > button,
.app-modal-panel .form-row > .action-with-size,
.app-modal-panel .form-row > .app-switch {
  width: auto;
  min-width: 0;
  justify-self: end;
  box-sizing: border-box;
}

.action-with-size {
  display: inline-flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  min-width: 0;
}

.action-with-size .size-hint {
  flex: none;
  font-size: 12px;
  white-space: nowrap;
}

.asset-action-btn-wrap {
  display: inline-flex;
  max-width: 100%;
}

.asset-actions .action-with-size {
  width: 100%;
}

.app-modal-panel .form-row input[type="checkbox"] {
  justify-self: start;
  width: auto;
}

.app-modal-panel .form-row .port-input {
  max-width: 7rem;
  justify-self: start;
  width: 100%;
}

.app-modal-panel .form-row input.neural-target-size-input[type="number"],
.app-modal-panel .form-row .neural-target-size-input.app-input {
  width: 80px;
  max-width: 100%;
  justify-self: end;
}

.app-modal-panel .form-row .neural-hf-mirror-input .app-suggest-input-field {
  width: 100%;
}

.proxy-test-row {
  display: flex;
  gap: 8px;
  align-items: stretch;
  min-width: 0;
}

.proxy-test-row input {
  flex: 1 1 auto;
  min-width: 0;
}

.proxy-test-row button {
  flex: 0 0 auto;
  white-space: nowrap;
}

.password-row {
  display: flex;
  align-items: stretch;
  gap: 8px;
  min-width: 0;
  width: 100%;
}

.password-row-input {
  flex: 1 1 auto;
  min-width: 0;
}

.password-row .icon-only,
.proxy-test-row .connection-test-btn {
  flex: 0 0 auto;
}

.icon-only {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 6px;
  min-width: 36px;
}

.icon-only .app-icon,
.icon-only .app-icon svg {
  width: 16px;
  height: 16px;
}

.connection-test-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.connection-test-btn .app-icon,
.connection-test-btn .app-icon svg {
  width: 16px;
  height: 16px;
}

.connection-test-btn .app-icon.spinning,
.connection-test-btn .spinning.app-icon {
  animation: connection-test-spin 0.65s linear infinite;
}

@keyframes connection-test-spin {
  to {
    transform: rotate(360deg);
  }
}

.form-row-test {
  align-items: start;
}

.form-row-test > span:first-child {
  padding-top: 8px;
}

.app-modal-panel .runtime-form-row > button {
  justify-self: end;
  width: auto;
  white-space: nowrap;
}

.settings-sep {
  border: none;
  border-top: 1px solid var(--line);
  margin: 4px 0;
}

.settings-block {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.settings-block-title {
  font-size: 13px;
  color: var(--ink);
}

.settings-hint {
  font-size: 12px;
  color: var(--muted);
  line-height: 1.4;
}

.settings-hint-preline {
  white-space: pre-line;
}

.settings-hint-warning {
  color: var(--warning);
}

/* Sit hint under its control/title (8px), same as .settings-row gap; body gap keeps 16px to next. */
.settings-body > .form-row + .settings-hint,
.settings-body > .settings-section-title + .settings-hint,
.settings-body > .asset-row + .settings-hint {
  margin-top: -8px;
  margin-bottom: 0;
}

.assoc-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 6px 10px;
}

.assoc-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
</style>
