<script setup lang="ts">
const modelValue = defineModel<boolean>({ default: false });

withDefaults(
  defineProps<{
    ariaLabel?: string;
    size?: "md" | "sm";
    disabled?: boolean;
  }>(),
  { ariaLabel: "", size: "md", disabled: false },
);
</script>

<template>
  <label
    class="app-switch"
    :class="{
      'app-switch--sm': size === 'sm',
      'app-switch--disabled': disabled,
    }"
  >
    <input
      v-model="modelValue"
      class="app-switch-input"
      type="checkbox"
      role="switch"
      :disabled="disabled"
      :aria-checked="modelValue"
      :aria-label="ariaLabel || undefined"
    />
    <span class="app-switch-track" aria-hidden="true" />
  </label>
</template>

<style scoped>
.app-switch {
  position: relative;
  display: inline-flex;
  flex-shrink: 0;
  cursor: pointer;
  justify-self: start;
}

.app-switch--disabled {
  cursor: not-allowed;
  opacity: 0.55;
}

.app-switch-input {
  position: absolute;
  opacity: 0;
  width: 0;
  height: 0;
}

.app-switch-track {
  width: 40px;
  height: 22px;
  border-radius: 11px;
  background: var(--switch-track-off-bg);
  transition: background 0.18s ease;
  position: relative;
}

.app-switch-track::after {
  content: "";
  position: absolute;
  top: 3px;
  left: 3px;
  width: 16px;
  height: 16px;
  border-radius: 50%;
  background: #ffffff;
  box-shadow: 0 1px 3px rgba(0, 0, 0, 0.25);
  transition: transform 0.18s ease;
}

.app-switch-input:checked + .app-switch-track {
  background: var(--accent);
}

.app-switch-input:checked + .app-switch-track::after {
  transform: translateX(18px);
}

.app-switch--sm .app-switch-track {
  width: 32px;
  height: 18px;
  border-radius: 9px;
}

.app-switch--sm .app-switch-track::after {
  top: 3px;
  left: 3px;
  width: 12px;
  height: 12px;
}

.app-switch--sm .app-switch-input:checked + .app-switch-track::after {
  transform: translateX(14px);
}
</style>
