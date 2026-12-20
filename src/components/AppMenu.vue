<script setup lang="ts">
withDefaults(
  defineProps<{
    sub?: boolean;
    placement?: "down" | "up";
    role?: string;
  }>(),
  { placement: "down", role: "menu" },
);
</script>

<template>
  <div class="app-menu" :class="{ sub, up: placement === 'up' }" :role="role">
    <slot />
  </div>
</template>

<style>
/* Unscoped: styles :slotted menu rows from TitleBar/Toolbar parents. */
.app-menu {
  position: absolute;
  top: 100%;
  left: 0;
  z-index: var(--z-menu);
  width: max-content;
  min-width: min(100px, calc(100vw - 8px));
  padding: 4px 0;
  overflow: visible;
  border-radius: 2px;
  border: 1px solid var(--line);
  background: var(--popup);
  box-shadow: var(--popup-shadow);
  color: var(--popup-ink);
}

.app-menu.sub {
  top: -5px;
  left: 100%;
  z-index: calc(var(--z-menu) + 1);
}

.app-menu.sub::before {
  content: "";
  position: absolute;
  top: 0;
  bottom: 0;
  left: -8px;
  width: 8px;
}

.app-menu.sub.flip {
  left: auto;
  right: 100%;
}

.app-menu.sub.flip::before {
  left: auto;
  right: -8px;
}

.app-menu.is-clamped:not(:has(.app-menu)):not(.history-menu) {
  overflow-x: hidden;
  overflow-y: auto;
}

.app-menu.history-menu {
  display: flex;
  flex-direction: column;
  padding-top: 0;
}

.app-menu.history-menu .history-foot .sep {
  margin-top: 0;
}

.app-menu.history-menu .history-list {
  flex: none;
  min-width: 0;
  min-height: 0;
  padding: 0;
  overflow: hidden;
}

.app-menu.history-menu .history-virtual {
  height: 100%;
  padding: 4px 0;
}

.app-menu.history-menu .history-list button {
  height: 100%;
}

.app-menu.history-menu .history-row .history-open {
  width: auto;
}

.app-menu.history-menu .history-row .history-reveal,
.app-menu.history-menu .history-row .history-remove {
  width: auto;
  padding: 0 4px;
}

.app-menu.history-menu .history-foot {
  flex: none;
}

.has-sub {
  position: relative;
}

.app-menu button {
  width: 100%;
  min-width: 0;
  max-width: 100%;
  display: flex;
  align-items: center;
  justify-content: flex-start;
  gap: 6px;
  padding: var(--control-pad-y) var(--control-pad-x);
  border: none;
  border-radius: 0;
  background: transparent;
  color: inherit;
  font-size: 13px;
  line-height: 18px;
  text-align: left;
  white-space: nowrap;
}

.app-menu button > .label {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  line-height: 1;
}

.app-menu button > .label.menu-current {
  display: inline-flex;
  align-items: center;
}

.app-menu .menu-current-prefix {
  font-weight: 600;
}

.app-menu .lang-flag {
  --flag-w: 16px;
}

.app-menu .menu-current .lang-flag,
.app-menu .menu-current .menu-lang-icon {
  margin-right: 6px;
}

.app-menu .menu-lang-icon,
.app-menu .menu-lang-icon.app-icon {
  --icon-size: 14px;
  flex: none;
}

.app-menu.is-clamped button {
  overflow: hidden;
  text-overflow: ellipsis;
}

.app-menu button .key {
  display: inline-flex;
  align-items: center;
  flex: none;
  margin-left: auto;
  padding-left: 16px;
  color: var(--menu-key);
  font-size: 12px;
  line-height: 1;
}

.app-menu button .key .app-icon,
.app-menu button > .menu-ico,
.app-menu button > .mark,
.app-menu button > .app-icon,
.app-menu button .mark .app-icon {
  --icon-size: 14px;
  flex: 0 0 14px;
  width: 14px;
  height: 14px;
}

.app-menu button.choice {
  justify-content: flex-start;
}

.app-menu.app-menu-rich {
  /* Size to content; only cap width. A large min-width left empty space
     on short provider rows (OCR engine rows still grow via tags/copy). */
  width: max-content;
  max-width: min(440px, calc(100vw - 16px));
  padding: 4px;
}

.app-menu button.choice-rich {
  align-items: flex-start;
  gap: 8px;
  padding: 8px 10px;
  white-space: normal;
  line-height: 1.4;
}

.app-menu button.choice-rich > .mark {
  margin-top: 2px;
}

.app-menu button.choice-rich.on .app-select-option-row-desc {
  color: color-mix(in srgb, var(--accent) 72%, transparent);
}

.app-menu button .mark {
  color: var(--accent);
}

.app-menu button:hover:not(:disabled),
.app-menu button.is-hot:not(:disabled) {
  border: none;
  border-color: transparent;
  color: var(--chrome-active);
  background: var(--chrome-hover);
}

.app-menu button {
  transition: none;
}

.app-menu button.on:not(:disabled),
.app-menu button.on:hover:not(:disabled),
.app-menu button.on.is-hot:not(:disabled) {
  color: var(--accent);
  font-weight: 600;
}

.app-menu button.on:hover:not(:disabled),
.app-menu button.on.is-hot:not(:disabled) {
  background: var(--chrome-hover);
}

.app-menu button.on .key,
.app-menu button.on:hover .key,
.app-menu button.on.is-hot .key {
  font-weight: 400;
}

.app-menu button:disabled {
  opacity: 0.38;
  cursor: default;
  border: none;
  background: transparent;
  color: inherit;
}

.app-menu .sep {
  height: 1px;
  margin: 4px 8px;
  background: var(--line);
}
</style>
