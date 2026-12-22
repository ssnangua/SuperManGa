//! GitHub Releases update check, plus Windows NSIS in-app download / install.
//!
//! Portable zip, macOS, and Linux only notify and open the release page.
//! An installed Windows build (uninstall.exe next to the exe) can download the
//! setup exe and run a silent/passive update, matching ColorTxt's flow.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::http::{self, NetworkConfig};

const RELEASES_LATEST_API: &str =
    "https://api.github.com/repos/ssnangua/SuperManGa/releases/latest";
const RELEASES_LATEST_URL: &str =
    "https://github.com/ssnangua/SuperManGa/releases/latest";
const PROGRESS_EVENT: &str = "app-update-progress";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub update_available: bool,
    pub current_version: String,
    pub latest_version: String,
    pub html_url: String,
    /// True when this process can download and install the Windows setup exe.
    pub in_app_update: bool,
    pub installer_url: Option<String>,
    pub installer_name: Option<String>,
    pub installer_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateKind {
    pub windows: bool,
    pub installed: bool,
    pub in_app_update: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadProgress {
    pub percent: u32,
    pub transferred: u64,
    pub total: u64,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}

#[derive(Clone)]
struct PendingInstaller {
    path: PathBuf,
}

static PENDING: Mutex<Option<PendingInstaller>> = Mutex::new(None);
static LAST_INSTALLER: Mutex<Option<LastInstaller>> = Mutex::new(None);

#[derive(Clone)]
struct LastInstaller {
    url: String,
    name: String,
    bytes: Option<u64>,
}

fn strip_v(version: &str) -> &str {
    version.trim().trim_start_matches(['v', 'V'])
}

/// Compare dotted numeric versions; returns true when `remote` is strictly newer than `local`.
fn is_newer(remote: &str, local: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        strip_v(s)
            .split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.parse::<u64>().ok())
            .collect()
    };
    let a = parse(remote);
    let b = parse(local);
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// NSIS install drops `uninstall.exe` next to the main binary. Portable zip does not.
pub fn is_windows_installed() -> bool {
    #[cfg(windows)]
    {
        if cfg!(debug_assertions) {
            return false;
        }
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        exe.parent()
            .map(|dir| dir.join("uninstall.exe").is_file())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn can_in_app_update() -> bool {
    cfg!(windows) && !cfg!(debug_assertions) && is_windows_installed()
}

fn pick_installer_asset(assets: &[GithubAsset]) -> Option<&GithubAsset> {
    let scored = |name: &str| -> i32 {
        let n = name.to_ascii_lowercase();
        if !n.ends_with(".exe") {
            return 0;
        }
        if n.contains("portable") {
            return 0;
        }
        let setup = n.contains("setup") || n.contains("install");
        if !setup {
            return 0;
        }
        let mut score = 1;
        if n.contains("windows") {
            score += 2;
        }
        if n.contains("x64") {
            score += 1;
        }
        if n.contains("windows-x64-setup") {
            score += 4;
        }
        score
    };
    assets
        .iter()
        .filter(|asset| scored(&asset.name) > 0)
        .max_by_key(|asset| scored(&asset.name))
}

fn check_app_update_sync(network: Option<NetworkConfig>) -> Result<UpdateCheckResult, String> {
    if let Some(cfg) = network {
        http::set_network_config(cfg);
    }
    let current = env!("APP_VERSION").to_string();
    // Keep this short: startup checks must fail fast on bad networks.
    let agent = http::agent_for_url(RELEASES_LATEST_API, Duration::from_secs(8))?;
    let response = agent
        .get(RELEASES_LATEST_API)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", &format!("supermanga/{current}"))
        .set("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|err| err.to_string())?;
    let status = response.status();
    if status == 404 {
        remember_installer(None);
        return Ok(UpdateCheckResult {
            update_available: false,
            current_version: current.clone(),
            latest_version: current,
            html_url: RELEASES_LATEST_URL.to_string(),
            in_app_update: false,
            installer_url: None,
            installer_name: None,
            installer_bytes: None,
        });
    }
    if !(200..300).contains(&status) {
        return Err(format!("GitHub API HTTP {status}"));
    }
    let body = response.into_string().map_err(|err| err.to_string())?;
    let release: GithubRelease =
        serde_json::from_str(&body).map_err(|err| err.to_string())?;
    let latest = strip_v(&release.tag_name).to_string();
    let html_url = release
        .html_url
        .filter(|u: &String| !u.trim().is_empty())
        .unwrap_or_else(|| RELEASES_LATEST_URL.to_string());
    let update_available = is_newer(&latest, &current);
    let installer = pick_installer_asset(&release.assets);
    let in_app_update = update_available && can_in_app_update() && installer.is_some();
    if in_app_update {
        if let Some(asset) = installer {
            remember_installer(Some(LastInstaller {
                url: asset.browser_download_url.clone(),
                name: asset.name.clone(),
                bytes: asset.size,
            }));
        }
    } else {
        remember_installer(None);
    }
    Ok(UpdateCheckResult {
        update_available,
        current_version: current,
        latest_version: latest,
        html_url,
        in_app_update,
        installer_url: installer.map(|a| a.browser_download_url.clone()),
        installer_name: installer.map(|a| a.name.clone()),
        installer_bytes: installer.and_then(|a| a.size),
    })
}

fn remember_installer(value: Option<LastInstaller>) {
    if let Ok(mut slot) = LAST_INSTALLER.lock() {
        *slot = value;
    }
}

fn pending_slot() -> std::sync::MutexGuard<'static, Option<PendingInstaller>> {
    PENDING.lock().unwrap_or_else(|err| err.into_inner())
}

fn update_temp_dir() -> PathBuf {
    std::env::temp_dir().join("supermanga-update")
}

fn looks_like_pe(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic).is_ok() && magic == *b"MZ"
}

fn download_installer_sync(
    app: &AppHandle,
    network: Option<NetworkConfig>,
) -> Result<String, String> {
    if !can_in_app_update() {
        return Err("in-app update is only available for the installed Windows build".into());
    }
    if let Some(cfg) = network {
        http::set_network_config(cfg);
    }
    let last = LAST_INSTALLER
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone()
        .ok_or_else(|| "no installer asset from the last update check".to_string())?;
    let url = last.url;
    let name = last.name;
    let expected_size = last.bytes;

    let dir = update_temp_dir();
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let dest = dir.join(&name);
    let part = dest.with_extension("exe.part");

    let agent = http::agent_for_url(&url, Duration::from_secs(30 * 60))?;
    let current = env!("APP_VERSION");
    let response = agent
        .get(&url)
        .set("User-Agent", &format!("supermanga/{current}"))
        .call()
        .map_err(|err| format!("download failed: {err}"))?;
    let status = response.status();
    if !(200..300).contains(&status) {
        return Err(format!("download HTTP {status}"));
    }
    let header_total = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let total = header_total.or(expected_size).unwrap_or(0);

    let mut reader = response.into_reader();
    let mut file = File::create(&part).map_err(|err| err.to_string())?;
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let mut last_emit = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|err| err.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|err| err.to_string())?;
        done += n as u64;
        let crossed_percent = if total > 0 {
            let prev = ((last_emit.min(total) as f64 / total as f64) * 100.0).floor() as u32;
            let curr = ((done.min(total) as f64 / total as f64) * 100.0).floor() as u32;
            curr > prev
        } else {
            false
        };
        if done - last_emit >= 256 * 1024 || crossed_percent || (total > 0 && done >= total) {
            last_emit = done;
            let percent = if total > 0 {
                ((done.min(total) as f64 / total as f64) * 100.0).round() as u32
            } else {
                0
            };
            let _ = app.emit(
                PROGRESS_EVENT,
                UpdateDownloadProgress {
                    percent: percent.min(100),
                    transferred: done,
                    total,
                },
            );
        }
    }
    file.flush().map_err(|err| err.to_string())?;
    drop(file);

    if let Some(expected) = expected_size {
        if expected > 0 && done != expected {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "download size mismatch: expected {expected} bytes, got {done}"
            ));
        }
    }
    if dest.exists() {
        fs::remove_file(&dest).map_err(|err| err.to_string())?;
    }
    fs::rename(&part, &dest).map_err(|err| err.to_string())?;
    if !looks_like_pe(&dest) {
        let _ = fs::remove_file(&dest);
        return Err("downloaded file is not a Windows installer".into());
    }
    let meta = fs::metadata(&dest).map_err(|err| err.to_string())?;
    if meta.len() < 1_000_000 {
        let _ = fs::remove_file(&dest);
        return Err("downloaded installer is too small".into());
    }

    *pending_slot() = Some(PendingInstaller { path: dest });
    let _ = app.emit(
        PROGRESS_EVENT,
        UpdateDownloadProgress {
            percent: 100,
            transferred: done,
            total: total.max(done),
        },
    );
    Ok(name)
}

fn close_other_app_processes() {
    #[cfg(windows)]
    {
        let pid = std::process::id();
        let exe_name = std::env::current_exe()
            .ok()
            .and_then(|p| {
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "SuperManGa.exe".into());
        let filter = format!("PID ne {pid}");
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/IM", &exe_name, "/FI", &filter])
            .status();
        if !exe_name.eq_ignore_ascii_case("SuperManGa.exe") {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/IM", "SuperManGa.exe", "/FI", &filter])
                .status();
        }
        if !exe_name.eq_ignore_ascii_case("supermanga.exe") {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/IM", "supermanga.exe", "/FI", &filter])
                .status();
        }
    }
}

fn launch_installer(path: &Path, relaunch: bool) -> Result<(), String> {
    if !path.is_file() {
        return Err("installer is missing".into());
    }
    close_other_app_processes();
    let mut cmd = std::process::Command::new(path);
    // Passive update: progress UI, no wizard. /R relaunches after silent/passive install.
    cmd.args(["/P", "/UPDATE"]);
    if relaunch {
        cmd.arg("/R");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
        .map_err(|err| format!("failed to start installer: {err}"))?;
    Ok(())
}

/// Launch a previously downloaded installer. `relaunch` matches “quit and install”.
pub fn install_pending(app: &AppHandle, relaunch: bool) -> Result<(), String> {
    if !can_in_app_update() {
        return Err("in-app update is only available for the installed Windows build".into());
    }
    let pending = pending_slot()
        .clone()
        .ok_or_else(|| "no downloaded update to install".to_string())?;
    launch_installer(&pending.path, relaunch)?;
    *pending_slot() = None;
    app.exit(0);
    Ok(())
}

/// ColorTxt-style: if an update was downloaded and the user chose Later, install on quit.
pub fn install_pending_on_quit() {
    if !can_in_app_update() {
        return;
    }
    let pending = pending_slot().clone();
    let Some(pending) = pending else {
        return;
    };
    if launch_installer(&pending.path, false).is_ok() {
        *pending_slot() = None;
    }
}

/// Async so ureq cannot block the UI/main thread when DNS/proxy hangs.
#[tauri::command]
pub async fn check_app_update(network: Option<NetworkConfig>) -> Result<UpdateCheckResult, String> {
    tauri::async_runtime::spawn_blocking(move || check_app_update_sync(network))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn app_update_kind() -> AppUpdateKind {
    AppUpdateKind {
        windows: cfg!(windows),
        installed: is_windows_installed(),
        in_app_update: can_in_app_update(),
    }
}

#[tauri::command]
pub async fn download_app_update(
    app: AppHandle,
    network: Option<NetworkConfig>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || download_installer_sync(&app, network))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn install_app_update(app: AppHandle) -> Result<(), String> {
    install_pending(&app, true)
}

#[tauri::command]
pub fn pending_app_update() -> bool {
    pending_slot()
        .as_ref()
        .is_some_and(|p| p.path.is_file())
}

#[cfg(test)]
mod tests {
    use super::{is_newer, pick_installer_asset, GithubAsset};

    #[test]
    fn compares_semver_like() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(is_newer("0.1.1", "0.1.0"));
    }

    #[test]
    fn picks_windows_setup_asset() {
        let assets = vec![
            GithubAsset {
                name: "SuperManGa-1.4.0-windows-x64.zip".into(),
                browser_download_url: "https://example/zip".into(),
                size: Some(1),
            },
            GithubAsset {
                name: "SuperManGa-1.4.0-windows-x64-setup.exe".into(),
                browser_download_url: "https://example/setup".into(),
                size: Some(2),
            },
        ];
        let picked = pick_installer_asset(&assets).expect("setup");
        assert_eq!(picked.browser_download_url, "https://example/setup");
    }
}
