import type { ComicViewPrefs } from "./types";

/** Cross-module flags that used to be `let` bindings in `reader.ts`. */
export const readerRuntime = {
  /** False until `start()` finishes store hydrate — theme watch must not persist before then. */
  ready: false,
  /** When true, theme/locale came from another reader — apply locally, do not rebroadcast. */
  suppressPeerUiBroadcast: false,
  /** When true, settings watch must not schedule persist (peer reload / internal sync). */
  suppressSettingsPersist: false,
  /** When false, startup skips the most recent file. Closing a file clears this; opening one sets it. */
  resumeSession: true,
  /** `reader.json` view prefs used when opening a comic that is not in history. */
  defaultComicView: null as ComicViewPrefs | null,
  /** Last locale written to or loaded from `reader.json`. */
  persistedLocale: null as string | null,
  /** Title refresh registered by the session module after boot wiring. */
  syncTitle: async () => {},
};
