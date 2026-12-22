//! Global singleton tool processes (convert today; bookshelf later).
//!
//! Each tool runs as `SuperManGa --tool-<id> …` in its own OS process, guarded by a
//! named mutex / flock. Reader processes never embed the tool webview — they call
//! [`open`] which focuses an existing tool process or spawns one.
//!
//! Wake IPC: client writes a JSON request file then signals the host (Windows named
//! event / Unix datagram socket). Host applies focus + optional theme/locale/title.

mod wake;

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Theme, WebviewUrl, WebviewWindowBuilder};

/// Static description of a tool process kind.
#[derive(Clone, Copy, Debug)]
pub struct ToolSpec {
    /// Short id (`convert`, future `bookshelf`, …).
    pub id: &'static str,
    /// CLI flag, e.g. `--tool-convert`.
    pub cli_flag: &'static str,
    /// Windows mutex / Unix lock basename fragment.
    pub singleton_key: &'static str,
    /// Tauri window label inside the tool process.
    pub window_label: &'static str,
    /// Frontend entry under the app dist root.
    pub html: &'static str,
    pub default_title: &'static str,
    pub width: f64,
    pub height: f64,
    pub min_width: f64,
    pub min_height: f64,
}

pub const CONVERT: ToolSpec = ToolSpec {
    id: "convert",
    cli_flag: "--tool-convert",
    singleton_key: "Convert",
    window_label: "convert",
    html: "convert.html",
    default_title: "Batch Convert to .cbz",
    width: 720.0,
    height: 480.0,
    min_width: 480.0,
    min_height: 320.0,
};

/// Registry for CLI parsing and future tools (bookshelf, …).
pub const ALL: &[ToolSpec] = &[CONVERT];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToolRequest {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub locale: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    /// When true, unminimize / show / focus the tool window (user-initiated open).
    /// Theme/locale sync from other readers must leave this false.
    #[serde(default)]
    pub activate: bool,
}

static TOOL_MODE_ID: OnceLock<&'static str> = OnceLock::new();

/// When this process was launched as a tool host, returns that spec.
pub fn current_tool() -> Option<&'static ToolSpec> {
    let id = TOOL_MODE_ID.get()?;
    ALL.iter().find(|tool| tool.id == *id)
}

fn set_current_tool(spec: ToolSpec) {
    let _ = TOOL_MODE_ID.set(spec.id);
}

/// Parse argv for `--tool-<id>` (and optional `--tool-theme` / `--tool-title` / `--tool-locale`).
pub fn take_launch_tool() -> Option<(ToolSpec, ToolRequest)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut tool: Option<ToolSpec> = None;
    let mut req = ToolRequest::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(spec) = ALL.iter().copied().find(|t| t.cli_flag == arg) {
            tool = Some(spec);
            i += 1;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--tool-theme=") {
            req.theme = Some(value.to_string());
            i += 1;
            continue;
        }
        if arg == "--tool-theme" {
            if let Some(value) = args.get(i + 1) {
                req.theme = Some(value.clone());
                i += 2;
                continue;
            }
        }
        if let Some(value) = arg.strip_prefix("--tool-title=") {
            req.title = Some(value.to_string());
            i += 1;
            continue;
        }
        if arg == "--tool-title" {
            if let Some(value) = args.get(i + 1) {
                req.title = Some(value.clone());
                i += 2;
                continue;
            }
        }
        if let Some(value) = arg.strip_prefix("--tool-locale=") {
            req.locale = Some(value.to_string());
            i += 1;
            continue;
        }
        if arg == "--tool-locale" {
            if let Some(value) = args.get(i + 1) {
                req.locale = Some(value.clone());
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    tool.map(|spec| (spec, req))
}

pub enum Bootstrap {
    /// Another host was already running; we signaled it — caller should exit.
    ExitAfterActivate,
    /// This process is the tool host.
    Run(ToolSpec, ToolRequest),
}

/// Claim singleton or activate the existing host. Call before building UI.
pub fn bootstrap_from_args() -> Option<Bootstrap> {
    let (spec, req) = take_launch_tool()?;
    if claim_singleton(&spec) {
        set_current_tool(spec);
        Some(Bootstrap::Run(spec, req))
    } else {
        let _ = wake::signal(&spec, &req);
        Some(Bootstrap::ExitAfterActivate)
    }
}

/// Reader-side: focus existing tool process or spawn one.
pub fn open(
    spec: &ToolSpec,
    title: String,
    theme: Option<String>,
    locale: Option<String>,
) -> Result<(), String> {
    let req = ToolRequest {
        theme,
        locale,
        title: if title.is_empty() {
            None
        } else {
            Some(title)
        },
        activate: true,
    };
    if wake::signal(spec, &req) {
        return Ok(());
    }
    spawn(spec, &req)?;
    // Host may still be creating the wake endpoint — retry briefly, do not spawn again.
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        if wake::signal(spec, &req) {
            return Ok(());
        }
    }
    Ok(())
}

/// Best-effort UI sync to a running tool process (no-op if not running).
/// Does not steal focus or rewrite the title unless the request sets them.
pub fn sync_ui(spec: &ToolSpec, mut req: ToolRequest) {
    req.activate = false;
    let _ = wake::signal(spec, &req);
}

fn spawn(spec: &ToolSpec, req: &ToolRequest) -> Result<(), String> {
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let mut args: Vec<String> = vec![spec.cli_flag.to_string()];
    if let Some(theme) = req.theme.as_deref().filter(|v| !v.is_empty()) {
        args.push("--tool-theme".into());
        args.push(theme.to_string());
    }
    if let Some(title) = req.title.as_deref().filter(|v| !v.is_empty()) {
        args.push("--tool-title".into());
        args.push(title.to_string());
    }
    if let Some(locale) = req.locale.as_deref().filter(|v| !v.is_empty()) {
        args.push("--tool-locale".into());
        args.push(locale.to_string());
    }

    // Packaged .app: force a new instance via Launch Services (same as reader secondary).
    #[cfg(target_os = "macos")]
    {
        if let Some(app_bundle) = exe.ancestors().find(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        }) {
            Command::new("open")
                .arg("-n")
                .arg(app_bundle)
                .arg("--args")
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|err| err.to_string())?;
            return Ok(());
        }
    }

    Command::new(&exe)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn parse_theme(theme: Option<&str>) -> Theme {
    match theme.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("light") => Theme::Light,
        _ => Theme::Dark,
    }
}

/// Create the tool window inside a tool-host process (main stays hidden / closed).
pub fn create_host_window(app: &AppHandle, spec: &ToolSpec, req: &ToolRequest) -> Result<(), String> {
    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(spec.default_title)
        .to_string();
    let theme = parse_theme(req.theme.as_deref());

    if let Some(existing) = app.get_webview_window(spec.window_label) {
        apply_request(&existing, req);
        return Ok(());
    }

    // Accept wake signals before the webview finishes loading.
    wake::start_listener(app.clone(), *spec);

    let mut builder = WebviewWindowBuilder::new(app, spec.window_label, WebviewUrl::App(spec.html.into()))
        .title(title)
        .inner_size(spec.width, spec.height)
        .min_inner_size(spec.min_width, spec.min_height)
        .resizable(true)
        .decorations(true)
        .focused(true)
        .visible(false)
        .theme(Some(theme));
    // Convert defaults to always-on-top; the UI can turn it off and persist the choice.
    if spec.id == CONVERT.id {
        builder = builder.always_on_top(true);
    }
    let window = builder
        .initialization_script(crate::window_state::ui_boot_script(app))
        .build()
        .map_err(|err| err.to_string())?;
    crate::window_state::restore_named_window(
        app,
        &window,
        "convertWindow",
        spec.min_width,
        spec.min_height,
    );
    #[cfg(windows)]
    crate::window_state::apply_native_window_icons(&window);
    let _ = window.show();
    let _ = window.set_focus();

    if req.locale.is_some() || req.theme.is_some() {
        let _ = window.emit(
            "app-ui-sync",
            serde_json::json!({
                "theme": req.theme,
                "locale": req.locale,
            }),
        );
    }

    // Apply a request left by a client that raced before the wake endpoint existed.
    if let Some(pending) = wake::take_pending(spec) {
        apply_from_request(app, spec, pending);
    }
    Ok(())
}

fn apply_request(window: &tauri::WebviewWindow, req: &ToolRequest) {
    if req.activate {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    if let Some(theme) = req.theme.as_deref().filter(|v| !v.trim().is_empty()) {
        let _ = window.set_theme(Some(parse_theme(Some(theme))));
    }
    if let Some(title) = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let _ = window.set_title(title);
    }
    if req.locale.is_some() || req.theme.is_some() {
        let _ = window.emit(
            "app-ui-sync",
            serde_json::json!({
                "theme": req.theme,
                "locale": req.locale,
            }),
        );
    }
}

pub(crate) fn apply_from_request(app: &AppHandle, spec: &ToolSpec, req: ToolRequest) {
    let Some(window) = app.get_webview_window(spec.window_label) else {
        return;
    };
    apply_request(&window, &req);
}

fn claim_singleton(spec: &ToolSpec) -> bool {
    #[cfg(windows)]
    {
        use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;

        // Keep the owning handle alive for the process lifetime (OS releases on exit).
        // One tool host process = one mutex; pointer stash mirrors instance.rs.
        static HOLD: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

        let name = format!("Local\\SuperManGa.Tool.{}", spec.singleton_key);
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let created = unsafe { CreateMutexW(None, true, PCWSTR(wide.as_ptr())) };
        match created {
            Ok(handle) => {
                let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
                if already {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    false
                } else {
                    HOLD.store(handle.0, SeqCst);
                    true
                }
            }
            Err(_) => true,
        }
    }
    #[cfg(unix)]
    {
        use std::fs::OpenOptions;
        use std::os::fd::AsRawFd;
        use std::sync::Mutex;

        static HOLDS: OnceLock<Mutex<Vec<std::fs::File>>> = OnceLock::new();

        let path = crate::app_cache::ipc_subdir(&format!("tool-{}", spec.id)).join("host.lock");
        let file = match OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
        {
            Ok(file) => file,
            Err(_) => return true,
        };
        let locked = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        if locked {
            HOLDS
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .map(|mut guard| guard.push(file))
                .ok();
            true
        } else {
            false
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = spec;
        true
    }
}
