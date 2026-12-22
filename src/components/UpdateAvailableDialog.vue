<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { computed } from "vue";

import {
  dismissUpdateUi,
  quitAndInstallUpdate,
  startUpdateDownload,
  updateUi,
} from "../lib/updateCheck";
import AppModal from "./AppModal.vue";
import AppLoadingDots from "./AppLoadingDots.vue";
import AppButton from "./AppButton.vue";

const { t } = useI18n();

const checkingOpen = computed({
  get: () => updateUi.phase === "checking",
  set: (value) => {
    if (!value && updateUi.phase === "checking") dismissUpdateUi();
  },
});

const availableOpen = computed({
  get: () => updateUi.phase === "available",
  set: (value) => {
    if (!value && updateUi.phase === "available") dismissUpdateUi();
  },
});

const downloadingOpen = computed({
  get: () => updateUi.phase === "downloading",
  set: () => {
    /* Download cannot be dismissed mid-request. */
  },
});

const readyOpen = computed({
  get: () => updateUi.phase === "ready",
  set: (value) => {
    if (!value && updateUi.phase === "ready") dismissUpdateUi();
  },
});

const infoOpen = computed({
  get: () => updateUi.phase === "info",
  set: (value) => {
    if (!value && updateUi.phase === "info") dismissUpdateUi();
  },
});

const useReleasePage = computed(() => !updateUi.inAppUpdate);

function formatFileSize(size: number) {
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024)
    return `${(size / 1024).toFixed(1).replace(/\.0$/, "")} KB`;
  if (size < 1024 * 1024 * 1024) {
    return `${(size / (1024 * 1024)).toFixed(1).replace(/\.0$/, "")} MB`;
  }
  return `${(size / (1024 * 1024 * 1024)).toFixed(1).replace(/\.0$/, "")} GB`;
}
</script>

<template>
  <!-- Manual check: show immediately; cannot dismiss mid-request. -->
  <AppModal
    v-model="checkingOpen"
    :title="t('checkForUpdates')"
    :mask-closable="false"
    :close-on-esc="false"
    :show-close-button="false"
    :body-scroll="false"
    max-width="400px"
    panel-class="update-checking-dialog"
  >
    <p class="update-checking-text">
      <span>{{ t("updateChecking") }}</span>
      <AppLoadingDots />
    </p>
  </AppModal>

  <AppModal
    v-model="availableOpen"
    :title="t('updateAvailableTitle')"
    :mask-closable="true"
    :body-scroll="false"
    max-width="420px"
    panel-class="update-available-dialog"
  >
    <p class="update-available-text">
      <template v-if="updateUi.inAppUpdate">
        {{ t("updateAvailablePrefix") }}{{ updateUi.latestVersion
        }}{{ t("updateAvailableAskSuffix") }}
      </template>
      <template v-else-if="updateUi.windowsPortable">
        {{ t("updateAvailablePrefix") }}{{ updateUi.latestVersion
        }}{{ t("updatePortableSuffix") }}
      </template>
      <template v-else>
        {{ t("updateAvailablePrefix") }}{{ updateUi.latestVersion
        }}{{ t("updateAvailableSuffix") }}
      </template>
    </p>
    <template #footer>
      <div class="app-modal-actions end">
        <AppButton plain @click="dismissUpdateUi">{{ t("later") }}</AppButton>
        <AppButton type="primary" @click="void startUpdateDownload()">
          {{ useReleasePage ? t("updateOpenDownloadPage") : t("updateDownload") }}
        </AppButton>
      </div>
    </template>
  </AppModal>

  <AppModal
    v-model="downloadingOpen"
    :title="t('updateDownloadingTitle')"
    :mask-closable="false"
    :close-on-esc="false"
    :show-close-button="false"
    :body-scroll="false"
    max-width="400px"
    panel-class="update-downloading-dialog"
  >
    <div class="update-download-progress-wrap">
      <progress
        class="update-download-progress-bar"
        :value="updateUi.downloadPercent"
        max="100"
      />
      <p class="update-available-text update-download-progress-meta">
        <span class="update-download-percent">{{ updateUi.downloadPercent }}%</span>
        <template v-if="updateUi.downloadTotal > 0">
          {{ formatFileSize(updateUi.downloadTransferred) }} /
          {{ formatFileSize(updateUi.downloadTotal) }}
        </template>
        <template v-else-if="updateUi.downloadTransferred > 0">
          {{ t("updateDownloadedLabel") }}
          {{ formatFileSize(updateUi.downloadTransferred) }}
        </template>
      </p>
      <p class="update-download-hint">{{ t("updateDownloadHint") }}</p>
    </div>
  </AppModal>

  <AppModal
    v-model="readyOpen"
    :title="t('updateReadyTitle')"
    :mask-closable="true"
    :body-scroll="false"
    max-width="420px"
    panel-class="update-ready-dialog"
  >
    <p class="update-available-text">
      {{ t("updateReadyPrefix") }}{{ updateUi.latestVersion
      }}{{ t("updateReadySuffix") }}
    </p>
    <template #footer>
      <div class="app-modal-actions end">
        <AppButton plain @click="dismissUpdateUi">{{ t("later") }}</AppButton>
        <AppButton type="primary" @click="void quitAndInstallUpdate()">
          {{ t("updateQuitAndInstall") }}
        </AppButton>
      </div>
    </template>
  </AppModal>

  <AppModal
    v-model="infoOpen"
    :title="updateUi.infoTitle"
    :mask-closable="true"
    :body-scroll="false"
    max-width="400px"
    panel-class="update-info-dialog"
  >
    <p class="update-info-message">{{ updateUi.infoMessage }}</p>
    <details v-if="updateUi.infoDetail" class="update-info-detail">
      <summary>{{ t("errorDetails") }}</summary>
      <pre>{{ updateUi.infoDetail }}</pre>
    </details>
    <template #footer>
      <div class="app-modal-actions end">
        <AppButton type="primary" @click="dismissUpdateUi">{{ t("ok") }}</AppButton>
      </div>
    </template>
  </AppModal>
</template>

<style scoped>
.update-checking-text {
  margin: 0;
  display: inline-flex;
  align-items: baseline;
  gap: 1px;
  font-size: 14px;
  line-height: 1.5;
}

.update-available-text,
.update-info-message {
  margin: 0;
  font-size: 13px;
  line-height: 1.5;
}

.update-info-detail {
  font-size: 12px;
  color: var(--muted);
}

.update-info-detail summary {
  cursor: pointer;
  user-select: none;
  color: var(--muted);
}

.update-info-detail summary:hover {
  color: var(--ink);
}

.update-info-detail pre {
  margin: 8px 0 0;
  padding: 8px 10px;
  border-radius: var(--radius);
  background: var(--field);
  border: 1px solid var(--line);
  color: var(--ink);
  font-size: 12px;
  line-height: 1.45;
  white-space: pre-wrap;
  word-break: break-word;
  max-height: 160px;
  overflow: auto;
  user-select: text;
}

.update-download-progress-wrap {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.update-download-progress-bar {
  width: 100%;
  height: 8px;
  border-radius: 4px;
  overflow: hidden;
  border: 1px solid var(--line);
  background: var(--field);
}

.update-download-progress-bar::-webkit-progress-bar {
  background: transparent;
}

.update-download-progress-bar::-webkit-progress-value {
  background: var(--accent);
  border-radius: 3px;
}

.update-download-progress-bar::-moz-progress-bar {
  background: var(--accent);
}

.update-download-progress-meta {
  font-variant-numeric: tabular-nums;
}

.update-download-percent {
  color: var(--accent);
  margin-right: 0.35em;
}

.update-download-hint {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--muted);
}
</style>
