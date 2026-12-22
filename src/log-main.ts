import { createApp } from "vue";
import LogApp from "./LogApp.vue";
import { applyBootLocale, i18n } from "./i18n";

applyBootLocale();
createApp(LogApp).use(i18n).mount("#app");
