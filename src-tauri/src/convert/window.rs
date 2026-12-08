//! Convert UI entry points — actual window lives in a tool-process host.

use tauri::AppHandle;

use crate::tool_process::{self, CONVERT};

pub const CONVERT_WINDOW_LABEL: &str = CONVERT.window_label;

/// Spawn or focus the global convert tool process.
#[tauri::command]
pub async fn open_convert_window(
    _app: AppHandle,
    title: String,
    theme: Option<String>,
    locale: Option<String>,
) -> Result<(), String> {
    // Keep async: historically required for in-process WebviewWindowBuilder on Windows;
    // spawn/focus is cheap and stays off the sync IPC path.
    tool_process::open(&CONVERT, title, theme, locale)
}

#[tauri::command]
pub fn sync_convert_window_ui(
    _app: AppHandle,
    theme: Option<String>,
    locale: Option<String>,
    title: Option<String>,
) -> Result<(), String> {
    tool_process::sync_ui(
        &CONVERT,
        tool_process::ToolRequest {
            theme,
            locale,
            title,
            activate: false,
        },
    );
    Ok(())
}
