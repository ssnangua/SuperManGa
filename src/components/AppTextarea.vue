<script setup lang="ts">
import { computed, ref, useAttrs } from "vue";

const model = defineModel<string>({ default: "" });
const el = ref<HTMLTextAreaElement | null>(null);

export type AppTextareaSize = "large" | "default" | "small";

const props = withDefaults(
  defineProps<{
    rows?: number;
    placeholder?: string;
    disabled?: boolean;
    size?: AppTextareaSize;
    mono?: boolean;
    pre?: boolean;
    resize?: "none" | "vertical" | "horizontal" | "both";
    spellcheck?: boolean | "true" | "false";
  }>(),
  {
    rows: 4,
    disabled: false,
    size: "default",
    mono: false,
    pre: false,
    resize: "none",
    spellcheck: false,
  },
);

defineOptions({ inheritAttrs: false });

const attrs = useAttrs();

const rootClass = computed(() => [
  "app-textarea",
  props.size !== "default" ? `app-textarea--${props.size}` : "",
  props.mono ? "app-textarea--mono" : "",
  props.pre ? "app-textarea--pre" : "",
]);

function focus() {
  el.value?.focus();
}

defineExpose({ focus, el });
</script>

<template>
  <textarea
    ref="el"
    v-model="model"
    class="app-textarea"
    :class="rootClass"
    :rows="rows"
    :placeholder="placeholder"
    :disabled="disabled"
    :spellcheck="spellcheck"
    :style="{ resize }"
    v-bind="attrs"
  />
</template>

<style scoped>
.app-textarea {
  box-sizing: border-box;
  margin: 0;
  width: 100%;
  min-width: 0;
  background: var(--field);
  color: var(--ink);
  border: 1px solid var(--line);
  border-radius: var(--radius);
  padding: var(--control-pad-y) 8px;
  font-size: 14px;
  line-height: 1.4;
  transition: var(--transition-fast);
  resize: none;
}

.app-textarea:focus,
.app-textarea:focus-visible {
  outline: none;
  border-color: var(--accent);
}

.app-textarea:disabled {
  opacity: 0.5;
  cursor: default;
}

.app-textarea--large {
  padding: calc(var(--control-pad-y) + 2px) 10px;
  font-size: 15px;
}

.app-textarea--small {
  padding: calc(var(--control-pad-y) - 2px) 6px;
  font-size: 12px;
}

.app-textarea--mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}

.app-textarea--pre {
  white-space: pre;
}
</style>
