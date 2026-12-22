import { createApp } from "vue";
import App from "./App.vue";
import { installConsoleBridge } from "./lib/appLog";
import { installEscapeBlurTextFieldListener } from "./lib/escapeBlurTextField";
import { selfCheck } from "./lib/selfCheck";
import { applyBootLocale, i18n } from "./i18n";
import "./styles.css";

installConsoleBridge();
installEscapeBlurTextFieldListener();
selfCheck();
applyBootLocale();
createApp(App).use(i18n).mount("#app");

