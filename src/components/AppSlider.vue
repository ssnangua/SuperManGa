<script setup lang="ts">
import { computed, nextTick, reactive, ref } from "vue";

/** Match `.app-slider::-webkit-slider-thumb` width — browser insets track by half thumb. */
const THUMB_SIZE = 12;

defineOptions({ inheritAttrs: false });

const props = defineProps<{
  min: number;
  max: number;
  step?: number;
  modelValue: number;
  tipSuffix?: string;
}>();

const emit = defineEmits<{
  "update:modelValue": [value: number];
  "scrub-start": [];
  "scrub-end": [];
}>();

type TipState = {
  text: string;
  x: number;
  y: number;
  left: number;
  top: number;
};

const hovering = ref(false);
const scrubbing = ref(false);
const hoverTip = reactive<TipState>({ text: "", x: 0, y: 0, left: 0, top: 0 });
const hoverTipEl = ref<HTMLElement | null>(null);

const fill = computed(() => {
  const span = props.max - props.min;
  if (!(span > 0)) return "0%";
  const ratio = Math.min(1, Math.max(0, (props.modelValue - props.min) / span));
  return `${ratio * 100}%`;
});

/** Pointer hover preview only — current value is shown beside the slider in host UI. */
const showHoverTip = computed(() => hovering.value && !scrubbing.value && !!hoverTip.text);

function tipText(value: number) {
  return `${value}${props.tipSuffix ?? ""}`;
}

function snap(value: number) {
  const step = props.step ?? 1;
  const span = props.max - props.min;
  if (!(span > 0) || !(step > 0)) return props.min;
  const stepped = Math.round((value - props.min) / step) * step + props.min;
  const rounded = Number(stepped.toFixed(6));
  return Math.min(props.max, Math.max(props.min, rounded));
}

/** Map pointer X → stepped value using the same inset track the browser uses. */
function valueFromPointer(event: PointerEvent) {
  const target = event.currentTarget;
  if (!(target instanceof HTMLElement)) return props.modelValue;
  const rect = target.getBoundingClientRect();
  const span = props.max - props.min;
  const usable = Math.max(1, rect.width - THUMB_SIZE);
  if (!(span > 0)) return props.min;
  const ratio = (event.clientX - rect.left - THUMB_SIZE / 2) / usable;
  return snap(props.min + Math.min(1, Math.max(0, ratio)) * span);
}

function anchorXForValue(input: HTMLElement, value: number) {
  const rect = input.getBoundingClientRect();
  const span = props.max - props.min;
  const usable = Math.max(1, rect.width - THUMB_SIZE);
  const ratio = span > 0 ? (value - props.min) / span : 0;
  return rect.left + THUMB_SIZE / 2 + usable * Math.min(1, Math.max(0, ratio));
}

async function layoutTip(
  tip: TipState,
  getEl: () => HTMLElement | null,
  x: number,
  y: number,
  text: string,
) {
  const gap = 8;
  tip.text = text;
  tip.x = x;
  tip.y = y;
  // Provisional spot so a just-mounted tip is not stuck at 0,0 / stale coords.
  tip.left = Math.round(x - 24);
  tip.top = Math.round(y - gap - 22);

  await nextTick();
  let el = getEl();
  if (!el) {
    await nextTick();
    el = getEl();
  }
  if (!el) return;

  const pad = 4;
  const width = Math.max(1, el.offsetWidth);
  const height = Math.max(1, el.offsetHeight);
  let left = x - width / 2;
  if (left < pad) left = pad;
  if (left + width > window.innerWidth - pad) {
    left = window.innerWidth - pad - width;
  }
  let top = y - gap - height;
  if (top < pad) top = y + gap;
  tip.left = Math.round(left);
  tip.top = Math.round(top);
}

function syncHoverTip(input: HTMLElement, hoverValue: number) {
  void layoutTip(
    hoverTip,
    () => hoverTipEl.value,
    anchorXForValue(input, hoverValue),
    input.getBoundingClientRect().top,
    tipText(hoverValue),
  );
}

function applyPointerValue(input: HTMLInputElement, event: PointerEvent) {
  const value = valueFromPointer(event);
  if (input.value !== String(value)) input.value = String(value);
  emit("update:modelValue", value);
  hovering.value = true;
  hoverTip.text = "";
}

function onPointerEnter(event: PointerEvent) {
  hovering.value = true;
  const target = event.currentTarget;
  if (!(target instanceof HTMLElement) || scrubbing.value) return;
  syncHoverTip(target, valueFromPointer(event));
}

function onPointerDown(event: PointerEvent) {
  if (event.button !== 0) return;
  const target = event.currentTarget;
  if (!(target instanceof HTMLInputElement)) return;
  // Own the scrub: native range keeps a grab offset when pressing the thumb
  // off-center and will not snap the thumb under the cursor.
  event.preventDefault();
  target.focus({ preventScroll: true });
  try {
    target.setPointerCapture(event.pointerId);
  } catch {
    /* capture optional */
  }
  scrubbing.value = true;
  hoverTip.text = "";
  emit("scrub-start");
  applyPointerValue(target, event);
}

function onPointerMove(event: PointerEvent) {
  const target = event.currentTarget;
  if (!(target instanceof HTMLInputElement)) return;
  hovering.value = true;
  if (event.buttons !== 0 || scrubbing.value) {
    applyPointerValue(target, event);
    return;
  }
  syncHoverTip(target, valueFromPointer(event));
}

function onPointerUp(event: PointerEvent) {
  const target = event.currentTarget;
  if (target instanceof HTMLElement) {
    try {
      if (target.hasPointerCapture(event.pointerId)) {
        target.releasePointerCapture(event.pointerId);
      }
    } catch {
      /* ignore */
    }
  }
  scrubbing.value = false;
  emit("scrub-end");
}

function onPointerLeave() {
  hovering.value = false;
  hoverTip.text = "";
}

function onInput(event: Event) {
  const input = event.target;
  if (!(input instanceof HTMLInputElement)) return;
  emit("update:modelValue", snap(Number(input.value)));
}

function onScrubStart() {
  scrubbing.value = true;
  hoverTip.text = "";
  emit("scrub-start");
}

function onScrubEnd() {
  scrubbing.value = false;
  emit("scrub-end");
}
</script>

<template>
  <input
    v-bind="$attrs"
    class="app-slider"
    type="range"
    :min="min"
    :max="max"
    :step="step ?? 1"
    :value="modelValue"
    :style="{ '--progress': fill }"
    @pointerenter="onPointerEnter"
    @pointermove="onPointerMove"
    @pointerleave="onPointerLeave"
    @pointerdown="onPointerDown"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @focus="onScrubStart"
    @blur="onScrubEnd"
    @input="onInput"
  />
  <Teleport to="body">
    <div
      v-if="showHoverTip"
      ref="hoverTipEl"
      class="app-slider-tip"
      role="tooltip"
      :style="{ left: `${hoverTip.left}px`, top: `${hoverTip.top}px` }"
    >{{ hoverTip.text }}</div>
  </Teleport>
</template>

<style scoped>
.app-slider {
  -webkit-appearance: none;
  appearance: none;
  height: 12px;
  margin: 0;
  background: transparent;
  cursor: pointer;
}

.app-slider::-webkit-slider-runnable-track {
  height: 6px;
  border: none;
  border-radius: 999px;
  background: linear-gradient(
    to right,
    var(--accent) var(--progress, 0%),
    var(--seek) var(--progress, 0%)
  );
}

.app-slider::-webkit-slider-thumb {
  -webkit-appearance: none;
  width: 12px;
  height: 12px;
  margin-top: -3px;
  border: none;
  border-radius: 50%;
  background: var(--accent);
}

.app-slider::-moz-range-track {
  height: 6px;
  border: none;
  border-radius: 999px;
  background: var(--seek);
}

.app-slider::-moz-range-progress {
  height: 6px;
  border-radius: 999px;
  background: var(--accent);
}

.app-slider::-moz-range-thumb {
  width: 12px;
  height: 12px;
  border: none;
  border-radius: 50%;
  background: var(--accent);
}

.app-slider-tip {
  position: fixed;
  box-sizing: border-box;
  max-width: calc(100vw - 8px);
  padding: 2px 8px;
  overflow: hidden;
  text-overflow: ellipsis;
  border-radius: 2px;
  border: 1px solid var(--line);
  background: var(--popup);
  color: var(--popup-ink);
  box-shadow: var(--popup-shadow);
  font-size: 12px;
  line-height: 18px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  pointer-events: none;
  z-index: var(--z-tip);
}
</style>
