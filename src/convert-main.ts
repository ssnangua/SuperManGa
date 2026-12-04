import { createApp } from "vue";
import ConvertApp from "./ConvertApp.vue";
import { i18n } from "./i18n";
import "./styles.css";

createApp(ConvertApp).use(i18n).mount("#app");
