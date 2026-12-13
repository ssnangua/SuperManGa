<script setup lang="ts">
import { computed } from "vue";
import AppIcon from "./AppIcon.vue";

const props = withDefaults(
  defineProps<{
    /** Glyph width; height follows the 2:1 bounce viewBox. Number = px. */
    size?: string | number;
    /**
     * Inline animated “…” next to text (default).
     * Set false for centered panel spinners (e.g. select loading).
     */
    ellipsis?: boolean;
  }>(),
  { size: "1.15em", ellipsis: true },
);

const widthCss = computed(() =>
  typeof props.size === "number" ? `${props.size}px` : props.size,
);
</script>

<template>
  <span
    class="app-loading-dots"
    :class="{ 'is-ellipsis': ellipsis }"
    :style="{ width: widthCss }"
    aria-hidden="true"
  >
    <AppIcon name="loadingDots" />
  </span>
</template>

<style scoped>
.app-loading-dots {
  display: inline-flex;
  flex: none;
  color: inherit;
  line-height: 0;
}

.app-loading-dots.is-ellipsis {
  align-items: flex-end;
  height: 1em;
  overflow: hidden;
  vertical-align: baseline;
  /* Resting dots sit mid-line in the viewBox; nudge onto the text baseline. */
  transform: translateY(0.2em);
}

.app-loading-dots:not(.is-ellipsis) {
  align-items: center;
  height: auto;
}

.app-loading-dots :deep(.app-icon),
.app-loading-dots :deep(.app-icon svg) {
  display: block;
  width: 100%;
  height: auto;
  aspect-ratio: 2 / 1;
  overflow: hidden;
}
</style>
