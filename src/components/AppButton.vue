<script setup lang="ts">
import { computed, useAttrs, useSlots } from "vue";

import AppIcon from "./AppIcon.vue";

export type AppButtonType = "default" | "primary" | "success" | "warning" | "danger" | "info";
export type AppButtonSize = "large" | "default" | "small";
export type AppButtonNativeType = "button" | "submit" | "reset";

const props = withDefaults(
  defineProps<{
    /** Visual type (Element-like). */
    type?: AppButtonType;
    plain?: boolean;
    text?: boolean;
    link?: boolean;
    /** Underline on hover when `link` (default true). */
    underline?: boolean;
    size?: AppButtonSize;
    /**
     * Use default (muted) color until hover; then apply `type` color.
     * Useful for soft destructive actions (e.g. clear / remove links).
     */
    typeOnHover?: boolean;
    /** When set, renders AppIcon before the default slot. */
    icon?: string;
    iconSize?: string;
    disabled?: boolean;
    /** HTML button type (Element `native-type`). */
    nativeType?: AppButtonNativeType;
  }>(),
  {
    type: "default",
    plain: false,
    text: false,
    link: false,
    underline: true,
    size: "default",
    typeOnHover: false,
    iconSize: "",
    disabled: false,
    nativeType: "button",
  },
);

defineOptions({ inheritAttrs: false });

const attrs = useAttrs();
const slots = useSlots();

const iconOnly = computed(() => Boolean(props.icon) && !slots.default);

const resolvedIconSize = computed(() => {
  if (props.iconSize) return props.iconSize;
  // Keep default --icon-size (16px) for icon+label and icon-only; only shrink for size=small.
  if (props.size === "small") return "sm";
  return "";
});

const rootClass = computed(() => {
  const classes = ["app-button"];
  if (props.type !== "default") classes.push(`app-button--${props.type}`);
  if (props.plain) classes.push("app-button--plain");
  if (props.text) classes.push("app-button--text");
  if (props.link) classes.push("app-button--link");
  if (props.link && !props.underline) classes.push("app-button--no-underline");
  if (props.typeOnHover && props.type !== "default") {
    classes.push("app-button--type-on-hover");
  }
  if (props.size !== "default") classes.push(`app-button--${props.size}`);
  if (iconOnly.value) classes.push("app-button--icon");
  return classes;
});
</script>

<template>
  <button
    :type="nativeType"
    :class="rootClass"
    :disabled="disabled"
    v-bind="attrs"
  >
    <AppIcon v-if="icon" :name="icon" :size="resolvedIconSize" />
    <slot />
  </button>
</template>

<style scoped>
.app-button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: var(--control-gap);
  margin: 0;
  border: 1px solid var(--line);
  font-size: 14px;
  background: var(--button);
  color: var(--ink);
  border-radius: var(--radius);
  padding: var(--control-pad-y) var(--control-pad-x);
  line-height: 1.2;
  cursor: pointer;
  transition: var(--transition-fast);
}

.app-button:hover:not(:disabled),
.app-button.on:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}

.app-button:disabled {
  opacity: 0.5;
  cursor: default;
}

.app-button:focus {
  outline: none;
}

/* Keyboard only — mouse click must not leave an accent ring. */
.app-button:focus-visible {
  outline: none;
  border-color: var(--accent);
}

.app-button--large {
  padding: calc(var(--control-pad-y) + 2px) calc(var(--control-pad-x) + 4px);
  font-size: 15px;
}

.app-button--small {
  padding: calc(var(--control-pad-y) - 2px) calc(var(--control-pad-x) - 2px);
  font-size: 12px;
}

/* Filled types (Element default for typed buttons; not icon-only) */
.app-button--primary:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):not(:disabled) {
  background: var(--accent);
  color: #fff;
  border-color: var(--accent);
}

.app-button--primary:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):hover:not(:disabled) {
  background: var(--accent-hover);
  color: #fff;
  border-color: var(--accent-hover);
}

.app-button--success:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):not(:disabled) {
  background: var(--success);
  color: #fff;
  border-color: var(--success);
}

.app-button--success:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):hover:not(:disabled) {
  background: var(--success-hover);
  color: #fff;
  border-color: var(--success-hover);
}

.app-button--warning:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):not(:disabled) {
  background: var(--warning);
  color: #fff;
  border-color: var(--warning);
}

.app-button--warning:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):hover:not(:disabled) {
  background: var(--warning-hover);
  color: #fff;
  border-color: var(--warning-hover);
}

.app-button--danger:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):not(:disabled) {
  background: var(--danger);
  color: #fff;
  border-color: var(--danger);
}

.app-button--danger:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):hover:not(:disabled) {
  background: var(--danger-hover);
  color: #fff;
  border-color: var(--danger-hover);
}

.app-button--info:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):not(:disabled) {
  background: var(--muted);
  color: #fff;
  border-color: var(--muted);
}

.app-button--info:not(.app-button--plain):not(.app-button--text):not(.app-button--link):not(
    .app-button--icon
  ):hover:not(:disabled) {
  background: color-mix(in srgb, var(--muted) 85%, var(--ink));
  color: #fff;
  border-color: color-mix(in srgb, var(--muted) 85%, var(--ink));
}

/* Plain (outline / ghost) */
.app-button--plain {
  background: var(--button);
}

.app-button--plain.app-button--primary:not(:disabled) {
  color: var(--accent);
  border-color: var(--accent);
  background: color-mix(in srgb, var(--accent) 12%, var(--button));
}

.app-button--plain.app-button--primary:hover:not(:disabled) {
  background: var(--accent);
  color: #fff;
  border-color: var(--accent);
}

.app-button--plain.app-button--warning:hover:not(:disabled),
.app-button--warning:not(.app-button--plain):not(.app-button--text):not(.app-button--link).app-button--default {
  border-color: var(--warning);
  color: var(--warning);
}

.app-button--plain.app-button--warning:hover:not(:disabled) {
  border-color: var(--warning);
  color: var(--warning);
}

.app-button--warning.app-button--plain:not(:disabled) {
  color: var(--warning);
  border-color: color-mix(in srgb, var(--warning) 45%, var(--line));
}

/* Default/plain warning hover (legacy ghost+warning) */
.app-button--warning:not(.app-button--text):not(.app-button--link):not(
    .app-button--primary
  ):hover:not(:disabled) {
  border-color: var(--warning);
  color: var(--warning);
}

/* Text */
.app-button--text,
.app-button--link {
  margin: 0;
  padding: 0 var(--control-pad-x);
  border: none;
  border-radius: 0;
  background: transparent;
  color: var(--muted);
  box-shadow: none;
}

.app-button--text:hover:not(:disabled),
.app-button--link:hover:not(:disabled) {
  border: none;
  background: transparent;
  color: var(--accent);
}

.app-button--link:hover:not(:disabled) {
  text-decoration: underline;
}

.app-button--link.app-button--no-underline:hover:not(:disabled) {
  text-decoration: none;
}

.app-button--text:focus,
.app-button--text:focus-visible,
.app-button--link:focus,
.app-button--link:focus-visible {
  border: none;
  outline: none;
}

.app-button--text.app-button--primary:not(:disabled),
.app-button--link.app-button--primary:not(:disabled) {
  color: var(--accent);
}

.app-button--text.app-button--primary:hover:not(:disabled),
.app-button--link.app-button--primary:hover:not(:disabled) {
  color: var(--accent-hover);
}

.app-button--text.app-button--warning:not(:disabled),
.app-button--link.app-button--warning:not(:disabled) {
  color: var(--warning);
}

.app-button--text.app-button--warning:hover:not(:disabled),
.app-button--link.app-button--warning:hover:not(:disabled) {
  color: var(--warning-hover);
}

.app-button--text.app-button--danger:not(:disabled),
.app-button--link.app-button--danger:not(:disabled) {
  color: var(--danger);
}

.app-button--text.app-button--danger:hover:not(:disabled),
.app-button--link.app-button--danger:hover:not(:disabled) {
  color: var(--danger-hover);
}

/* typeOnHover: keep default chrome color until hover, then apply type. */
.app-button--type-on-hover.app-button--primary:not(:disabled),
.app-button--type-on-hover.app-button--success:not(:disabled),
.app-button--type-on-hover.app-button--warning:not(:disabled),
.app-button--type-on-hover.app-button--danger:not(:disabled),
.app-button--type-on-hover.app-button--info:not(:disabled) {
  color: var(--muted);
  background: transparent;
  border-color: transparent;
}

.app-button--type-on-hover.app-button--plain:not(:disabled) {
  color: var(--ink);
  border-color: var(--line);
  background: var(--button);
}

.app-button--type-on-hover.app-button--primary:hover:not(:disabled) {
  color: var(--accent);
  border-color: var(--accent);
  background: transparent;
}

.app-button--type-on-hover.app-button--success:hover:not(:disabled) {
  color: var(--success);
  border-color: var(--success);
  background: transparent;
}

.app-button--type-on-hover.app-button--warning:hover:not(:disabled) {
  color: var(--warning);
  border-color: var(--warning);
  background: transparent;
}

.app-button--type-on-hover.app-button--danger:hover:not(:disabled) {
  color: var(--danger);
  border-color: var(--danger);
  background: transparent;
}

.app-button--type-on-hover.app-button--info:hover:not(:disabled) {
  color: var(--muted);
  border-color: var(--line);
  background: transparent;
}

.app-button--type-on-hover.app-button--link:not(:disabled),
.app-button--type-on-hover.app-button--text:not(:disabled) {
  border: none;
  background: transparent;
}

.app-button--type-on-hover.app-button--link:hover:not(:disabled),
.app-button--type-on-hover.app-button--text:hover:not(:disabled) {
  border: none;
  background: transparent;
}

.app-button--text.app-button--success:not(:disabled),
.app-button--link.app-button--success:not(:disabled) {
  color: var(--success);
}

.app-button--text.app-button--success:hover:not(:disabled),
.app-button--link.app-button--success:hover:not(:disabled) {
  color: var(--success-hover);
}

/* Icon-only (toolbar / chrome) — class kept for external selectors */
.app-button--icon {
  width: 32px;
  height: 32px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--muted);
}

.app-button--icon:hover:not(:disabled) {
  color: var(--accent);
  border: none;
  background: transparent;
}

.app-button--icon:focus,
.app-button--icon:focus-visible {
  border: none;
}

.app-button--icon.app-button--danger:not(:disabled) {
  color: var(--danger);
}

.app-button--icon.app-button--danger:hover:not(:disabled) {
  color: var(--danger-hover);
}

.app-button--icon.app-button--warning:not(:disabled) {
  color: var(--warning);
}

.app-button--icon.app-button--primary:not(:disabled) {
  color: var(--accent);
}
</style>
