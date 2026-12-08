<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { about, aboutOpen } from "../reader";
import AppButton from "./AppButton.vue";
import AppModal from "./AppModal.vue";
const { t } = useI18n();

function close() {
  aboutOpen.value = false;
}
</script>

<template>
  <AppModal v-model="aboutOpen" :title="t('appName')" max-width="440px" panel-class="about-dialog">
    <p class="about-version">{{ t("version") }} {{ about?.version }}</p>
    <p class="about-blurb">{{ t("aboutBlurb") }}</p>
    <template #footer>
      <div class="about-actions">
        <AppButton plain @click="close">{{ t("close") }}</AppButton>
      </div>
    </template>
  </AppModal>
</template>

<style scoped>
.about-version {
  margin: 0;
  color: var(--muted);
  font-size: 13px;
}

.about-blurb {
  margin: 0;
  font-size: 13px;
  line-height: 1.6;
  color: var(--ink);
}

.about-actions {
  display: flex;
  justify-content: flex-end;
}
</style>
