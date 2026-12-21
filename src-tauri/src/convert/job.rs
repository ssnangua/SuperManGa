use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use tauri::{AppHandle, Emitter};

use crate::archive::extract::ExtractSink;
use crate::archive::names::{join_extract_path, plan_extract_names};

use super::ConvertProgress;

pub struct ConvertJob {
    app: AppHandle,
    source_path: String,
    phase: String,
    work_dir: PathBuf,
    names: Vec<String>,
    total: usize,
    done: AtomicUsize,
    next: AtomicUsize,
    paths: Mutex<Vec<Option<PathBuf>>>,
    error: Mutex<Option<String>>,
    ok: AtomicBool,
    finished: AtomicBool,
    last_emit: Mutex<Instant>,
}

impl ConvertJob {
    pub fn new(
        app: AppHandle,
        source_path: &str,
        phase: &str,
        originals: &[String],
        work_dir: PathBuf,
    ) -> Result<Self, String> {
        let total = originals.len();
        if work_dir.exists() {
            fs::remove_dir_all(&work_dir).map_err(|err| err.to_string())?;
        }
        fs::create_dir_all(&work_dir).map_err(|err| err.to_string())?;
        Ok(Self {
            app,
            source_path: source_path.to_string(),
            phase: phase.to_string(),
            work_dir,
            names: plan_extract_names(originals),
            total,
            done: AtomicUsize::new(0),
            next: AtomicUsize::new(0),
            paths: Mutex::new(vec![None; total]),
            error: Mutex::new(None),
            ok: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            last_emit: Mutex::new(
                Instant::now()
                    .checked_sub(crate::archive::measure::PROGRESS_INTERVAL)
                    .unwrap_or_else(Instant::now),
            ),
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
                let rel = self.names.get(index).cloned().ok_or_else(|| {
                    format!("missing planned name for page {index}")
                })?;
                let _ = path
                    .strip_prefix(&self.work_dir)
                    .map_err(|_| format!("page {index} escaped work dir"))?;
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
        let force = error.is_some() || done == 0 || (total > 0 && done >= total);
        {
            let mut last = self.last_emit.lock().unwrap_or_else(|err| err.into_inner());
            if !crate::archive::measure::progress_due(&mut last, force) {
                return;
            }
        }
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
        let name = self
            .names
            .get(index)
            .cloned()
            .unwrap_or_else(|| plan_extract_names(&[original.to_string()]).remove(0));
        (join_extract_path(&self.work_dir, &name), name)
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
