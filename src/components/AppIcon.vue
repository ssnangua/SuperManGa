<script setup lang="ts">
import first from "../assets/nav_first.svg?raw";
import prev from "../assets/nav_prev.svg?raw";
import next from "../assets/nav_next.svg?raw";
import last from "../assets/nav_last.svg?raw";
import play from "../assets/play.svg?raw";
import pause from "../assets/pause.svg?raw";
import bookmark from "../assets/bookmark.svg?raw";
import bookmarkOn from "../assets/bookmark_fill.svg?raw";
import panelOn from "../assets/left_sidebar_filled.svg?raw";
import full from "../assets/fullscreen_enter.svg?raw";
import exit from "../assets/fullscreen_exit.svg?raw";
import thumb from "../assets/thumb.svg?raw";
import modeScroll from "../assets/mode_infinite_scrolling.svg?raw";
import modeSingle from "../assets/mode_single_page.svg?raw";
import modeDouble from "../assets/mode_double_pages.svg?raw";
import splitDouble from "../assets/split_double_pages.svg?raw";
import dirLtr from "../assets/direction_left_to_right.svg?raw";
import dirRtl from "../assets/direction_right_to_left.svg?raw";
import fitCover from "../assets/fit_cover.svg?raw";
import fitContain from "../assets/fit_contain.svg?raw";
import fitOriginal from "../assets/fit_original.svg?raw";
import fitFixedWidth from "../assets/fit_fixed_width.svg?raw";
import fitOriginalScale from "../assets/fit_original_scale.svg?raw";
import zoomIn from "../assets/zoomin.svg?raw";
import zoomOut from "../assets/zoomout.svg?raw";
import close from "../assets/close.svg?raw";
import language from "../assets/language.svg?raw";
import expand from "../assets/expand.svg?raw";
import themeDark from "../assets/theme_dark.svg?raw";
import themeLight from "../assets/theme_light.svg?raw";
import minimalist from "../assets/minimalist_view_enter.svg?raw";
import minimalistExit from "../assets/minimalist_view_exit.svg?raw";
import image from "../assets/image.svg?raw";
import menu from "../assets/menu.svg?raw";
import setting from "../assets/setting.svg?raw";
import devtools from "../assets/devtools.svg?raw";
import checked from "../assets/checked.svg?raw";
import palette from "../assets/palette.svg?raw";
import translate from "../assets/translate.svg?raw";
import enhance from "../assets/enhance.svg?raw";
import loadingDots from "../assets/loading_dots_bounce.svg?raw";
import loadingDotsRotate from "../assets/loading_dots_rotate.svg?raw";
import download from "../assets/download.svg?raw";
import remove from "../assets/remove.svg?raw";
import clear from "../assets/clear.svg?raw";
import clean from "../assets/clean.svg?raw";
import add from "../assets/add.svg?raw";
import regexp from "../assets/regexp.svg?raw";
import edit from "../assets/edit.svg?raw";
import move from "../assets/move.svg?raw";
import folderOpen from "../assets/folder_open.svg?raw";
import folderDots from "../assets/folder_dots.svg?raw";
import lock from "../assets/lock.svg?raw";
import rotate from "../assets/rotate.svg?raw";
import keyboard from "../assets/keyboard.svg?raw";
import open from "../assets/open.svg?raw";
import enter from "../assets/enter.svg?raw";
import space from "../assets/space.svg?raw";
import save from "../assets/save.svg?raw";
import info from "../assets/info.svg?raw";
import help from "../assets/help.svg?raw";
import copy from "../assets/copy.svg?raw";
import eyeOpen from "../assets/eye_open.svg?raw";
import eyeClose from "../assets/eye_close.svg?raw";
import success from "../assets/success.svg?raw";
import fail from "../assets/fail.svg?raw";
import warning from "../assets/warning.svg?raw";
import unknow from "../assets/unknow.svg?raw";
import refresh from "../assets/refresh.svg?raw";
import github from "../assets/github.svg?raw";
import foldChevron from "../assets/fold_chevron.svg?raw";
import terminal from "../assets/terminal.svg?raw";
import lens from "../assets/lens.svg?raw";
import tools from "../assets/tools.svg?raw";
import newWindow from "../assets/new_window.svg?raw";
import convert from "../assets/convert.svg?raw";
import itemHeader from "../assets/item_header.svg?raw";
import itemFooter from "../assets/item_footer.svg?raw";
import location from "../assets/location.svg?raw";
import arrowLeft from "../assets/arrow_left.svg?raw";
import arrowRight from "../assets/arrow_right.svg?raw";
import arrowUp from "../assets/arrow_up.svg?raw";

import { computed } from "vue";

function normalizeSvg(source: string) {
  return source
    .replace(/<\?xml[\s\S]*?\?>/gi, "")
    .replace(/<!DOCTYPE[\s\S]*?>/gi, "")
    .replace(/<svg\b([^>]*)>/i, (_, attrs: string) => `<svg${attrs.replace(/\s(?:width|height)=['"][^'"]*['"]/g, "")}>`);
}

const assets: Record<string, string> = {
  first: normalizeSvg(first),
  prev: normalizeSvg(prev),
  next: normalizeSvg(next),
  last: normalizeSvg(last),
  play: normalizeSvg(play),
  pause: normalizeSvg(pause),
  bookmark: normalizeSvg(bookmark),
  bookmarkOn: normalizeSvg(bookmarkOn),
  panelOn: normalizeSvg(panelOn),
  full: normalizeSvg(full),
  exit: normalizeSvg(exit),
  thumb: normalizeSvg(thumb),
  modeScroll: normalizeSvg(modeScroll),
  modeSingle: normalizeSvg(modeSingle),
  modeDouble: normalizeSvg(modeDouble),
  splitDouble: normalizeSvg(splitDouble),
  dirLtr: normalizeSvg(dirLtr),
  dirRtl: normalizeSvg(dirRtl),
  fitCover: normalizeSvg(fitCover),
  fitContain: normalizeSvg(fitContain),
  fitOriginal: normalizeSvg(fitOriginal),
  fitFixedWidth: normalizeSvg(fitFixedWidth),
  fitOriginalScale: normalizeSvg(fitOriginalScale),
  zoomIn: normalizeSvg(zoomIn),
  zoomOut: normalizeSvg(zoomOut),
  close: normalizeSvg(close),
  language: normalizeSvg(language),
  expand: normalizeSvg(expand),
  themeDark: normalizeSvg(themeDark),
  themeLight: normalizeSvg(themeLight),
  minimalist: normalizeSvg(minimalist),
  minimalistExit: normalizeSvg(minimalistExit),
  image: normalizeSvg(image),
  menu: normalizeSvg(menu),
  setting: normalizeSvg(setting),
  devtools: normalizeSvg(devtools),
  checked: normalizeSvg(checked),
  palette: normalizeSvg(palette),
  translate: normalizeSvg(translate),
  enhance: normalizeSvg(enhance),
  loadingDots: normalizeSvg(loadingDots),
  loadingDotsRotate: normalizeSvg(loadingDotsRotate),
  download: normalizeSvg(download),
  remove: normalizeSvg(remove),
  clear: normalizeSvg(clear),
  clean: normalizeSvg(clean),
  add: normalizeSvg(add),
  regexp: normalizeSvg(regexp),
  edit: normalizeSvg(edit),
  move: normalizeSvg(move),
  folderOpen: normalizeSvg(folderOpen),
  folderDots: normalizeSvg(folderDots),
  lock: normalizeSvg(lock),
  rotate: normalizeSvg(rotate),
  keyboard: normalizeSvg(keyboard),
  open: normalizeSvg(open),
  enter: normalizeSvg(enter),
  space: normalizeSvg(space),
  save: normalizeSvg(save),
  info: normalizeSvg(info),
  help: normalizeSvg(help),
  copy: normalizeSvg(copy),
  eyeOpen: normalizeSvg(eyeOpen),
  eyeClose: normalizeSvg(eyeClose),
  success: normalizeSvg(success),
  fail: normalizeSvg(fail),
  warning: normalizeSvg(warning),
  unknow: normalizeSvg(unknow),
  refresh: normalizeSvg(refresh),
  github: normalizeSvg(github),
  foldChevron: normalizeSvg(foldChevron),
  terminal: normalizeSvg(terminal),
  lens: normalizeSvg(lens),
  tools: normalizeSvg(tools),
  newWindow: normalizeSvg(newWindow),
  convert: normalizeSvg(convert),
  itemHeader: normalizeSvg(itemHeader),
  itemFooter: normalizeSvg(itemFooter),
  location: normalizeSvg(location),
  arrowLeft: normalizeSvg(arrowLeft),
  arrowRight: normalizeSvg(arrowRight),
  arrowUp: normalizeSvg(arrowUp),
};

const props = withDefaults(
  defineProps<{
    name: string;
    /** CSS length; defaults to --icon-size. Pass `sm` for --icon-size-sm. */
    size?: string;
  }>(),
  { size: "" },
);

/** Only set when size prop is given so parents can override --icon-size in CSS. */
const iconStyle = computed(() => {
  if (!props.size) return undefined;
  const value = props.size === "sm" ? "var(--icon-size-sm)" : props.size;
  return { "--icon-size": value } as Record<string, string>;
});
</script>

<template>
  <span
    v-if="assets[name]"
    class="app-icon"
    :style="iconStyle"
    v-html="assets[name]"
  />
  <span
    v-else
    class="app-icon"
    aria-hidden="true"
    :style="iconStyle"
  >
    <svg viewBox="0 0 24 24">
      <path v-if="name === 'minus'" class="stroke" d="M5 12h14" />
      <path v-else-if="name === 'plus'" class="stroke" d="M12 5v14M5 12h14" />
      <path v-else class="stroke" d="M6 6l12 12M18 6L6 18" />
    </svg>
  </span>
</template>

<style scoped>
.app-icon {
  display: block;
  flex: none;
  width: var(--icon-size, 16px);
  height: var(--icon-size, 16px);
}

.app-icon :deep(svg) {
  display: block;
  width: 100%;
  height: 100%;
}

.app-icon :deep(svg),
.app-icon :deep(svg) :is(path, rect, circle, polygon) {
  fill: currentColor;
  stroke: none;
}

.app-icon :deep(svg) .stroke {
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
}
</style>
