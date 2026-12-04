use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter};

use crate::archive::extract::ExtractSink;
use crate::archive::names::{cache_filename, normalize_rel};

use super::ConvertProgress;

/// Keep archive-relative paths for CBZ entries; flatten unsafe/empty names.
fn entry_name(index: usize, original: &str) -> String {
    let norm = normalize_rel(original);
    let mut parts = Vec::new();
    for part in norm.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return cache_filename(index, original);
        }
        parts.push(part);
    }
    if parts.is_empty() {
        cache_filename(index, original)
    } else {
        parts.join("/")
    }
}

pub struct ConvertJob {
    app: AppHandle,
    source_path: String,
    phase: String,
    work_dir: PathBuf,
    total: usize,
    done: AtomicUsize,
    next: AtomicUsize,
    paths: Mutex<Vec<Option<PathBuf>>>,
    error: Mutex<Option<String>>,
    ok: AtomicBool,
    finished: AtomicBool,
}

impl ConvertJob {
    pub fn new(
        app: AppHandle,
        source_path: &str,
        phase: &str,
        total: usize,
        work_dir: PathBuf,
    ) -> Result<Self, String> {
        if work_dir.exists() {
            fs::remove_dir_all(&work_dir).map_err(|err| err.to_string())?;
        }
        fs::create_dir_all(&work_dir).map_err(|err| err.to_string())?;
        Ok(Self {
            app,
            source_path: source_path.to_string(),
            phase: phase.to_string(),
            work_dir,
            total,
            done: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            paths: Mutex::new(vec![None; total]),
            error: Mutex::new(None),
            ok: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        })
    }

    /// Disk path + zip entry name (relative, `/`-separated, preserves folders).
    pub fn ordered_entries(&self) -> Result<Vec<(PathBuf, String)>, String> {
        let guard = self.paths.lock().map_err(|err| err.to_string())?;
        guard
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let path = path
                    .clone()
                    .ok_or_else(|| format!("missing page {index}"))?;
                let rel = path
                    .strip_prefix(&self.work_dir)
                    .map_err(|_| format!("page {index} escaped work dir"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel.is_empty() {
                    return Err(format!("empty entry name for page {index}"));
                }
                Ok((path, rel))
            })
            .collect()
    }

    pub fn take_error(&self) -> Option<String> {
        self.error
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    pub fn is_ok(&self) -> bool {
        self.ok.load(Ordering::SeqCst)
    }

    pub fn cleanup(&self) -> Result<(), String> {
        if self.work_dir.exists() {
            fs::remove_dir_all(&self.work_dir).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    fn emit(&self, phase: &str, done: usize, total: usize, error: Option<String>) {
        let _ = self.app.emit(
            "convert-progress",
            ConvertProgress {
                path: self.source_path.clone(),
                phase: phase.to_string(),
                done,
                total,
                error,
            },
        );
    }
}

impl ExtractSink for ConvertJob {
    fn app(&self) -> &AppHandle {
        &self.app
    }

    fn cancelled(&self) -> bool {
        false
    }

    fn next_index(&self) -> Option<usize> {
        let index = self.next.fetch_add(1, Ordering::SeqCst);
        if index < self.total {
            Some(index)
        } else {
            None
        }
    }

    fn begin_page(&self, _index: usize) {}

    fn destination(&self, index: usize, original: &str) -> (PathBuf, String) {
        let name = entry_name(index, original);
        (self.work_dir.join(PathBuf::from(&name)), name)
    }

    fn mark_written(&self, index: usize, path: PathBuf) {
        if let Ok(mut guard) = self.paths.lock() {
            if let Some(slot) = guard.get_mut(index) {
                *slot = Some(path);
            }
        }
        let done = self.done.fetch_add(1, Ordering::SeqCst) + 1;
        self.emit(&self.phase, done, self.total, None);
    }

    fn succeed(&self, _files: Vec<String>) {
        self.ok.store(true, Ordering::SeqCst);
        self.finished.store(true, Ordering::SeqCst);
        self.emit(&self.phase, self.total, self.total, None);
    }

    fn fail(&self, message: String) {
        if let Ok(mut guard) = self.error.lock() {
            *guard = Some(message.clone());
        }
        self.finished.store(true, Ordering::SeqCst);
        self.emit(
            "error",
            self.done.load(Ordering::SeqCst),
            self.total,
            Some(message),
        );
    }

    fn abort(&self) {
        let _ = fs::remove_dir_all(&self.work_dir);
        self.finished.store(true, Ordering::SeqCst);
    }
}

impl Drop for ConvertJob {
    fn drop(&mut self) {
        // Best-effort cleanup if caller forgot.
        if self.work_dir.exists() && !self.ok.load(Ordering::SeqCst) {
            let _ = fs::remove_dir_all(&self.work_dir);
        }
    }
}
