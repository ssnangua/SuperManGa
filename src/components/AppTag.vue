<script setup lang="ts">
import { computed, useSlots } from "vue";

import AppIcon from "./AppIcon.vue";

export type AppTagType = "default" | "primary" | "success" | "warning" | "danger" | "info";
export type AppTagSize = "large" | "default" | "small";

const props = withDefaults(
  defineProps<{
    /** Optional text; prefer default slot (Element-like). */
    label?: string;
    title?: string;
    type?: AppTagType;
    size?: AppTagSize;
    closable?: boolean;
    mono?: boolean;
    closeLabel?: string;
  }>(),
  {
    label: "",
    type: "default",
    size: "default",
    closable: false,
    mono: false,
    closeLabel: "close",
  },
);

const emit = defineEmits<{
  close: [];
}>();

const slots = useSlots();

const text = computed(() => {
  if (slots.default) return "";
  return props.label;
});

const tip = computed(() => props.title || props.label || undefined);

const rootClass = computed(() => [
  "app-tag",
  props.type !== "default" ? `app-tag--${props.type}` : "",
  props.size !== "default" ? `app-tag--${props.size}` : "",
  props.mono ? "app-tag--mono" : "",
]);
</script>

<template>
  <span :class="rootClass">
    <span class="app-tag-text" :title="tip">
      <slot>{{ text }}</slot>
    </span>
    <button
      v-if="closable"
      type="button"
      class="app-tag-close"
      :aria-label="closeLabel"
      @click="emit('close')"
    >
      <AppIcon name="close" size="sm" />
    </button>
  </span>
</template>

<style scoped>
.app-tag {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  max-width: 100%;
  padding: var(--control-pad-y) var(--control-pad-x);
  padding-right: 4px;
  border-radius: var(--radius);
  border: 1px solid var(--line);
  background: var(--field);
  color: var(--ink);
  font-size: 13px;
  line-height: 1.3;
}

.app-tag--large {
  font-size: 14px;
  padding: calc(var(--control-pad-y) + 1px) calc(var(--control-pad-x) + 2px);
  padding-right: 4px;
}

.app-tag--small {
  font-size: 12px;
  padding: calc(var(--control-pad-y) - 2px) calc(var(--control-pad-x) - 2px);
  padding-right: 2px;
}

.app-tag--primary {
  color: var(--accent);
  border-color: color-mix(in srgb, var(--accent) 45%, var(--line));
  background: color-mix(in srgb, var(--accent) 12%, var(--field));
}

.app-tag--success {
  color: var(--success);
  border-color: color-mix(in srgb, var(--success) 45%, var(--line));
  background: color-mix(in srgb, var(--success) 12%, var(--field));
}

.app-tag--warning {
  color: var(--warning);
  border-color: color-mix(in srgb, var(--warning) 45%, var(--line));
  background: color-mix(in srgb, var(--warning) 12%, var(--field));
}

.app-tag--danger {
  color: var(--danger);
  border-color: color-mix(in srgb, var(--danger) 45%, var(--line));
  background: color-mix(in srgb, var(--danger) 12%, var(--field));
}

.app-tag--info {
  color: var(--muted);
  border-color: var(--line);
  background: color-mix(in srgb, var(--muted) 10%, var(--field));
}

.app-tag-text {
  min-width: 0;
  max-width: 280px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.app-tag--mono .app-tag-text {
  white-space: pre;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}

.app-tag-close {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  margin: 0;
  padding: 0 4px;
  border: none;
  background: transparent;
  color: var(--muted);
  cursor: pointer;
}

.app-tag-close:hover:not(:disabled) {
  color: var(--accent);
}
</style>
