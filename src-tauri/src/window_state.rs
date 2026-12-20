//! Restore main window geometry + inject UI boot prefs from `reader.json`
//! before the first visible paint (native theme, CSS theme, canvas color).

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Theme, WebviewWindow};

use crate::app_cache;

static MAIN_REVEALED: AtomicBool = AtomicBool::new(false);

const MIN_WIDTH: f64 = 720.0;
const MIN_HEIGHT: f64 = 480.0;
const CANVAS_DARK: &str = "#000000";
const CANVAS_LIGHT: &str = "#ffffff";

#[derive(Debug, Deserialize)]
struct WindowState {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    #[serde(default)]
    maximized: bool,
}

struct BootPrefs {
    window: Option<WindowState>,
    theme: Theme,
    /// Active reading-stage color for the current theme.
    background_color: String,
    theme_background_colors: ThemeBackgroundColors,
}

#[derive(Clone)]
struct ThemeBackgroundColors {
    dark: String,
    light: String,
}

fn parse_theme(value: Option<&Value>) -> Theme {
    match value.and_then(|v| v.as_str()).map(str::trim) {
        Some(t) if t.eq_ignore_ascii_case("light") => Theme::Light,
        _ => Theme::Dark,
    }
}

fn normalize_hex(value: Option<&Value>, fallback: &str) -> String {
    let Some(raw) = value.and_then(|v| v.as_str()).map(str::trim) else {
        return fallback.to_string();
    };
    if raw.len() == 7
        && raw.starts_with('#')
        && raw.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
    {
        return raw.to_ascii_lowercase();
    }
    if raw.len() == 4
        && raw.starts_with('#')
        && raw.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
    {
        let bytes: Vec<u8> = raw.bytes().skip(1).collect();
        return format!(
            "#{0}{0}{1}{1}{2}{2}",
            bytes[0] as char, bytes[1] as char, bytes[2] as char
        )
        .to_ascii_lowercase();
    }
    fallback.to_string()
}

fn resolve_canvas(theme: Theme, reader: Option<&Value>) -> ThemeBackgroundColors {
    let active_fallback = match theme {
        Theme::Light => CANVAS_LIGHT,
        _ => CANVAS_DARK,
    };
    let active = normalize_hex(reader.and_then(|r| r.get("backgroundColor")), active_fallback);
    let bag = reader.and_then(|r| r.get("themeBackgroundColors"));
    let dark = normalize_hex(
        bag.and_then(|b| b.get("dark")),
        if matches!(theme, Theme::Dark) {
            active.as_str()
        } else {
            CANVAS_DARK
        },
    );
    let light = normalize_hex(
        bag.and_then(|b| b.get("light")),
        if matches!(theme, Theme::Light) {
            active.as_str()
        } else {
            CANVAS_LIGHT
        },
    );
    let mut colors = ThemeBackgroundColors { dark, light };
    // Match frontend alignCanvas: active stock opposite-theme → snap to theme default.
    let active_lower = active.to_ascii_lowercase();
    let stock = active_lower == CANVAS_DARK
        || active_lower == CANVAS_LIGHT
        || active_lower == "#f3f3f3";
    let theme_default = match theme {
        Theme::Light => CANVAS_LIGHT,
        _ => CANVAS_DARK,
    };
    if stock && active_lower != theme_default {
        match theme {
            Theme::Light => colors.light = CANVAS_LIGHT.to_string(),
            _ => colors.dark = CANVAS_DARK.to_string(),
        }
    }
    // Both slots collapsed to one stock color → restore defaults.
    if colors.dark == colors.light
        && (colors.dark == CANVAS_DARK
            || colors.dark == CANVAS_LIGHT
            || colors.dark == "#f3f3f3")
    {
        colors.dark = CANVAS_DARK.to_string();
        colors.light = CANVAS_LIGHT.to_string();
    }
    colors
}

fn load_boot_prefs(app: &AppHandle) -> BootPrefs {
    let fallback = BootPrefs {
        window: None,
        theme: Theme::Dark,
        background_color: CANVAS_DARK.to_string(),
        theme_background_colors: ThemeBackgroundColors {
            dark: CANVAS_DARK.to_string(),
            light: CANVAS_LIGHT.to_string(),
        },
    };
    let path = match app_cache::reader_store_path(app) {
        Ok(path) => path,
        Err(_) => return fallback,
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return fallback,
    };
    let root: Value = match serde_json::from_slice(&bytes) {
        Ok(root) => root,
        Err(_) => return fallback,
    };
    let theme = parse_theme(root.get("theme"));
    let colors = resolve_canvas(theme, root.get("reader"));
    let background_color = match theme {
        Theme::Light => colors.light.clone(),
        _ => colors.dark.clone(),
    };
    let window = parse_window_state(root.get("readerWindow"));
    BootPrefs {
        window,
        theme,
        background_color,
        theme_background_colors: colors,
    }
}

fn parse_window_state(raw: Option<&Value>) -> Option<WindowState> {
    let state: WindowState = serde_json::from_value(raw?.clone()).ok()?;
    if !state.x.is_finite()
        || !state.y.is_finite()
        || !state.width.is_finite()
        || !state.height.is_finite()
    {
        return None;
    }
    Some(state)
}

fn read_store_root(app: &AppHandle) -> Option<Value> {
    let path = app_cache::reader_store_path(app).ok()?;
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn clamp_size(width: f64, height: f64, min_width: f64, min_height: f64) -> (f64, f64) {
    (width.max(min_width), height.max(min_height))
}

fn apply(window: &WebviewWindow, state: &WindowState) {
    apply_with_min(window, state, MIN_WIDTH, MIN_HEIGHT);
}

fn apply_with_min(window: &WebviewWindow, state: &WindowState, min_width: f64, min_height: f64) {
    let (width, height) = clamp_size(state.width, state.height, min_width, min_height);
    // Values in reader.json are logical (CSS) pixels — match the JS saver.
    let _ = window.set_size(LogicalSize::new(width, height));
    let _ = window.set_position(LogicalPosition::new(state.x, state.y));
    if state.maximized {
        let _ = window.maximize();
    }
}

/// Stop WebView2 from hijacking keys like F3 / Ctrl+F for Find-in-page.
#[cfg(windows)]
fn disable_browser_accelerator_keys(window: &WebviewWindow) {
    let _ = window.with_webview(|webview| {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
        use windows::core::Interface;

        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return;
            };
            let Ok(settings) = core.Settings() else {
                return;
            };
            if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
            }
        }
    });
}

/// Tauri loads the app ICO at `SM_CXICON` (32px @96DPI) then applies it via `WM_SETICON` as
/// `ICON_SMALL`. The title bar needs `SM_CXSMICON` (16px), so Windows downscales and the glyph
/// looks soft — unlike NW.js, which leaves the multi-size ICO to the shell.
///
/// Reload both sizes straight from the embedded resource with `LoadImageW` (no RGBA round-trip).
/// Call for every native window (main + secondary) after it is created.
#[cfg(windows)]
pub fn apply_native_window_icons(window: &WebviewWindow) {
    use windows::core::PCWSTR;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
        LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_SETICON,
    };

    // Same id `tauri-build` writes into resource.rc (`32512 ICON "…/icon.ico"`).
    const APP_ICON_RESOURCE_ID: usize = 32512;

    let Ok(hwnd) = window.hwnd() else {
        return;
    };

    unsafe {
        let Ok(module) = GetModuleHandleW(PCWSTR::null()) else {
            return;
        };
        let metric = |index| match GetSystemMetrics(index) {
            n if n > 0 => n,
            _ => 0,
        };
        let load = |cx, cy, fallback| {
            let (w, h) = if cx > 0 && cy > 0 {
                (cx, cy)
            } else {
                (fallback, fallback)
            };
            LoadImageW(
                Some(module.into()),
                PCWSTR(APP_ICON_RESOURCE_ID as *const u16),
                IMAGE_ICON,
                w,
                h,
                LR_DEFAULTCOLOR,
            )
            .ok()
        };

        if let Some(small) = load(metric(SM_CXSMICON), metric(SM_CYSMICON), 16) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(windows::Win32::Foundation::WPARAM(ICON_SMALL as usize)),
                Some(windows::Win32::Foundation::LPARAM(small.0 as isize)),
            );
        }
        if let Some(big) = load(metric(SM_CXICON), metric(SM_CYICON), 32) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(windows::Win32::Foundation::WPARAM(ICON_BIG as usize)),
                Some(windows::Win32::Foundation::LPARAM(big.0 as isize)),
            );
        }
    }
}

/// Inject `window.__SUPERMANGA_BOOT__` from `reader.json` and apply document chrome.
fn boot_inject_script(prefs: &BootPrefs) -> String {
    let theme = match prefs.theme {
        Theme::Light => "light",
        _ => "dark",
    };
    let boot = json!({
        "theme": theme,
        "backgroundColor": prefs.background_color,
        "themeBackgroundColors": {
            "dark": prefs.theme_background_colors.dark,
            "light": prefs.theme_background_colors.light,
        },
    });
    // serde_json produces safe JS object literals for our hex/theme strings.
    format!(
        r#"(function(){{var boot={boot};window.__SUPERMANGA_BOOT__=boot;var light=boot.theme==="light";document.documentElement.classList.toggle("theme-light",light);document.documentElement.style.colorScheme=boot.theme;document.documentElement.style.background=boot.backgroundColor;}})();"#,
        boot = boot
    )
}

fn inject_boot(window: &WebviewWindow, prefs: &BootPrefs) {
    let _ = window.eval(boot_inject_script(prefs));
}

/// Geometry + native chrome theme while still hidden. Visibility waits for
/// `reveal_main_window` (page-load Finished) so boot injection can land.
pub fn restore_and_show(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    #[cfg(windows)]
    disable_browser_accelerator_keys(&window);
    #[cfg(windows)]
    apply_native_window_icons(&window);
    let prefs = load_boot_prefs(app);
    // Must run while still hidden — tauri.conf defaults to Dark; JS setTheme is too late.
    let _ = window.set_theme(Some(prefs.theme));
    if let Some(ref state) = prefs.window {
        apply(&window, state);
    }
    // Best-effort early inject; reveal path repeats after navigation Finished.
    inject_boot(&window, &prefs);
}

/// Restore size/position for a named geometry key (`convertWindow`, `logWindow`, …).
pub fn restore_named_window(
    app: &AppHandle,
    window: &WebviewWindow,
    key: &str,
    min_width: f64,
    min_height: f64,
) {
    let Some(root) = read_store_root(app) else {
        return;
    };
    let Some(state) = parse_window_state(root.get(key)) else {
        return;
    };
    apply_with_min(window, &state, min_width, min_height);
}

/// After main navigation Finished: inject boot from `reader.json`, then show.
pub fn reveal_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let prefs = load_boot_prefs(app);
    inject_boot(&window, &prefs);
    if MAIN_REVEALED.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = window.show();
    let _ = window.set_focus();
}
