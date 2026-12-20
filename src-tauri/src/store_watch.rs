//! Watch `reader.json` with the OS file-watch API and notify windows to reload.
//!
//! Uses `notify` (`RecommendedWatcher`: ReadDirectoryChangesW / FSEvents / inotify)
//! plus debounce. Config sync is file-based: writers persist first; peers reload
//! the store cache, then apply theme/locale (and other fields they own).
//!
//! Watches two directories:
//! - the data root, for `reader.json` (and the atomic `reader.json.tmp` rename)
//! - the fixed OS app-data dir, for `data-root.json` so a migrated root is re-watched

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use notify::event::EventKind;
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{new_debouncer, DebouncedEvent, Debouncer, RecommendedCache};
use tauri::{AppHandle, Emitter};

pub const STORE_CHANGED_EVENT: &str = "reader-store-changed";

static STARTED: AtomicBool = AtomicBool::new(false);

const DEBOUNCE: Duration = Duration::from_millis(80);
/// Retry installing watches after a failure. Steady-state waiting is event-driven.
const RECONNECT: Duration = Duration::from_secs(1);

type StoreDebouncer = Debouncer<RecommendedWatcher, RecommendedCache>;

fn file_name_eq(path: &Path, name: &str) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(name))
}

fn is_store_path(path: &Path) -> bool {
    let store = crate::app_cache::STORE_FILE;
    file_name_eq(path, store) || file_name_eq(path, &format!("{store}.tmp"))
}

fn is_locator_path(path: &Path) -> bool {
    file_name_eq(path, crate::app_cache::LOCATOR_FILE)
}

fn is_access(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Access(_))
}

fn canonical_dir(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn watch_dir(
    debouncer: &mut StoreDebouncer,
    watched: &mut Option<PathBuf>,
    dir: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    let dir = canonical_dir(dir);
    if watched.as_deref() == Some(dir.as_path()) {
        return Ok(());
    }
    if let Some(prev) = watched.take() {
        let _ = debouncer.unwatch(&prev);
    }
    debouncer
        .watch(&dir, RecursiveMode::NonRecursive)
        .map_err(|err| err.to_string())?;
    *watched = Some(dir);
    Ok(())
}

fn drop_watches(
    debouncer: &mut StoreDebouncer,
    watched_root: &mut Option<PathBuf>,
    watched_locator: &mut Option<PathBuf>,
) {
    if let Some(prev) = watched_root.take() {
        let _ = debouncer.unwatch(&prev);
    }
    if let Some(prev) = watched_locator.take() {
        let _ = debouncer.unwatch(&prev);
    }
}

fn event_needs_reload(event: &DebouncedEvent) -> bool {
    if event.need_rescan() {
        return true;
    }
    if is_access(&event.kind) {
        return false;
    }
    event
        .paths
        .iter()
        .any(|path| is_store_path(path) || is_locator_path(path))
}

fn event_touches_locator(event: &DebouncedEvent) -> bool {
    event.need_rescan() || event.paths.iter().any(|path| is_locator_path(path))
}

/// Start the OS watcher once per process (reader or tool host).
pub fn start(app: AppHandle) {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("reader-store-watch".into())
        .spawn(move || run_watch_loop(app));
    if let Err(err) = spawned {
        STARTED.store(false, Ordering::SeqCst);
        crate::app_log::warn(
            "store-watch",
            format!("failed to spawn file watcher thread: {err}"),
        );
    }
}

fn run_watch_loop(app: AppHandle) {
    let (tx, rx) = mpsc::channel();
    let mut debouncer = match new_debouncer(DEBOUNCE, None, tx) {
        Ok(debouncer) => debouncer,
        Err(err) => {
            crate::app_log::warn(
                "store-watch",
                format!("failed to create file watcher: {err}"),
            );
            STARTED.store(false, Ordering::SeqCst);
            return;
        }
    };

    let mut watched_root: Option<PathBuf> = None;
    let mut watched_locator: Option<PathBuf> = None;

    loop {
        let watches_ok = install_watches(
            &app,
            &mut debouncer,
            &mut watched_root,
            &mut watched_locator,
        );

        let received = if watches_ok {
            rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(RECONNECT)
        };

        match received {
            Ok(Ok(events)) => {
                let locator_hit = events.iter().any(event_touches_locator);
                if locator_hit {
                    // Data root may have moved; re-watch before telling windows to reload.
                    let _ = install_watches(
                        &app,
                        &mut debouncer,
                        &mut watched_root,
                        &mut watched_locator,
                    );
                }
                if locator_hit || events.iter().any(event_needs_reload) {
                    let _ = app.emit(STORE_CHANGED_EVENT, ());
                }
            }
            Ok(Err(errors)) => {
                for err in errors {
                    crate::app_log::warn("store-watch", format!("watch error: {err}"));
                }
                // Directory removed or backend overflow: drop watches and reinstall.
                drop_watches(&mut debouncer, &mut watched_root, &mut watched_locator);
                std::thread::sleep(RECONNECT);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn install_watches(
    app: &AppHandle,
    debouncer: &mut StoreDebouncer,
    watched_root: &mut Option<PathBuf>,
    watched_locator: &mut Option<PathBuf>,
) -> bool {
    let mut ok = true;
    if let Some(locator_dir) = crate::app_cache::os_app_data_dir_standalone() {
        if let Err(err) = watch_dir(debouncer, watched_locator, &locator_dir) {
            ok = false;
            crate::app_log::warn("store-watch", format!("locator watch failed: {err}"));
        }
    } else {
        ok = false;
    }

    match crate::app_cache::resolve_root(app) {
        Ok(root) => {
            if let Err(err) = watch_dir(debouncer, watched_root, &root) {
                ok = false;
                crate::app_log::warn("store-watch", format!("data-root watch failed: {err}"));
            }
        }
        Err(err) => {
            ok = false;
            crate::app_log::warn("store-watch", format!("resolve data root failed: {err}"));
        }
    }
    ok
}
