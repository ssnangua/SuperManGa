<script setup lang="ts">
import { computed, ref, useAttrs, useSlots, type StyleValue } from "vue";

import AppIcon from "./AppIcon.vue";

export type AppInputSize = "large" | "default" | "small";

const model = defineModel<string | number>({ default: "" });
const el = ref<HTMLInputElement | null>(null);

const props = withDefaults(
  defineProps<{
    type?: string;
    placeholder?: string;
    disabled?: boolean;
    clearable?: boolean;
    size?: AppInputSize;
    mono?: boolean;
    spellcheck?: boolean | "true" | "false";
  }>(),
  {
    type: "text",
    disabled: false,
    clearable: false,
    size: "default",
    mono: false,
    spellcheck: false,
  },
);

const emit = defineEmits<{
  clear: [];
}>();

defineOptions({ inheritAttrs: false });

const attrs = useAttrs();
const slots = useSlots();

const isGroup = computed(() => Boolean(slots.prepend || slots.append));
const hasAffix = computed(
  () => Boolean(slots.prefix || slots.suffix || props.clearable),
);

const showClear = computed(() => {
  if (!props.clearable || props.disabled) return false;
  const v = model.value;
  return v !== "" && v !== null && v !== undefined;
});

/** When wrapped (group/affix), layout class/style sit on the outer wrapper. */
const inputBind = computed(() => {
  if (!isGroup.value && !hasAffix.value) return attrs;
  const { class: _c, style: _s, ...rest } = attrs;
  return rest;
});

const groupClass = computed(() => {
  if (!isGroup.value) return undefined;
  return attrs.class as string | Record<string, boolean> | Array<unknown> | undefined;
});

const groupStyle = computed(() => {
  if (!isGroup.value) return undefined;
  return attrs.style as StyleValue;
});

const inputClass = computed(() => [
  "app-input",
  props.mono ? "app-input--mono" : "",
  props.size !== "default" ? `app-input--${props.size}` : "",
  hasAffix.value ? "app-input--affix" : "",
]);

const affixClass = computed(() => [
  "app-input-affix",
  props.size !== "default" ? `app-input-affix--${props.size}` : "",
]);

function focus() {
  el.value?.focus();
}

function select() {
  el.value?.select();
}

function onClear() {
  model.value = "";
  emit("clear");
  focus();
}

defineExpose({ focus, select, el });
</script>

<template>
  <div
    v-if="isGroup"
    class="app-input-group"
    :class="groupClass"
    :style="groupStyle"
  >
    <div v-if="$slots.prepend" class="app-input-group__prepend">
      <slot name="prepend" />
    </div>
    <div v-if="hasAffix" :class="affixClass">
      <span v-if="$slots.prefix" class="app-input__prefix">
        <slot name="prefix" />
      </span>
      <input
        ref="el"
        v-model="model"
        :type="type"
        :class="inputClass"
        :placeholder="placeholder"
        :disabled="disabled"
        :spellcheck="spellcheck"
        v-bind="inputBind"
      />
      <span v-if="$slots.suffix || showClear" class="app-input__suffix">
        <button
          v-if="showClear"
          type="button"
          class="app-input__clear"
          tabindex="-1"
          aria-label="clear"
          @click="onClear"
        >
          <AppIcon name="close" size="sm" />
        </button>
        <slot name="suffix" />
      </span>
    </div>
    <input
      v-else
      ref="el"
      v-model="model"
      :type="type"
      :class="inputClass"
      :placeholder="placeholder"
      :disabled="disabled"
      :spellcheck="spellcheck"
      v-bind="inputBind"
    />
    <div v-if="$slots.append" class="app-input-group__append">
      <slot name="append" />
    </div>
  </div>
  <div v-else-if="hasAffix" :class="[affixClass, attrs.class]" :style="(attrs.style as StyleValue)">
    <span v-if="$slots.prefix" class="app-input__prefix">
      <slot name="prefix" />
    </span>
    <input
      ref="el"
      v-model="model"
      :type="type"
      :class="inputClass"
      :placeholder="placeholder"
      :disabled="disabled"
      :spellcheck="spellcheck"
      v-bind="inputBind"
    />
    <span v-if="$slots.suffix || showClear" class="app-input__suffix">
      <button
        v-if="showClear"
        type="button"
        class="app-input__clear"
        tabindex="-1"
        aria-label="clear"
        @click="onClear"
      >
        <AppIcon name="close" size="sm" />
      </button>
      <slot name="suffix" />
    </span>
  </div>
  <input
    v-else
    ref="el"
    v-model="model"
    :type="type"
    :class="inputClass"
    :placeholder="placeholder"
    :disabled="disabled"
    :spellcheck="spellcheck"
    v-bind="attrs"
  />
</template>

<style scoped>
.app-input {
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
  line-height: 18px;
  overflow: hidden;
  transition: var(--transition-fast);
}

.app-input--large {
  padding: calc(var(--control-pad-y) + 2px) 10px;
  font-size: 15px;
}

.app-input--small {
  padding: calc(var(--control-pad-y) - 2px) 6px;
  font-size: 12px;
}

.app-input:focus,
.app-input:focus-visible {
  outline: none;
  border-color: var(--accent);
}

.app-input:disabled {
  opacity: 0.5;
  cursor: default;
}

.app-input--mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  white-space: pre;
}

.app-input[type="number"] {
  appearance: textfield;
}

.app-input[type="password"]::-ms-reveal,
.app-input[type="password"]::-ms-clear,
.app-input[type="password"]::-webkit-credentials-auto-fill-button,
.app-input[type="password"]::-webkit-strong-password-auto-fill-button {
  display: none !important;
  pointer-events: none;
  width: 0;
  height: 0;
  margin: 0;
  padding: 0;
  border: 0;
}

.app-input-affix {
  position: relative;
  display: inline-flex;
  align-items: center;
  width: 100%;
  min-width: 0;
}

.app-input-affix .app-input {
  flex: 1 1 auto;
}

.app-input-affix .app-input--affix {
  padding-left: 28px;
  padding-right: 28px;
}

.app-input-affix:not(:has(.app-input__prefix)) .app-input--affix {
  padding-left: 8px;
}

.app-input-affix:not(:has(.app-input__suffix)) .app-input--affix {
  padding-right: 8px;
}

.app-input__prefix,
.app-input__suffix {
  position: absolute;
  top: 0;
  bottom: 0;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  z-index: 1;
  color: var(--muted);
  pointer-events: none;
}

.app-input__prefix {
  left: 8px;
}

.app-input__suffix {
  right: 6px;
  pointer-events: auto;
}

.app-input__clear {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  margin: 0;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--muted);
  cursor: pointer;
  line-height: 1;
}

.app-input__clear:hover {
  color: var(--ink);
}

.app-input__prefix :deep(.app-icon),
.app-input__prefix :deep(.app-icon svg),
.app-input__suffix :deep(.app-icon),
.app-input__suffix :deep(.app-icon svg),
.app-input__clear :deep(.app-icon),
.app-input__clear :deep(.app-icon svg) {
  width: 14px;
  height: 14px;
}

/* Element-style joined prepend / append */
.app-input-group {
  display: inline-flex;
  align-items: stretch;
  width: 100%;
  min-width: 0;
  vertical-align: middle;
}

.app-input-group .app-input,
.app-input-group .app-input-affix {
  flex: 1 1 auto;
  position: relative;
  z-index: 0;
  min-width: 0;
}

.app-input-group:has(.app-input:focus) .app-input,
.app-input-group:has(.app-input:focus-visible) .app-input {
  z-index: 1;
}

.app-input-group__prepend,
.app-input-group__append {
  flex: 0 0 auto;
  display: inline-flex;
  align-items: stretch;
  position: relative;
  z-index: 0;
}

.app-input-group__prepend :deep(.app-button),
.app-input-group__append :deep(.app-button) {
  box-sizing: border-box;
  min-width: 40px;
  padding: 0;
  height: 100%;
  border-radius: var(--radius);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  line-height: 1;
}

/* Keep SVG filling AppIcon box; do not force a size that fights size="sm". */
.app-input-group__prepend :deep(.app-icon svg),
.app-input-group__append :deep(.app-icon svg) {
  width: 100%;
  height: 100%;
  display: block;
}

/* Join borders: overlap so the shared edge is a single line */
.app-input-group:has(.app-input-group__append) .app-input,
.app-input-group:has(.app-input-group__append) .app-input-affix .app-input {
  margin-right: -1px;
  border-top-right-radius: 0;
  border-bottom-right-radius: 0;
}

.app-input-group:has(.app-input-group__prepend) .app-input,
.app-input-group:has(.app-input-group__prepend) .app-input-affix .app-input {
  margin-left: -1px;
  border-top-left-radius: 0;
  border-bottom-left-radius: 0;
}

.app-input-group__append :deep(.app-button) {
  border-top-left-radius: 0;
  border-bottom-left-radius: 0;
}

.app-input-group__prepend :deep(.app-button) {
  border-top-right-radius: 0;
  border-bottom-right-radius: 0;
}

.app-input-group:has(.app-input:focus) .app-input-group__append :deep(.app-button),
.app-input-group:has(.app-input:focus-visible) .app-input-group__append :deep(.app-button),
.app-input-group:has(.app-input:focus) .app-input-group__append :deep(.app-button:hover),
.app-input-group:has(.app-input:focus-visible) .app-input-group__append :deep(.app-button:hover) {
  border-left-color: transparent;
}

.app-input-group:has(.app-input:focus) .app-input-group__prepend :deep(.app-button),
.app-input-group:has(.app-input:focus-visible) .app-input-group__prepend :deep(.app-button:hover),
.app-input-group:has(.app-input:focus) .app-input-group__prepend :deep(.app-button:hover),
.app-input-group:has(.app-input:focus-visible) .app-input-group__prepend :deep(.app-button:hover) {
  border-right-color: transparent;
}
</style>
