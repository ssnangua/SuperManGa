use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tauri::{AppHandle, Emitter};

use super::cache::{self, CacheBackend};
use super::names::{join_extract_path, plan_extract_names};

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractProgress {
    pub session_id: u64,
    pub done: usize,
    pub total: usize,
    pub finished: bool,
    pub error: Option<String>,
    /// Pages written since the previous progress event.
    pub indexes: Vec<usize>,
    /// Page currently being extracted, if any.
    pub running: Option<usize>,
}

struct ExtractPulse {
    last_emit: Instant,
    pending: Vec<usize>,
}

/// Shared sink for reader extract / rasterize cache and convert-to-CBZ temp writes.
/// Reader jobs (`ExtractJob`) cover every format that writes pages into `comic-cache/`.
pub trait ExtractSink: Send {
    fn app(&self) -> &AppHandle;
    fn cancelled(&self) -> bool;
    fn next_index(&self) -> Option<usize>;
    fn begin_page(&self, index: usize);
    fn destination(&self, index: usize, original: &str) -> (PathBuf, String);
    fn mark_written(&self, index: usize, path: PathBuf);
    fn succeed(&self, files: Vec<String>);
    fn fail(&self, message: String);
    fn abort(&self);
}

pub struct ExtractJob {
    pub cache: Arc<CacheBackend>,
    pub app: AppHandle,
    pub session_id: u64,
    pub total: usize,
    pub work_dir: PathBuf,
    pub final_dir: PathBuf,
    names: Vec<String>,
    done: AtomicUsize,
    pulse: Mutex<ExtractPulse>,
}

impl ExtractJob {
    pub fn new(
        cache: Arc<CacheBackend>,
        app: AppHandle,
        session_id: u64,
        originals: &[String],
        cache_root: &Path,
        key: &str,
    ) -> Result<Self, String> {
        let total = originals.len();
        // Temp work dir stays isolated until publish renames it to `{key}/`.
        let work_dir = cache_root.join(format!("{key}-{session_id}"));
        let final_dir = cache_root.join(key);
        if work_dir.exists() {
            fs::remove_dir_all(&work_dir).map_err(|err| err.to_string())?;
        }
        fs::create_dir_all(&work_dir).map_err(|err| err.to_string())?;
        Ok(Self {
            cache,
            app,
            session_id,
            total,
            work_dir,
            final_dir,
            names: plan_extract_names(originals),
            done: AtomicUsize::new(0),
            pulse: Mutex::new(ExtractPulse {
                last_emit: Instant::now()
                    .checked_sub(super::measure::PROGRESS_INTERVAL)
                    .unwrap_or_else(Instant::now),
                pending: Vec::new(),
            }),
        })
    }

    fn emit(
        &self,
        done: usize,
        finished: bool,
        error: Option<String>,
        indexes: Vec<usize>,
        running: Option<usize>,
    ) {
        let _ = self.app.emit(
            "extract-progress",
            ExtractProgress {
                session_id: self.session_id,
                done,
                total: self.total,
                finished,
                error,
                indexes,
                running,
            },
        );
    }

    fn pulse(&self, force: bool, finished: bool, error: Option<String>, running: Option<usize>) {
        let indexes = {
            let mut guard = self.pulse.lock().unwrap_or_else(|err| err.into_inner());
            if !super::measure::progress_due(&mut guard.last_emit, force || finished || error.is_some())
            {
                return;
            }
            std::mem::take(&mut guard.pending)
        };
        self.emit(
            self.done.load(Ordering::SeqCst),
            finished,
            error,
            indexes,
            running,
        );
    }
}

impl ExtractSink for ExtractJob {
    fn app(&self) -> &AppHandle {
        &self.app
    }

    fn cancelled(&self) -> bool {
        self.cache.is_cancelled()
    }

    fn next_index(&self) -> Option<usize> {
        self.cache.next_unready()
    }

    fn begin_page(&self, index: usize) {
        self.cache.set_running(Some(index));
        self.pulse(false, false, None, Some(index));
    }

    fn destination(&self, index: usize, original: &str) -> (PathBuf, String) {
        let name = self
            .names
            .get(index)
            .cloned()
            .unwrap_or_else(|| plan_extract_names(&[original.to_string()]).remove(0));
        (join_extract_path(&self.work_dir, &name), name)
    }

    fn mark_written(&self, index: usize, path: PathBuf) {
        self.cache.mark(index, path);
        self.done.fetch_add(1, Ordering::SeqCst);
        {
            let mut guard = self.pulse.lock().unwrap_or_else(|err| err.into_inner());
            guard.pending.push(index);
        }
        self.pulse(false, false, None, self.cache.running());
    }

    fn succeed(&self, files: Vec<String>) {
        if self.cancelled() {
            self.abort();
            return;
        }
        if let Err(err) = cache::publish(&self.work_dir, &self.final_dir, &files) {
            self.fail(err);
            return;
        }
        self.cache.remap_prefix(&self.work_dir, &self.final_dir);
        self.cache.finish(None);
        self.done.store(self.total, Ordering::SeqCst);
        self.pulse(true, true, None, None);
    }

    fn fail(&self, message: String) {
        // Mode switch / reopen cancels then purges the work dir; treat that as abort.
        if self.cancelled() {
            self.abort();
            return;
        }
        self.cache.finish(Some(message.clone()));
        self.pulse(true, true, Some(message), None);
    }

    fn abort(&self) {
        let _ = fs::remove_dir_all(&self.work_dir);
        self.cache.cancel();
        // No error payload — cancelled extract must not toast in the UI.
        self.pulse(true, true, None, None);
    }
}
