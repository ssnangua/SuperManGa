//! Cross-process wake signal + JSON request payload for tool hosts.

use std::fs;
use std::path::PathBuf;

use tauri::AppHandle;

use super::{ToolRequest, ToolSpec};

fn tool_ipc_dir(spec: &ToolSpec) -> PathBuf {
    crate::app_cache::ipc_subdir(&format!("tool-{}", spec.id))
}

fn request_path(spec: &ToolSpec) -> PathBuf {
    tool_ipc_dir(spec).join("request.json")
}

fn write_request(spec: &ToolSpec, req: &ToolRequest) -> Result<(), String> {
    let path = request_path(spec);
    let body = serde_json::to_vec(req).map_err(|err| err.to_string())?;
    fs::write(&path, body).map_err(|err| err.to_string())
}

fn take_request(spec: &ToolSpec) -> Option<ToolRequest> {
    let path = request_path(spec);
    let bytes = fs::read(&path).ok()?;
    let _ = fs::remove_file(&path);
    serde_json::from_slice(&bytes).ok()
}

/// Drain a request file left before the host wake endpoint was ready.
pub fn take_pending(spec: &ToolSpec) -> Option<ToolRequest> {
    take_request(spec)
}

/// Signal a running host. Returns false if no host appears to be listening.
pub fn signal(spec: &ToolSpec, req: &ToolRequest) -> bool {
    if write_request(spec, req).is_err() {
        return false;
    }
    platform_signal(spec)
}

/// Background listener: on wake, apply the latest request and focus the tool window.
pub fn start_listener(app: AppHandle, spec: ToolSpec) {
    std::thread::Builder::new()
        .name(format!("tool-wake-{}", spec.id))
        .spawn(move || {
            platform_listen_loop(app, spec);
        })
        .ok();
}

#[cfg(windows)]
fn wake_event_name(spec: &ToolSpec) -> String {
    format!("Local\\SuperManGa.Tool.{}.Wake", spec.singleton_key)
}

#[cfg(windows)]
fn platform_signal(spec: &ToolSpec) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};

    let wide: Vec<u16> = wake_event_name(spec)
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
fn platform_listen_loop(app: AppHandle, spec: ToolSpec) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        CreateEventW, ResetEvent, WaitForSingleObject, INFINITE,
    };

    let wide: Vec<u16> = wake_event_name(&spec)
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
        let req = take_request(&spec).unwrap_or_default();
        let app2 = app.clone();
        let spec2 = spec.clone();
        let _ = app.run_on_main_thread(move || {
            super::apply_from_request(&app2, &spec2, req);
        });
    }
    unsafe {
        let _ = CloseHandle(event);
    }
}

#[cfg(unix)]
fn socket_path(spec: &ToolSpec) -> PathBuf {
    crate::app_cache::ipc_unix_socket(&format!("tool-{}/wake.sock", spec.id))
}

#[cfg(unix)]
fn platform_signal(spec: &ToolSpec) -> bool {
    use std::os::unix::net::UnixDatagram;

    let path = socket_path(spec);
    let Ok(sock) = UnixDatagram::unbound() else {
        return false;
    };
    // Tiny datagram; payload is in the request file.
    sock.send_to(b"wake", &path).is_ok()
}

#[cfg(unix)]
fn platform_listen_loop(app: AppHandle, spec: ToolSpec) {
    use std::os::unix::net::UnixDatagram;

    let path = socket_path(&spec);
    let _ = fs::remove_file(&path);
    let Ok(sock) = UnixDatagram::bind(&path) else {
        return;
    };
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(3600)));
    let mut buf = [0u8; 64];
    loop {
        match sock.recv_from(&mut buf) {
            Ok(_) => {
                let req = take_request(&spec).unwrap_or_default();
                let app2 = app.clone();
                let spec2 = spec.clone();
                let _ = app.run_on_main_thread(move || {
                    super::apply_from_request(&app2, &spec2, req);
                });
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
    let _ = fs::remove_file(&path);
}

#[cfg(not(any(windows, unix)))]
fn platform_signal(_spec: &ToolSpec) -> bool {
    false
}

#[cfg(not(any(windows, unix)))]
fn platform_listen_loop(_app: AppHandle, _spec: ToolSpec) {}
