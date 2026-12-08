//! Cross-process UI / settings sync between reader instances.
//!
//! Event-driven (not polling): writer drops a JSON payload then signals each
//! registered peer (Windows named event / Unix datagram). Idle cost is one
//! blocked waiter thread per reader process.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

const BUS_DIR_NAME: &str = "ui";
const PAYLOAD_NAME: &str = "payload.json";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UiBusPayload {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub locale: Option<String>,
    /// When true, peers should reload shared settings (and locale) from disk.
    #[serde(default)]
    pub settings_changed: Option<bool>,
    #[serde(default)]
    pub origin_pid: u32,
}

static LISTENING: AtomicBool = AtomicBool::new(false);

fn bus_dir() -> PathBuf {
    crate::app_cache::ipc_subdir(BUS_DIR_NAME)
}

fn payload_path() -> PathBuf {
    bus_dir().join(PAYLOAD_NAME)
}

fn listeners_dir() -> PathBuf {
    bus_dir().join("listeners")
}

fn ensure_dirs() -> Result<(), String> {
    fs::create_dir_all(listeners_dir()).map_err(|err| err.to_string())
}

fn marker_path(pid: u32) -> PathBuf {
    listeners_dir().join(pid.to_string())
}

fn list_peer_pids() -> Vec<u32> {
    let Ok(entries) = fs::read_dir(listeners_dir()) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
        })
        .collect()
}

fn write_payload(payload: &UiBusPayload) -> Result<(), String> {
    ensure_dirs()?;
    let body = serde_json::to_vec(payload).map_err(|err| err.to_string())?;
    fs::write(payload_path(), body).map_err(|err| err.to_string())
}

fn read_payload() -> Option<UiBusPayload> {
    let bytes = fs::read(payload_path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn register_self() -> Result<u32, String> {
    ensure_dirs()?;
    let pid = std::process::id();
    fs::write(marker_path(pid), []).map_err(|err| err.to_string())?;
    Ok(pid)
}

fn unregister_self(pid: u32) {
    let _ = fs::remove_file(marker_path(pid));
    #[cfg(unix)]
    {
        let _ = fs::remove_file(socket_path(pid));
    }
}

/// Start the peer listener once per reader process (not tool hosts).
pub fn start_listener(app: AppHandle) {
    if LISTENING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("ui-bus".into())
        .spawn(move || {
            let Ok(pid) = register_self() else {
                LISTENING.store(false, Ordering::SeqCst);
                return;
            };
            platform_listen_loop(app, pid);
            unregister_self(pid);
            LISTENING.store(false, Ordering::SeqCst);
        })
        .ok();
}

/// Push theme/locale/settings-changed to other reader processes (best-effort).
#[tauri::command]
pub fn broadcast_reader_ui_sync(
    theme: Option<String>,
    locale: Option<String>,
    settings_changed: Option<bool>,
) -> Result<(), String> {
    let origin_pid = std::process::id();
    let payload = UiBusPayload {
        theme,
        locale,
        settings_changed,
        origin_pid,
    };
    write_payload(&payload)?;
    for peer in list_peer_pids() {
        if peer == origin_pid {
            continue;
        }
        if !platform_signal(peer) {
            // Stale marker from a crashed reader.
            let _ = fs::remove_file(marker_path(peer));
            #[cfg(unix)]
            {
                let _ = fs::remove_file(socket_path(peer));
            }
        }
    }
    Ok(())
}

fn apply_payload(app: &AppHandle, payload: UiBusPayload) {
    if payload.origin_pid == std::process::id() {
        return;
    }
    if payload.theme.is_none() && payload.locale.is_none() && payload.settings_changed.is_none() {
        return;
    }
    let _ = app.emit(
        "app-ui-sync",
        serde_json::json!({
            "theme": payload.theme,
            "locale": payload.locale,
            "settingsChanged": payload.settings_changed,
        }),
    );
}

#[cfg(windows)]
fn wake_event_name(pid: u32) -> String {
    format!("Local\\SuperManGa.UiBus.{pid}")
}

#[cfg(windows)]
fn platform_signal(pid: u32) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};

    let wide: Vec<u16> = wake_event_name(pid)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(handle) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(wide.as_ptr())) })
    else {
        return false;
    };
    let ok = unsafe { SetEvent(handle) }.is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    ok
}

#[cfg(windows)]
fn platform_listen_loop(app: AppHandle, pid: u32) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, WaitForSingleObject, INFINITE,
    };

    let wide: Vec<u16> = wake_event_name(pid)
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let Ok(event) = (unsafe { CreateEventW(None, true, false, PCWSTR(wide.as_ptr())) }) else {
        return;
    };
    loop {
        let wait = unsafe { WaitForSingleObject(event, INFINITE) };
        if wait != WAIT_OBJECT_0 {
            break;
        }
        let _ = unsafe { ResetEvent(event) };
        if let Some(payload) = read_payload() {
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || {
                apply_payload(&app2, payload);
            });
        }
    }
    unsafe {
        let _ = CloseHandle(event);
    }
}

#[cfg(unix)]
fn socket_path(pid: u32) -> PathBuf {
    crate::app_cache::ipc_unix_socket(&format!("ui/{pid}.sock"))
}

#[cfg(unix)]
fn platform_signal(pid: u32) -> bool {
    use std::os::unix::net::UnixDatagram;

    let path = socket_path(pid);
    let Ok(sock) = UnixDatagram::unbound() else {
        return false;
    };
    sock.send_to(b"wake", &path).is_ok()
}

#[cfg(unix)]
fn platform_listen_loop(app: AppHandle, pid: u32) {
    use std::os::unix::net::UnixDatagram;

    let path = socket_path(pid);
    let _ = fs::remove_file(&path);
    let Ok(sock) = UnixDatagram::bind(&path) else {
        return;
    };
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(3600)));
    let mut buf = [0u8; 64];
    loop {
        match sock.recv_from(&mut buf) {
            Ok(_) => {
                if let Some(payload) = read_payload() {
                    let app2 = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        apply_payload(&app2, payload);
                    });
                }
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(_) => break,
        }
    }
}

#[cfg(not(any(windows, unix)))]
fn platform_signal(_pid: u32) -> bool {
    false
}

#[cfg(not(any(windows, unix)))]
fn platform_listen_loop(_app: AppHandle, _pid: u32) {}
