import { invoke } from "@tauri-apps/api/core";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function openConvertWindow(
  title: string,
  theme: "dark" | "light" = "dark",
  locale?: string,
) {
  if (!inTauri()) return;
  await invoke("open_convert_window", { title, theme, locale: locale ?? null });
}

export async function syncConvertWindowUi(payload: {
  theme?: "dark" | "light";
  locale?: string;
  title?: string;
}) {
  if (!inTauri()) return;
  try {
    await invoke("sync_convert_window_ui", {
      theme: payload.theme,
      locale: payload.locale,
      title: payload.title,
    });
  } catch {
    // Ignore when convert window is closed.
  }
}
