<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import {
  assetDownloadPercentFor,
  assetJobKey,
  isAssetDownloading,
} from "../lib/assetDownload";
import {
  OCR_ASSET_CATALOG,
  installOcrAsset,
  listOcrAssets,
  type OcrAssetInfo,
} from "../lib/ocr/assets";
import { OCR_ENGINES, type OcrEngineId } from "../lib/ocr/engines";
import { ocrLangTagLabelKey } from "../lib/ocr/langTags";
import { neuralRuntimeStatus, type NeuralRuntimeStatus } from "../lib/render/assets";
import { notifyError, notifySuccess } from "../lib/appToast";
import { hideAppTip, showAppTip } from "../lib/appTip";
import { downloadNetworkConfig, ocrAssetsOpen, refreshTranslationPrereqs } from "../reader";
import AppButton from "./AppButton.vue";
import AppLangTags, { type AppLangTag } from "./AppLangTags.vue";
import AppModal from "./AppModal.vue";
import AppIcon from "./AppIcon.vue";
const { t } = useI18n();

const rows = ref<OcrAssetInfo[]>([]);
const runtimeStatus = ref<NeuralRuntimeStatus>({
  ready: false,
  outdated: false,
  version: null,
  libraryPath: null,
  bytes: 0,
  approxBytes: 83_000_000,
  flavor: "cpu",
  recommendedFlavor: "cpu",
  accelerator: "none",
  recommendedAccelerator: "none",
  cudaCapable: false,
  gpu: false,
});

function ocrJob(id: string) {
  return assetJobKey("ocr", id);
}

function isOcrBusy(id: string) {
  return isAssetDownloading(ocrJob(id));
}

function ocrProgress(id: string) {
  return assetDownloadPercentFor(ocrJob(id));
}

const runtimeReady = computed(() => runtimeStatus.value.ready);
const ocrRows = computed(() => rows.value.filter((row) => row.kind === "ocr"));

async function refreshRuntime() {
  runtimeStatus.value = await neuralRuntimeStatus();
}

async function refresh() {
  rows.value = await listOcrAssets();
}

function meta(id: string) {
  return OCR_ASSET_CATALOG.find((item) => item.id === id);
}

function engineForAsset(id: string) {
  const item = meta(id);
  const engineId = item?.engines[0] as OcrEngineId | undefined;
  if (!engineId) return null;
  return OCR_ENGINES.find((e) => e.id === engineId) ?? null;
}

function descriptionFor(id: string): string {
  const item = meta(id);
  return item ? t(item.descriptionKey) : "";
}

function langTagsFor(id: string): AppLangTag[] {
  const engine = engineForAsset(id);
  if (!engine) return [];
  return engine.tagLangs.map((code) => ({
    id: code,
    label: t(ocrLangTagLabelKey(code)),
  }));
}

function formatBytes(value: number) {
  if (value <= 0) return "—";
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`;
  return `${(value / (1024 * 1024)).toFixed(0)} MB`;
}

function installSizeText(row: OcrAssetInfo) {
  const item = meta(row.id);
  const approx = row.approxBytes || item?.approxBytes || 0;
  // Outdated / not installed: show zip size from manifest (fallback: catalog estimate).
  if (row.outdated || !row.installed || row.bytes <= 0) return formatBytes(approx);
  return formatBytes(row.bytes);
}

function assetButtonLabel(row: OcrAssetInfo) {
  if (row.outdated) return t("assetUpdate");
  if (row.installed) return t("assetInstalled");
  return t("assetInstall");
}

function assetActionDisabled(row: OcrAssetInfo) {
  if (isOcrBusy(row.id)) return true;
  if (row.installed && !row.outdated) return true;
  if (!runtimeReady.value) return true;
  return false;
}

function assetInstallTip(row: OcrAssetInfo) {
  if (row.installed && !row.outdated) return "";
  if (!runtimeReady.value) return t("initRuntimeFirst");
  return "";
}

function showInstallTip(event: PointerEvent, row: OcrAssetInfo) {
  const text = assetInstallTip(row);
  const target = event.currentTarget;
  if (!text || !(target instanceof HTMLElement)) {
    hideAppTip();
    return;
  }
  const rect = target.getBoundingClientRect();
  showAppTip({
    text,
    x: rect.left + rect.width / 2,
    y: rect.top,
    placement: "above",
    gap: 8,
  });
}

async function install(id: string) {
  const row = rows.value.find((item) => item.id === id);
  if (!runtimeReady.value) return;
  if (row?.installed && !row.outdated) return;
  const alreadyBusy = isOcrBusy(id);
  const updating = !!row?.outdated;
  try {
    await installOcrAsset(id, downloadNetworkConfig());
    await refresh();
    if (alreadyBusy) return;
    void refreshTranslationPrereqs();
    notifySuccess(updating ? t("assetUpdated") : t("assetInstalled"));
  } catch (error) {
    if (!alreadyBusy) notifyError(String(error));
  }
}

watch(ocrAssetsOpen, (open) => {
  if (open) {
    void refreshRuntime();
    void refresh();
  } else {
    hideAppTip();
  }
});

onMounted(() => {
  if (ocrAssetsOpen.value) {
    void refreshRuntime();
    void refresh();
  }
});

onUnmounted(() => {
  hideAppTip();
});
</script>

<template>
  <AppModal
    v-model="ocrAssetsOpen"
    :title="t('ocrAssetsTitle')"
    max-width="640px"
    panel-class="settings-dialog assets-dialog"
  >
    <div class="app-tab-pane assets-pane">
      <p class="settings-hint assets-top-hint">{{ t("ocrAssetsHint") }}</p>

      <div v-for="row in ocrRows" :key="row.id" class="settings-body asset-block">
        <div class="asset-row">
          <h3 class="settings-section-title">
            {{ meta(row.id) ? t(meta(row.id)!.nameKey) : row.id }}
          </h3>
          <div class="asset-actions">
            <div class="action-with-size">
              <span class="size-hint muted">{{ installSizeText(row) }}</span>
              <span
                class="asset-action-btn-wrap"
                @pointerenter="showInstallTip($event, row)"
                @pointerleave="hideAppTip"
              >
                <AppButton :disabled="assetActionDisabled(row)" @click="install(row.id)">
                  <span v-if="isOcrBusy(row.id)" class="busy-label">
                    <AppIcon name="loadingDotsRotate" />
                    <template v-if="ocrProgress(row.id) != null">{{ ocrProgress(row.id) }}%</template>
                    <template v-else>{{
                      row.outdated ? t("assetUpdating") : t("assetInstalling")
                    }}</template>
                  </span>
                  <span v-else-if="row.outdated" class="btn-with-icon">
                    <AppIcon name="download" />{{ t("assetUpdate") }}
                  </span>
                  <span v-else-if="!row.installed" class="btn-with-icon">
                    <AppIcon name="download" />{{ t("assetInstall") }}
                  </span>
                  <span v-else>{{ assetButtonLabel(row) }}</span>
                </AppButton>
              </span>
            </div>
          </div>
        </div>
        <p class="settings-hint">{{ descriptionFor(row.id) }}</p>
        <AppLangTags
          v-if="langTagsFor(row.id).length"
          class="asset-lang-tags"
          :tags="langTagsFor(row.id)"
        />
      </div>
    </div>
  </AppModal>
</template>

<style scoped>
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

.asset-copy {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}

.asset-copy p {
  margin: 0;
  color: var(--muted);
  font-size: 12px;
  line-height: 1.4;
}

.asset-copy .muted {
  color: var(--muted);
  font-size: 12px;
}

.assets-pane {
  gap: 12px;
  /* Keep cards clear of the scrollbar. */
  padding-right: 10px;
}

.assets-top-hint {
  margin: 0;
  padding: 0 2px;
}

.asset-block {
  gap: 8px;
}

.asset-block .asset-row {
  align-items: center;
}

.asset-block .settings-section-title {
  flex: 1 1 auto;
  min-width: 0;
}

.asset-block .settings-hint {
  margin: 0;
}

.asset-block .asset-lang-tags {
  margin-top: 0;
  width: 100%;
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

.busy-label :deep(.app-icon),
.busy-label :deep(.app-icon svg) {
  width: 22px;
  height: 14px;
}

.btn-with-icon {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.btn-with-icon :deep(.app-icon),
.btn-with-icon :deep(.app-icon svg) {
  width: 14px;
  height: 14px;
}
</style>
<style>
.app-modal-panel.assets-dialog .app-modal-body {
  gap: 0;
  padding-right: 4px;
}
</style>
