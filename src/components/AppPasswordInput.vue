<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { nextTick, ref, watch } from "vue";

import AppButton from "./AppButton.vue";
import AppIcon from "./AppIcon.vue";
import AppInput from "./AppInput.vue";

const model = defineModel<string>({ default: "" });

const props = withDefaults(
  defineProps<{
    placeholder?: string;
    autocomplete?: string;
    ariaLabel?: string;
    disabled?: boolean;
    spellcheck?: boolean;
    /** When set, remember reveal state in localStorage under this key. */
    persistKey?: string;
  }>(),
  {
    autocomplete: "off",
    spellcheck: false,
  },
);

const emit = defineEmits<{
  change: [event: Event];
  keydown: [event: KeyboardEvent];
}>();

const { t } = useI18n();
const inputRef = ref<{ focus: () => void; select: () => void; el: HTMLInputElement | null } | null>(
  null,
);
const revealed = ref(false);

function readPersist(): boolean | null {
  if (!props.persistKey) return null;
  try {
    const raw = localStorage.getItem(props.persistKey);
    if (raw === null) return null;
    return raw === "1";
  } catch {
    return null;
  }
}

function setRevealed(value: boolean) {
  revealed.value = value;
}

watch(
  () => props.persistKey,
  () => {
    const saved = readPersist();
    if (saved != null) revealed.value = saved;
  },
  { immediate: true },
);

watch(revealed, (value) => {
  if (!props.persistKey) return;
  try {
    localStorage.setItem(props.persistKey, value ? "1" : "0");
  } catch {
    // ignore
  }
});

function focus() {
  inputRef.value?.focus();
}

function select() {
  inputRef.value?.select();
}

async function focusSelect() {
  await nextTick();
  focus();
  select();
}

defineExpose({
  focus,
  select,
  focusSelect,
  setRevealed,
  get inputEl() {
    return inputRef.value?.el ?? null;
  },
});
</script>

<template>
  <AppInput
    ref="inputRef"
    v-model="model"
    :type="revealed ? 'text' : 'password'"
    :placeholder="placeholder"
    :autocomplete="autocomplete"
    :spellcheck="spellcheck"
    :disabled="disabled"
    :aria-label="ariaLabel || placeholder"
    @change="emit('change', $event)"
    @keydown="emit('keydown', $event)"
  >
    <template #append>
      <AppButton
        plain
        :disabled="disabled"
        :title="revealed ? t('hidePassword') : t('showPassword')"
        :aria-label="revealed ? t('hidePassword') : t('showPassword')"
        @click="revealed = !revealed"
      >
        <AppIcon :name="revealed ? 'eyeOpen' : 'eyeClose'" />
      </AppButton>
    </template>
  </AppInput>
</template>
