<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { computed } from "vue";

import { relaunchApp, runtimeRestartOpen } from "../reader";
import AppModal from "./AppModal.vue";
import AppButton from "./AppButton.vue";

const { t } = useI18n();
const open = computed({
  get: () => runtimeRestartOpen.value,
  set: (value) => {
    if (!value) runtimeRestartOpen.value = false;
  },
});

function later() {
  runtimeRestartOpen.value = false;
}

async function restart() {
  await relaunchApp();
}
</script>

<template>
  <AppModal
    v-model="open"
    :title="t('prompt')"
    :mask-closable="false"
    :close-on-esc="false"
    :show-close-button="false"
    :body-scroll="false"
    max-width="400px"
    panel-class="restart-required-dialog"
  >
    <p class="restart-required-msg">{{ t("neuralRuntimeUpdatedRestart") }}</p>
    <template #footer>
      <div class="app-modal-actions end">
        <AppButton plain @click="later">{{ t("later") }}</AppButton>
        <AppButton type="primary" @click="restart">{{ t("restartApp") }}</AppButton>
      </div>
    </template>
  </AppModal>
</template>

<style scoped>
.restart-required-msg {
  margin: 0;
  font-size: 14px;
  line-height: 1.5;
}
</style>

<style>
.app-modal-panel.restart-required-dialog .app-modal-body {
  gap: 0;
}

.app-modal-backdrop.restart-required-dialog {
  z-index: 10001;
}
</style>
