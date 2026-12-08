<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { computed, onMounted, watch } from "vue";
import SwitchToggle from "./SwitchToggle.vue";

import { listImageAssets } from "../lib/render/assets";
import {
  neuralAssetsOpen,
  setRenderProfile,
  settings,
} from "../reader";
import {
  NEURAL_TARGET_SIZE_DEFAULT,
  NEURAL_TARGET_SIZE_MAX,
  NEURAL_TARGET_SIZE_MIN,
  clampNeuralTargetSize,
  neuralBatchPaused,
} from "../lib/render/neural";
import { isNeuralProfile, neuralAssetId } from "../lib/render/profile";
import AppButton from "./AppButton.vue";
import AppInput from "./AppInput.vue";
import RuntimeSettingsBlock from "./RuntimeSettingsBlock.vue";

const { t } = useI18n();
const props = defineProps<{ active: boolean }>();

async function ensureNeuralProfileInstalled() {
  if (!isNeuralProfile(settings.renderProfile)) return;
  const id = neuralAssetId(settings.renderProfile);
  const rows = await listImageAssets();
  if (!rows.some((row) => row.id === id && row.installed)) {
    setRenderProfile("bicubic");
  }
}

function onTargetSizeBlur() {
  settings.neuralTargetSize = clampNeuralTargetSize(settings.neuralTargetSize);
}

const bookPreUpscale = computed({
  get: () => !neuralBatchPaused.value,
  set: (on) => {
    neuralBatchPaused.value = !on;
  },
});

watch(
  () => props.active,
  (active) => {
    if (active) void ensureNeuralProfileInstalled();
  },
);

watch(neuralAssetsOpen, (open) => {
  if (!open && props.active) void ensureNeuralProfileInstalled();
});

onMounted(() => {
  if (props.active) void ensureNeuralProfileInstalled();
});
</script>

<template>
  <div class="app-tab-pane neural-settings-panel" role="tabpanel">
    <div class="settings-body neural-settings">
      <RuntimeSettingsBlock :active="props.active" />
    </div>

    <div class="settings-body neural-settings neural-models">
      <div class="asset-row">
        <h3 class="settings-section-title">{{ t("neuralSectionModels") }}</h3>
        <div class="asset-actions">
          <AppButton @click="neuralAssetsOpen = true">
            {{ t("neuralModelsManage") }}
          </AppButton>
        </div>
      </div>
    </div>

    <div class="settings-body neural-settings">
      <h3 class="settings-section-title">{{ t("neuralSectionBehavior") }}</h3>
      <div class="form-row">
        <span>{{ t("neuralTargetSize") }}</span>
        <AppInput
          v-model.number="settings.neuralTargetSize"
          class="neural-target-size-input"
          type="number"
          :min="NEURAL_TARGET_SIZE_MIN"
          :max="NEURAL_TARGET_SIZE_MAX"
          :step="64"
          :placeholder="String(NEURAL_TARGET_SIZE_DEFAULT)"
          :title="t('neuralTargetSizeHint')"
          @keydown.enter.prevent="onTargetSizeBlur"
          @blur="onTargetSizeBlur"
        />
      </div>
      <p class="settings-hint neural-target-hint">{{ t("neuralTargetSizeHint") }}</p>

      <div class="form-row">
        <span>{{ t("neuralBookPreUpscale") }}</span>
        <SwitchToggle
          v-model="bookPreUpscale"
          class="neural-switch"
          :aria-label="t('neuralBookPreUpscale')"
        />
      </div>
      <p class="settings-hint neural-target-hint">{{ t("neuralBookPreUpscaleHint") }}</p>

      <div class="form-row">
        <span>{{ t("neuralShimmer") }}</span>
        <SwitchToggle
          v-model="settings.neuralShimmer"
          class="neural-switch"
          :aria-label="t('neuralShimmer')"
        />
      </div>
      <p class="settings-hint neural-target-hint">{{ t("neuralShimmerHint") }}</p>
    </div>
  </div>
</template>
