<script setup lang="ts">
import { nextTick, onMounted, ref, watch } from "vue";
import {
  comic,
  halfOf,
  imageSrc,
  logicalToPhysical,
  pageCount,
  pageIndex,
  setIndex,
  settings,
  splitDoublePages,
  thumbLocateRequest,
  thumbnailsOpen,
  thumbSizeScrubbing,
} from "../reader";
import AppPageThumbGrid from "./AppPageThumbGrid.vue";

const gridRef = ref<InstanceType<typeof AppPageThumbGrid> | null>(null);

function choose(index: number) {
  setIndex(index, settings.readingMode === "scroll");
  thumbnailsOpen.value = false;
}

function pageName(logical: number) {
  return comic.value?.pages[logicalToPhysical(logical)]?.name ?? "";
}

async function scrollCurrent(behavior: ScrollBehavior = "auto") {
  await gridRef.value?.scrollToIndex(pageIndex.value, {
    align: "center",
    behavior,
  });
}

function setup() {
  void nextTick(() => {
    requestAnimationFrame(() => {
      void scrollCurrent();
    });
  });
}

onMounted(setup);

watch(pageCount, setup);

watch(pageIndex, () => {
  if (!thumbnailsOpen.value) return;
  void nextTick(() => {
    void scrollCurrent();
  });
});

watch(thumbLocateRequest, () => {
  if (!thumbnailsOpen.value) return;
  void nextTick(() => {
    void scrollCurrent("smooth");
  });
});

watch(
  () => splitDoublePages.value,
  () => {
    if (!thumbnailsOpen.value) return;
    void nextTick(() => {
      gridRef.value?.layoutGrid();
    });
  },
);
</script>

<template>
  <AppPageThumbGrid
    ref="gridRef"
    class="thumbs"
    :item-count="pageCount"
    :thumb-size="settings.thumbSize"
    :show-index="settings.thumbShowIndex"
    :show-name="settings.thumbShowName"
    :current-index="pageIndex"
    :background-color="settings.backgroundColor"
    :image-src="imageSrc"
    :page-name="pageName"
    :page-half="halfOf"
    :scrubbing="thumbSizeScrubbing"
    @choose="choose"
  />
</template>

<style scoped>
/* Fallthrough class on AppPageThumbGrid / AppVirtualGrid root. */
.thumbs {
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  padding: 20px 16px;
  background: var(--bg);
}
</style>
