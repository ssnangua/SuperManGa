<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { computed, nextTick, ref, watch } from "vue";

import {
  filePasswordPrompt,
  resolveFilePasswordPrompt,
  settings,
} from "../reader";
import AppButton from "./AppButton.vue";
import AppModal from "./AppModal.vue";
import AppPasswordInput from "./AppPasswordInput.vue";
import AppSwitch from "./AppSwitch.vue";

const { t } = useI18n();
const SHOW_PASSWORD_KEY = "supermanga.filePromptShowPassword";

const open = computed({
  get: () => filePasswordPrompt.value != null,
  set: (value) => {
    if (!value) resolveFilePasswordPrompt(null);
  },
});

const password = ref("");
const addToPasswordBook = ref(false);
const passwordInput = ref<InstanceType<typeof AppPasswordInput> | null>(null);

const placeholder = computed(() =>
  filePasswordPrompt.value?.wrong ? t("filePasswordWrong") : t("filePasswordPlaceholder"),
);

watch(open, async (isOpen) => {
  if (!isOpen) return;
  password.value = "";
  addToPasswordBook.value = false;
  await nextTick();
  passwordInput.value?.setRevealed(true);
  passwordInput.value?.focusSelect();
});

function submit() {
  resolveFilePasswordPrompt({
    password: password.value,
    addToPasswordBook: settings.passwordBookEnabled && addToPasswordBook.value,
  });
}

function cancel() {
  resolveFilePasswordPrompt(null);
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Enter") {
    event.preventDefault();
    submit();
  }
}
</script>

<template>
  <AppModal
    v-model="open"
    :title="t('filePasswordTitle')"
    :mask-closable="false"
    :close-on-esc="true"
    :body-scroll="false"
    max-width="440px"
    panel-class="file-password-dialog"
  >
    <AppPasswordInput
      ref="passwordInput"
      v-model="password"
      :placeholder="placeholder"
      :persist-key="SHOW_PASSWORD_KEY"
      @keydown="onKeydown"
    />
    <template #footer>
      <div class="app-modal-actions">
        <label v-if="settings.passwordBookEnabled" class="file-password-add-book">
          <AppSwitch v-model="addToPasswordBook" size="sm" :aria-label="t('passwordBookAddOnOpen')" />
          <span>{{ t("passwordBookAddOnOpen") }}</span>
        </label>
        <div class="app-modal-actions-end">
          <AppButton plain @click="cancel">{{ t("cancel") }}</AppButton>
          <AppButton type="primary" @click="submit">{{ t("ok") }}</AppButton>
        </div>
      </div>
    </template>
  </AppModal>
</template>

<style scoped>
.file-password-add-book {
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

<style>
/* Targets AppModal panel chrome (not this SFC's root). */
.app-modal-panel.file-password-dialog {
  max-height: min(90vh, 320px);
}

.app-modal-panel.file-password-dialog .app-modal-body {
  gap: 12px;
}
</style>
