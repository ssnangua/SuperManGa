import type { Store } from "@tauri-apps/plugin-store";

/** Shared app prefs in `reader.json` (peer-synced). */
export const STORE_KEY_SETTINGS = "settings";
/** Reader-window prefs in `reader.json` (not peer-synced). */
export const STORE_KEY_READER = "reader";
/** Recent-open list in `history.json`. */
export const STORE_KEY_HISTORY = "entries";

/** RMW-patch shared `settings` on disk, then notify peers to reload. */
export async function patchSettingsInStore(
  store: Store,
  patch: Record<string, unknown>,
): Promise<void> {
  if (!Object.keys(patch).length) return;
  await store.reload({ ignoreDefaults: true });
  const saved = ((await store.get(STORE_KEY_SETTINGS)) as Record<string, unknown> | null) ?? {};
  await store.set(STORE_KEY_SETTINGS, { ...saved, ...patch });
  await store.save();
  void import("./appLog").then(({ broadcastPeerUiSync }) =>
    broadcastPeerUiSync({ settingsChanged: true }),
  );
}

export async function readSettingsFromStore(
  store: Store,
): Promise<Record<string, unknown>> {
  await store.reload({ ignoreDefaults: true });
  return ((await store.get(STORE_KEY_SETTINGS)) as Record<string, unknown> | null) ?? {};
}
