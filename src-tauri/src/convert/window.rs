use tauri::{AppHandle, Emitter, Manager, Theme, WebviewUrl, WebviewWindowBuilder};

pub const CONVERT_WINDOW_LABEL: &str = "convert";

fn parse_theme(theme: Option<&str>) -> Theme {
    match theme.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("light") => Theme::Light,
        _ => Theme::Dark,
    }
}

/// App-wide singleton convert window (not per-reader like log-{owner}).
#[tauri::command]
pub async fn open_convert_window(
    app: AppHandle,
    title: String,
    theme: Option<String>,
) -> Result<(), String> {
    let native_theme = parse_theme(theme.as_deref());
    if let Some(existing) = app.get_webview_window(CONVERT_WINDOW_LABEL) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        let _ = existing.set_theme(Some(native_theme));
        if !title.is_empty() {
            let _ = existing.set_title(&title);
        }
        return Ok(());
    }

    let title = if title.is_empty() {
        "Batch Convert to .cbz".to_string()
    } else {
        title
    };

    let window = WebviewWindowBuilder::new(
        &app,
        CONVERT_WINDOW_LABEL,
        WebviewUrl::App("convert.html".into()),
    )
    .title(title)
    .inner_size(720.0, 480.0)
    .min_inner_size(480.0, 320.0)
    .resizable(true)
    .decorations(true)
    .focused(true)
    .visible(true)
    .theme(Some(native_theme))
    .build()
    .map_err(|err| err.to_string())?;
    #[cfg(windows)]
    crate::window_state::apply_native_window_icons(&window);
    Ok(())
}

#[tauri::command]
pub fn sync_convert_window_ui(
    app: AppHandle,
    theme: Option<String>,
    locale: Option<String>,
    title: Option<String>,
) -> Result<(), String> {
    let Some(window) = app.get_webview_window(CONVERT_WINDOW_LABEL) else {
        return Ok(());
    };
    if let Some(ref theme) = theme {
        let _ = window.set_theme(Some(parse_theme(Some(theme))));
    }
    if let Some(title) = title {
        if !title.is_empty() {
            let _ = window.set_title(&title);
        }
    }
    if theme.is_some() || locale.is_some() {
        let _ = window.emit(
            "app-ui-sync",
            serde_json::json!({
                "theme": theme,
                "locale": locale,
            }),
        );
    }
    Ok(())
}
