/**
 * Document theme helpers + Rust-injected boot prefs (`window.__SUPERMANGA_BOOT__`).
 * Source of truth at launch is `reader.json` (injected before the window is shown).
 */

export type UiThemeName = "dark" | "light";

export type SuperManGaBoot = {
  theme: UiThemeName;
  backgroundColor: string;
  themeBackgroundColors: { dark: string; light: string };
};

declare global {
  interface Window {
    __SUPERMANGA_BOOT__?: SuperManGaBoot;
  }
}

/** Boot payload injected by Rust from `reader.json` before first paint (Tauri only). */
export function readUiBoot(): SuperManGaBoot | null {
  try {
    const boot = window.__SUPERMANGA_BOOT__;
    if (!boot || (boot.theme !== "light" && boot.theme !== "dark")) return null;
    if (typeof boot.backgroundColor !== "string") return null;
    const bag = boot.themeBackgroundColors;
    if (!bag || typeof bag.dark !== "string" || typeof bag.light !== "string") return null;
    return boot;
  } catch {
    return null;
  }
}

/** Apply `html.theme-light` + `color-scheme` (CSS variables). */
export function applyDocumentTheme(theme: UiThemeName): void {
  document.documentElement.classList.toggle("theme-light", theme === "light");
  document.documentElement.style.colorScheme = theme;
}
