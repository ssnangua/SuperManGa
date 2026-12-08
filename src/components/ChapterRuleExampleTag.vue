<script setup lang="ts">
import type { ChapterExamplePreviewItem } from "../lib/chapterRules";

defineProps<{
  item: ChapterExamplePreviewItem;
}>();
</script>

<template>
  <span class="example-tag" :class="{ 'example-tag--success': item.hit }">
    <template v-if="item.hit && item.capture">
      {{ item.text.slice(0, item.capture[0])
      }}<span class="example-tag-capture">{{
        item.text.slice(item.capture[0], item.capture[1])
      }}</span>{{ item.text.slice(item.capture[1]) }}
    </template>
    <template v-else>{{ item.text }}</template>
  </span>
</template>

<style scoped>
.example-tag {
  display: inline-flex;
  align-items: center;
  max-width: 100%;
  padding: 1px 6px;
  border-radius: 3px;
  background: color-mix(in srgb, var(--ink) 8%, transparent);
  color: var(--info);
  font-size: 12px;
  line-height: 1.4;
  word-break: break-all;
}

.example-tag--success {
  background: color-mix(in srgb, var(--success) 18%, transparent);
  /* Keep green chip; only the capture run uses success ink. */
  color: var(--ink);
}

.example-tag-capture {
  color: var(--success);
  font-weight: 600;
}
</style>
