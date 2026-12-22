//! Unified application data root (settings + caches).
//!
//! Default (release):
//! - **Windows portable:** `<exe_dir>/SuperManGaData` when writable; else OS app data.
//! - **Windows installed / macOS / Linux:** `<os_app_data_dir>/SuperManGaData`
//!   (survives installer / .app / package upgrades).
//! Debug builds always use OS app data.
//!
//! Layout under the root:
//! - `reader.json`    theme / locale / passwordBook / app / reader / convert / *Window
//! - `history.json`   recent-open list (high churn)
//! - `comic-cache/`   archive extract / PDF render pages
//! - `cover-cache/`   book directory cover peeks
//! - `type-icon-cache/` shell filetype / folder icons for book directory names
//! - `convert-tmp/`   batch convert scratch (user-driven temp, migrates with data root)
//! - `data/`          versioned runtime / detector / OCR / neural packs + manifest.json
//! - `upscaled-cache/` neural upscale results
//! - `ocr-cache/`     per-page OCR result JSON
//! - `pdfium/`        pdfium native libraries
//!
//! Fixed OS app-data dir (not under the movable data root):
//! - `data-root.json` locator for a custom SuperManGaData path
//! - `ipc/`           cross-process wake files / Unix sockets (runtime)
//! - `secrets/`       translation API key file fallback (app-bound, not user library data)

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue};
use tauri::{AppHandle, Manager};

pub const DATA_DIR_NAME: &str = "SuperManGaData";
pub const DIR_COMIC: &str = "comic-cache";
pub const DIR_CONVERT: &str = "convert-tmp";
pub const DIR_DATA: &str = "data";
pub const DIR_UPSCALED: &str = "upscaled-cache";
pub const DIR_OCR_CACHE: &str = "ocr-cache";
pub const DIR_COVER: &str = "cover-cache";
pub const DIR_TYPE_ICON: &str = "type-icon-cache";
pub const DIR_PDFIUM: &str = "pdfium";
pub const DIR_IPC: &str = "ipc";
pub const STORE_FILE: &str = "reader.json";
pub const HISTORY_STORE_FILE: &str = "history.json";
pub const SECRETS_DIR: &str = "secrets";

/// Matches `tauri.conf.json` `identifier` (OS app-data folder name).
const APP_IDENTIFIER: &str = "dev.ssnangua.supermanga";

const ALL_SUBDIRS: &[&str] = &[
    DIR_COMIC,
    DIR_CONVERT,
    DIR_DATA,
    DIR_UPSCALED,
    DIR_OCR_CACHE,
    DIR_COVER,
    DIR_TYPE_ICON,
    DIR_PDFIUM,
];

const CONFIG_NAMES: &[&str] = &[STORE_FILE, HISTORY_STORE_FILE];
pub const LOCATOR_FILE: &str = "data-root.json";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataRootState {
    /// Explicit custom data root. Empty/None → resolve default each launch.
    #[serde(default)]
    pub data_dir: Option<String>,
}

fn os_app_data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|err| err.to_string())
}

fn locator_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = os_app_data_dir(app)?;
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir.join(LOCATOR_FILE))
}

fn load_state(app: &AppHandle) -> DataRootState {
    let Ok(path) = locator_path(app) else {
        return DataRootState::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return DataRootState::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_state(app: &AppHandle, state: &DataRootState) -> Result<(), String> {
    let path = locator_path(app)?;
    let raw = serde_json::to_string_pretty(state).map_err(|err| err.to_string())?;
    fs::write(path, raw).map_err(|err| err.to_string())
}

fn custom_dir_raw(state: &DataRootState) -> Option<&str> {
    state
        .data_dir
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
}

#[cfg(target_os = "windows")]
fn dir_is_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".jmr-write-test");
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "windows")]
fn exe_parent_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|parent| parent.to_path_buf()))
}

/// Default data root for this launch (never persisted as a custom path).
pub fn default_root(app: &AppHandle) -> Result<PathBuf, String> {
    if cfg!(debug_assertions) {
        let dir = os_app_data_dir(app)?.join(DATA_DIR_NAME);
        fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
        return Ok(dir);
    }

    // Portable layout only on Windows. NSIS installs and macOS .app / Linux
    // packages replace the install tree on upgrade — keep data outside it.
    #[cfg(target_os = "windows")]
    {
        if !crate::update::is_windows_installed() {
            if let Some(parent) = exe_parent_dir() {
                let candidate = parent.join(DATA_DIR_NAME);
                if dir_is_writable(&candidate) {
                    return Ok(candidate);
                }
                crate::app_log::warn(
                    "data",
                    format!(
                        "exe-adjacent data dir not writable, falling back to OS app data: {}",
                        candidate.display()
                    ),
                );
            }
        }
    }

    let dir = os_app_data_dir(app)?.join(DATA_DIR_NAME);
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

fn root_from_state(app: &AppHandle, state: &DataRootState) -> Result<PathBuf, String> {
    if let Some(custom) = custom_dir_raw(state) {
        let path = PathBuf::from(custom);
        fs::create_dir_all(&path).map_err(|err| err.to_string())?;
        return Ok(path);
    }
    default_root(app)
}

pub fn resolve_root(app: &AppHandle) -> Result<PathBuf, String> {
    let state = load_state(app);
    root_from_state(app, &state)
}

/// Absolute path to `reader.json` inside the data root.
pub fn reader_store_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(resolve_root(app)?.join(STORE_FILE))
}

/// Absolute path to `history.json` inside the data root.
pub fn history_store_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(resolve_root(app)?.join(HISTORY_STORE_FILE))
}

/// Whether `reader.json` already exists. Startup reads must not create it.
#[tauri::command]
pub fn reader_store_exists(app: AppHandle) -> Result<bool, String> {
    Ok(reader_store_path(&app)?.is_file())
}

/// Whether `history.json` already exists. Startup reads must not create it.
#[tauri::command]
pub fn history_store_exists(app: AppHandle) -> Result<bool, String> {
    Ok(history_store_path(&app)?.is_file())
}

/// `{dataRoot}/{name}`, creating the directory.
pub fn subdir(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    let path = resolve_root(app)?.join(name);
    fs::create_dir_all(&path).map_err(|err| err.to_string())?;
    Ok(path)
}

#[cfg(unix)]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// OS app-data dir for this bundle id (no `AppHandle` — for early tool bootstrap / IPC).
pub fn os_app_data_dir_standalone() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join(APP_IDENTIFIER));
    }
    #[cfg(target_os = "macos")]
    {
        return home_dir().map(|h| h.join("Library/Application Support").join(APP_IDENTIFIER));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return Some(PathBuf::from(xdg).join(APP_IDENTIFIER));
        }
        return home_dir().map(|h| h.join(".local/share").join(APP_IDENTIFIER));
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

/// `{OS app data}/ipc` — next to `data-root.json`, not under the movable data root.
/// Runtime plumbing (reader/tool wake); independent of user-chosen SuperManGaData.
pub fn ipc_root() -> PathBuf {
    let path = os_app_data_dir_standalone()
        .unwrap_or_else(|| std::env::temp_dir().join(APP_IDENTIFIER))
        .join(DIR_IPC);
    let _ = fs::create_dir_all(&path);
    path
}

/// `{OS app data}/ipc/{name}`, creating the directory.
pub fn ipc_subdir(name: &str) -> PathBuf {
    let path = ipc_root().join(name);
    let _ = fs::create_dir_all(&path);
    path
}

/// `{OS app data}/secrets` — beside the locator; not migrated with SuperManGaData.
pub fn secrets_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let path = os_app_data_dir(app)?.join(SECRETS_DIR);
    fs::create_dir_all(&path).map_err(|err| err.to_string())?;
    Ok(path)
}

/// Unix domain socket path under `ipc/`, with a short `TMPDIR` fallback if `sun_path` is too long.
#[cfg(unix)]
pub fn ipc_unix_socket(relative: &str) -> PathBuf {
    let preferred = ipc_root().join(relative);
    // `sockaddr_un.sun_path` is commonly 104 bytes including the NUL terminator.
    const MAX_SOCK_PATH: usize = 100;
    if preferred.as_os_str().len() <= MAX_SOCK_PATH {
        if let Some(parent) = preferred.parent() {
            let _ = fs::create_dir_all(parent);
        }
        return preferred;
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in preferred.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    std::env::temp_dir().join(format!("sm-ipc-{hash:016x}.sock"))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|err| err.to_string())?;
    for entry in fs::read_dir(src).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let ty = entry.file_type().map_err(|err| err.to_string())?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &to)?;
        } else if ty.is_file() {
            if to.exists() {
                continue;
            }
            fs::copy(entry.path(), &to).map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

fn dir_nonempty(path: &Path) -> bool {
    fs::read_dir(path)
        .ok()
        .map(|mut it| it.next().is_some())
        .unwrap_or(false)
}

fn canonical_or(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    canonical_or(a) == canonical_or(b)
}

fn is_under(path: &Path, ancestor: &Path) -> bool {
    let path = canonical_or(path);
    let ancestor = canonical_or(ancestor);
    path.starts_with(&ancestor)
}

fn move_into(src: &Path, dst: &Path) {
    if !src.is_dir() || same_path(src, dst) {
        return;
    }
    if is_under(dst, src) {
        let _ = copy_dir_recursive(src, dst);
        return;
    }
    if let Err(err) = copy_dir_recursive(src, dst) {
        crate::app_log::warn(
            "data",
            format!(
                "migrate copy failed src={} dst={} err={err}",
                src.display(),
                dst.display()
            ),
        );
        return;
    }
    if let Err(err) = fs::remove_dir_all(src) {
        crate::app_log::warn(
            "data",
            format!("migrate remove failed src={} err={err}", src.display()),
        );
    }
}

fn move_file(src: &Path, dst: &Path) {
    if !src.is_file() || same_path(src, dst) {
        return;
    }
    if let Some(parent) = dst.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if dst.exists() {
        let _ = fs::remove_file(src);
        return;
    }
    if fs::rename(src, dst).is_err() {
        if fs::copy(src, dst).is_ok() {
            let _ = fs::remove_file(src);
        }
    }
}

fn remove_if_outside_root(path: &Path, root: &Path) {
    if !path.exists() || same_path(path, root) || is_under(path, root) {
        return;
    }
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

fn remember_custom(app: &AppHandle, path: Option<PathBuf>) -> Result<PathBuf, String> {
    let mut state = load_state(app);
    match path {
        None => {
            state.data_dir = None;
            save_state(app, &state)?;
            default_root(app)
        }
        Some(dest) => {
            fs::create_dir_all(&dest).map_err(|err| format!("invalid data dir: {err}"))?;
            if !dest.is_dir() {
                return Err("data path is not a directory".into());
            }
            let default = default_root(app)?;
            if same_path(&dest, &default) {
                state.data_dir = None;
                save_state(app, &state)?;
                return Ok(default);
            }
            state.data_dir = Some(dest.to_string_lossy().into_owned());
            save_state(app, &state)?;
            Ok(dest)
        }
    }
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            total += fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        } else if p.is_dir() {
            total += dir_size(&p);
        }
    }
    total
}

fn clear_named_subdir(app: &AppHandle, name: &str) -> Result<(), String> {
    let path = resolve_root(app)?.join(name);
    if path.is_dir() {
        fs::remove_dir_all(&path).map_err(|err| err.to_string())?;
    }
    fs::create_dir_all(&path).map_err(|err| err.to_string())?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirBytesStatus {
    pub bytes: u64,
}

#[tauri::command]
pub fn comic_cache_status(app: AppHandle) -> Result<DirBytesStatus, String> {
    let dir = resolve_root(&app)?.join(DIR_COMIC);
    Ok(DirBytesStatus {
        bytes: dir_size(&dir),
    })
}

#[tauri::command]
pub fn clear_comic_cache(app: AppHandle) -> Result<(), String> {
    clear_named_subdir(&app, DIR_COMIC)
}

pub fn cover_cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = resolve_root(app)?.join(DIR_COVER);
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

pub fn type_icon_cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = resolve_root(app)?.join(DIR_TYPE_ICON);
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

#[tauri::command]
pub fn cover_cache_status(app: AppHandle) -> Result<DirBytesStatus, String> {
    let dir = resolve_root(&app)?.join(DIR_COVER);
    Ok(DirBytesStatus {
        bytes: dir_size(&dir),
    })
}

#[tauri::command]
pub fn clear_cover_cache(app: AppHandle) -> Result<(), String> {
    clear_named_subdir(&app, DIR_COVER)
}

#[tauri::command]
pub fn ocr_cache_status(app: AppHandle) -> Result<DirBytesStatus, String> {
    let dir = resolve_root(&app)?.join(DIR_OCR_CACHE);
    Ok(DirBytesStatus {
        bytes: dir_size(&dir),
    })
}

#[tauri::command]
pub fn clear_ocr_cache(app: AppHandle) -> Result<(), String> {
    clear_named_subdir(&app, DIR_OCR_CACHE)
}

#[tauri::command]
pub fn get_cache_dir(app: AppHandle) -> Result<String, String> {
    Ok(resolve_root(&app)?.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn get_default_data_dir(app: AppHandle) -> Result<String, String> {
    Ok(default_root(&app)?.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn get_reader_store_path(app: AppHandle) -> Result<String, String> {
    Ok(reader_store_path(&app)?.to_string_lossy().into_owned())
}

fn read_json_object(path: &Path, label: &str) -> Result<Map<String, JsonValue>, String> {
    if !path.is_file() {
        return Ok(Map::new());
    }
    let bytes = fs::read(path).map_err(|err| err.to_string())?;
    if bytes.is_empty() {
        return Ok(Map::new());
    }
    let value: JsonValue = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    match value {
        JsonValue::Object(map) => Ok(map),
        _ => Err(format!("{label} root must be an object")),
    }
}

fn read_reader_json_object(path: &Path) -> Result<Map<String, JsonValue>, String> {
    read_json_object(path, "reader.json")
}

fn read_store_if_exists(path: &Path, label: &str) -> Result<Option<JsonValue>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(JsonValue::Object(read_json_object(path, label)?)))
}

fn atomic_write_reader_json(path: &Path, root: &Map<String, JsonValue>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let body = serde_json::to_vec_pretty(root).map_err(|err| err.to_string())?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp).map_err(|err| err.to_string())?;
        file.write_all(&body).map_err(|err| err.to_string())?;
        file.sync_all().ok();
    }
    fs::rename(&tmp, path).map_err(|err| err.to_string())
}

/// Cross-process mutex for every `reader.json` RMW.
fn with_reader_json_lock<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            CreateMutexW, ReleaseMutex, WaitForSingleObject, INFINITE,
        };

        static HOLD: OnceLock<Mutex<()>> = OnceLock::new();
        let _intra = HOLD
            .get_or_init(|| Mutex::new(()))
            .lock()
            .map_err(|_| "reader.json lock poisoned".to_string())?;

        let name = "Local\\SuperManGa.ReaderJson";
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
            .map_err(|err| err.to_string())?;
        let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
        if wait != WAIT_OBJECT_0 {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err("reader.json lock wait failed".into());
        }
        let result = f();
        unsafe {
            let _ = ReleaseMutex(handle);
            let _ = CloseHandle(handle);
        }
        return result;
    }
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        static HOLD: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();
        let mut guard = HOLD
            .get_or_init(|| Mutex::new(None))
            .lock()
            .map_err(|_| "reader.json lock poisoned".to_string())?;
        if guard.is_none() {
            let path = ipc_subdir("locks").join("reader-json.lock");
            let file = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&path)
                .map_err(|err| err.to_string())?;
            *guard = Some(file);
        }
        let file = guard.as_ref().ok_or("reader.json lock missing")?;
        let fd = file.as_raw_fd();
        let locked = unsafe { libc::flock(fd, libc::LOCK_EX) } == 0;
        if !locked {
            return Err("reader.json flock failed".into());
        }
        let result = f();
        unsafe {
            let _ = libc::flock(fd, libc::LOCK_UN);
        }
        return result;
    }
    #[cfg(not(any(windows, unix)))]
    {
        f()
    }
}

/// Acquire the cross-process `reader.json` lock (pair with [`unlock_reader_json`]).
#[tauri::command]
pub fn lock_reader_json() -> Result<(), String> {
    READER_JSON_GUARD.with(|cell| {
        if cell.borrow().is_some() {
            return Ok(());
        }
        #[cfg(windows)]
        {
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::WAIT_OBJECT_0;
            use windows::Win32::System::Threading::{
                CreateMutexW, WaitForSingleObject, INFINITE,
            };
            let name = "Local\\SuperManGa.ReaderJson";
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
                .map_err(|err| err.to_string())?;
            let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
            if wait != WAIT_OBJECT_0 {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(handle);
                }
                return Err("reader.json lock wait failed".into());
            }
            *cell.borrow_mut() = Some(ReaderJsonGuard::Windows(handle));
            return Ok(());
        }
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let path = ipc_subdir("locks").join("reader-json.lock");
            let file = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&path)
                .map_err(|err| err.to_string())?;
            let fd = file.as_raw_fd();
            if unsafe { libc::flock(fd, libc::LOCK_EX) } != 0 {
                return Err("reader.json flock failed".into());
            }
            *cell.borrow_mut() = Some(ReaderJsonGuard::Unix(file));
            return Ok(());
        }
        #[cfg(not(any(windows, unix)))]
        {
            *cell.borrow_mut() = Some(ReaderJsonGuard::Noop);
            Ok(())
        }
    })
}

/// Release the lock from [`lock_reader_json`].
#[tauri::command]
pub fn unlock_reader_json() -> Result<(), String> {
    READER_JSON_GUARD.with(|cell| {
        if let Some(guard) = cell.borrow_mut().take() {
            guard.release();
        }
        Ok(())
    })
}

enum ReaderJsonGuard {
    #[cfg(windows)]
    Windows(windows::Win32::Foundation::HANDLE),
    #[cfg(unix)]
    Unix(std::fs::File),
    #[cfg(not(any(windows, unix)))]
    Noop,
}

impl ReaderJsonGuard {
    fn release(self) {
        match self {
            #[cfg(windows)]
            Self::Windows(handle) => unsafe {
                let _ = windows::Win32::System::Threading::ReleaseMutex(handle);
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            },
            #[cfg(unix)]
            Self::Unix(file) => {
                use std::os::fd::AsRawFd;
                unsafe {
                    let _ = libc::flock(file.as_raw_fd(), libc::LOCK_UN);
                }
            }
            #[cfg(not(any(windows, unix)))]
            Self::Noop => {}
        }
    }
}

thread_local! {
    static READER_JSON_GUARD: std::cell::RefCell<Option<ReaderJsonGuard>> =
        const { std::cell::RefCell::new(None) };
}

fn apply_reader_store_patch(root: &mut Map<String, JsonValue>, patch: Map<String, JsonValue>) {
    for (key, value) in patch {
        if (key == "app" || key == "reader") && value.is_object() {
            match root.get_mut(&key) {
                Some(JsonValue::Object(existing)) => {
                    if let JsonValue::Object(fields) = value {
                        for (field, field_value) in fields {
                            existing.insert(field, field_value);
                        }
                    }
                    continue;
                }
                _ => {
                    root.insert(key, value);
                    continue;
                }
            }
        }
        root.insert(key, value);
    }
}

fn patch_reader_store_map(app: &AppHandle, patch: Map<String, JsonValue>) -> Result<(), String> {
    if patch.is_empty() {
        return Ok(());
    }
    with_reader_json_lock(|| {
        let path = reader_store_path(app)?;
        let mut root = read_reader_json_object(&path)?;
        apply_reader_store_patch(&mut root, patch);
        atomic_write_reader_json(&path, &root)
    })
}

/// Read `reader.json`. Missing file returns `null` and does not create it.
#[tauri::command]
pub fn read_reader_store(app: AppHandle) -> Result<Option<JsonValue>, String> {
    read_store_if_exists(&reader_store_path(&app)?, "reader.json")
}

/// Merge top-level keys into `reader.json`. `app` / `reader` merge nested fields.
/// Missing file is created from this patch.
#[tauri::command]
pub fn patch_reader_store(app: AppHandle, patch: JsonValue) -> Result<(), String> {
    let JsonValue::Object(map) = patch else {
        return Err("reader.json patch must be an object".into());
    };
    patch_reader_store_map(&app, map)
}

/// Replace one top-level key in `reader.json` without rewriting peer keys.
#[tauri::command]
pub fn patch_reader_store_key(
    app: AppHandle,
    key: String,
    value: JsonValue,
) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("store key is empty".into());
    }
    let mut patch = Map::new();
    patch.insert(key.to_string(), value);
    patch_reader_store_map(&app, patch)
}

fn with_history_json_lock<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    static HOLD: OnceLock<Mutex<()>> = OnceLock::new();
    let _guard = HOLD
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "history.json lock poisoned".to_string())?;
    f()
}

/// Read `history.json`. Missing file returns `null` and does not create it.
#[tauri::command]
pub fn read_history_store(app: AppHandle) -> Result<Option<JsonValue>, String> {
    with_history_json_lock(|| read_store_if_exists(&history_store_path(&app)?, "history.json"))
}

/// Replace `history.json` with `{ "entries": [...] }`, creating the file on this write.
#[tauri::command]
pub fn write_history_store(app: AppHandle, entries: JsonValue) -> Result<(), String> {
    if !entries.is_array() {
        return Err("history.json entries must be an array".into());
    }
    with_history_json_lock(|| {
        let path = history_store_path(&app)?;
        let mut root = Map::new();
        root.insert("entries".into(), entries);
        atomic_write_reader_json(&path, &root)
    })
}

#[tauri::command]
pub fn get_history_store_path(app: AppHandle) -> Result<String, String> {
    Ok(history_store_path(&app)?.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn set_cache_dir(app: AppHandle, path: String) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Ok(remember_custom(&app, None)?.to_string_lossy().into_owned());
    }
    Ok(remember_custom(&app, Some(PathBuf::from(trimmed)))?.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn migrate_cache_dir(app: AppHandle, from: String, to: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || migrate_cache_dir_sync(app, from, to))
        .await
        .map_err(|err| err.to_string())?
}

fn migrate_cache_dir_sync(app: AppHandle, from: String, to: String) -> Result<String, String> {
    let from_path = PathBuf::from(from.trim());
    let to_raw = to.trim();
    if to_raw.is_empty() {
        return Err("destination path is empty".into());
    }
    let to_path = PathBuf::from(to_raw);
    fs::create_dir_all(&to_path).map_err(|err| err.to_string())?;

    if from_path.is_dir() && !same_path(&from_path, &to_path) {
        for name in ALL_SUBDIRS {
            let src = from_path.join(name);
            let dst = to_path.join(name);
            if dir_nonempty(&src) {
                move_into(&src, &dst);
            } else {
                let _ = fs::create_dir_all(&dst);
                remove_if_outside_root(&src, &to_path);
            }
        }
        for name in CONFIG_NAMES {
            let src = from_path.join(name);
            let dst = to_path.join(name);
            if src.is_dir() {
                move_into(&src, &dst);
            } else if src.is_file() {
                move_file(&src, &dst);
            }
        }
        if !dir_nonempty(&from_path) {
            let _ = fs::remove_dir(&from_path);
        }
    }

    let resolved = remember_custom(&app, Some(to_path))?;
    Ok(resolved.to_string_lossy().into_owned())
}
