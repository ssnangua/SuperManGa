<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import AppButton, { type AppButtonType } from "./AppButton.vue";
import AppIcon from "./AppIcon.vue";

export type AppPullFlashDoneArg = boolean | "abort";
export type AppPullFlashDone = (result: AppPullFlashDoneArg) => void;

const props = withDefaults(
  defineProps<{
    label: string;
    busy?: boolean;
    ariaLabel?: string;
  }>(),
  { busy: false },
);

const emit = defineEmits<{
  pull: [done: AppPullFlashDone];
}>();

type Phase = "idle" | "loading" | "success" | "fail";
const phase = ref<Phase>("idle");
let successTimer: ReturnType<typeof setTimeout> | null = null;

function clearSuccessTimer() {
  if (successTimer != null) {
    clearTimeout(successTimer);
    successTimer = null;
  }
}

/** Click sets phase=loading; silent pulls only raise busy — treat both as in-flight. */
const visualLoading = computed(
  () => phase.value === "loading" || props.busy === true,
);

const disabled = visualLoading;

const buttonType = computed<AppButtonType>(() => {
  if (visualLoading.value) return "default";
  if (phase.value === "success") return "success";
  if (phase.value === "fail") return "danger";
  return "default";
});

const iconName = computed(() => {
  if (visualLoading.value) return "refresh";
  if (phase.value === "success") return "success";
  if (phase.value === "fail") return "fail";
  return "refresh";
});

function finish(result: AppPullFlashDoneArg) {
  if (result === "abort") {
    clearSuccessTimer();
    phase.value = "idle";
    return;
  }
  if (result) {
    phase.value = "success";
    clearSuccessTimer();
    successTimer = setTimeout(() => {
      phase.value = "idle";
      successTimer = null;
    }, 1000);
  } else {
    clearSuccessTimer();
    phase.value = "fail";
  }
}

function beginPull(action: (done: AppPullFlashDone) => void) {
  if (disabled.value) return;
  clearSuccessTimer();
  phase.value = "loading";
  action(finish);
}

function onClick() {
  beginPull((done) => emit("pull", done));
}

function clearStaleFailOnSilentSuccess(ok: boolean) {
  if (ok && phase.value === "fail") phase.value = "idle";
}

onBeforeUnmount(() => {
  clearSuccessTimer();
});

defineExpose({
  clearStaleFailOnSilentSuccess,
  /** Drive the same loading / success / fail flash from an external trigger (e.g. API key change). */
  beginPull,
});
</script>

<template>
  <AppButton
    class="app-pull-flash-btn"
    :type="buttonType"
    :disabled="disabled"
    :aria-label="ariaLabel ?? label"
    @click="onClick"
  >
    <AppIcon
      :name="iconName"
      class="app-pull-flash-icon"
      :class="{ spinning: visualLoading }"
    />
    {{ label }}
  </AppButton>
</template>

<style scoped>
.app-pull-flash-btn {
  flex: none;
  white-space: nowrap;
}

.app-pull-flash-icon {
  --icon-size: 16px;
  width: 16px;
  height: 16px;
}

.app-pull-flash-icon.spinning {
  animation: app-pull-flash-spin 0.65s linear infinite;
}

@keyframes app-pull-flash-spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
