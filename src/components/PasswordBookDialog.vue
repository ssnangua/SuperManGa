<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { computed, nextTick, ref, watch } from "vue";
import { confirm } from "@tauri-apps/plugin-dialog";

import {
  parsePasswordBookLines,
  prependPassword,
  removePasswordAt,
} from "../lib/passwordBook";
import AppButton from "./AppButton.vue";
import AppModal from "./AppModal.vue";
import AppTag from "./AppTag.vue";
import AppTextarea from "./AppTextarea.vue";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const props = defineProps<{
  modelValue: boolean;
  loadBook: () => Promise<string[]>;
  saveBook: (book: string[]) => Promise<void>;
}>();

const emit = defineEmits<{
  "update:modelValue": [value: boolean];
}>();

const { t } = useI18n();

const open = computed({
  get: () => props.modelValue,
  set: (value: boolean) => emit("update:modelValue", value),
});

const entries = ref<string[]>([]);
const loading = ref(false);
const addOpen = ref(false);
const addText = ref("");
const addInput = ref<{ focus: () => void } | null>(null);

async function refresh() {
  loading.value = true;
  try {
    entries.value = await props.loadBook();
  } finally {
    loading.value = false;
  }
}

watch(
  () => props.modelValue,
  async (isOpen) => {
    if (!isOpen) {
      addOpen.value = false;
      return;
    }
    await refresh();
  },
);

watch(addOpen, async (isOpen) => {
  if (!isOpen) return;
  addText.value = "";
  await nextTick();
  addInput.value?.focus();
});

async function persist(next: string[]) {
  entries.value = next;
  await props.saveBook(next);
}

async function removeAt(index: number) {
  await persist(removePasswordAt(entries.value, index));
}

async function clearAll() {
  if (!entries.value.length) return;
  const message = t("passwordBookClearConfirm");
  const ok = inTauri()
    ? await confirm(message, {
        title: t("passwordBookClear"),
        kind: "warning",
      })
    : window.confirm(message);
  if (!ok) return;
  await persist([]);
}

async function submitAdd() {
  const lines = parsePasswordBookLines(addText.value);
  if (!lines.length) {
    addOpen.value = false;
    return;
  }
  let next = entries.value.slice();
  for (let i = lines.length - 1; i >= 0; i -= 1) {
    next = prependPassword(next, lines[i]!);
  }
  await persist(next);
  addOpen.value = false;
}
</script>

<template>
  <AppModal
    v-model="open"
    :title="t('passwordBookTitle')"
    max-width="520px"
    panel-class="password-book-dialog"
  >
    <div class="password-book-body">
      <p v-if="!entries.length" class="password-book-empty">{{ t("passwordBookEmpty") }}</p>
      <ul v-else class="password-book-list">
        <li v-for="(entry, index) in entries" :key="`${index}:${entry}`">
          <AppTag
            :title="entry"
            mono
            closable
            :close-label="t('close')"
            @close="removeAt(index)"
          >
            {{ entry }}
          </AppTag>
        </li>
      </ul>
    </div>
    <template #footer>
      <div class="app-modal-actions">
        <div class="app-modal-actions-start">
          <AppButton
            type="primary"
            icon="add"
            :disabled="loading"
            @click="addOpen = true"
          >
            {{ t("passwordBookAdd") }}
          </AppButton>
          <AppButton
            link
            type="danger"
            type-on-hover
            :underline="false"
            icon="clear"
            :disabled="loading || !entries.length"
            @click="clearAll"
          >
            {{ t("passwordBookClear") }}
          </AppButton>
        </div>
      </div>
    </template>
  </AppModal>

  <AppModal
    v-model="addOpen"
    :title="t('passwordBookAddTitle')"
    :mask-closable="false"
    max-width="440px"
    panel-class="password-book-add-dialog"
  >
    <AppTextarea
      ref="addInput"
      v-model="addText"
      :rows="6"
      mono
      pre
      :placeholder="t('passwordBookAddPlaceholder')"
      :spellcheck="false"
      style="min-height: 140px"
    />
    <template #footer>
      <div class="app-modal-actions">
        <div class="app-modal-actions-end">
          <AppButton plain @click="addOpen = false">{{ t("cancel") }}</AppButton>
          <AppButton type="primary" @click="submitAdd">{{ t("ok") }}</AppButton>
        </div>
      </div>
    </template>
  </AppModal>
</template>

<style scoped>
.password-book-body {
  min-height: 32px;
  display: flex;
  flex-direction: column;
}

.password-book-empty {
  margin: 0;
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 13px;
  color: var(--muted);
  text-align: center;
}

.password-book-list {
  list-style: none;
  margin: 0;
  padding: 0;
  flex: 1;
  display: flex;
  flex-wrap: wrap;
  align-content: flex-start;
  gap: 8px;
  max-height: min(50vh, 360px);
  overflow: auto;
}
</style>
