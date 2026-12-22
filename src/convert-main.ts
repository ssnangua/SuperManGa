import { createApp } from "vue";
import ConvertApp from "./ConvertApp.vue";
import { applyBootLocale, i18n } from "./i18n";
import "./styles.css";

applyBootLocale();
createApp(ConvertApp).use(i18n).mount("#app");
