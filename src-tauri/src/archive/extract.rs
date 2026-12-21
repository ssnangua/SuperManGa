use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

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
    /// Page just written (progressive / out-of-order extract).
    pub index: Option<usize>,
    /// Page currently being extracted, if any.
    pub running: Option<usize>,
}

/// Shared sink for reader extract cache and convert-to-CBZ temp writes.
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
        cache::evict(cache_root, &work_dir);
        Ok(Self {
            cache,
            app,
            session_id,
            total,
            work_dir,
            final_dir,
            names: plan_extract_names(originals),
            done: AtomicUsize::new(0),
        })
    }

    fn emit(
        &self,
        done: usize,
        finished: bool,
        error: Option<String>,
        index: Option<usize>,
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
                index,
                running,
            },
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
        self.emit(self.done.load(Ordering::SeqCst), false, None, None, Some(index));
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
        if let Some(size) = super::measure::file(&path) {
            super::measure::emit(&self.app, self.session_id, index, size, None);
        }
        self.cache.mark(index, path);
        let done = self.done.fetch_add(1, Ordering::SeqCst) + 1;
        let running = self.cache.running();
        self.emit(done, false, None, Some(index), running);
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
        self.emit(self.total, true, None, None, None);
    }

    fn fail(&self, message: String) {
        // Mode switch / reopen cancels then purges the work dir; treat that as abort.
        if self.cancelled() {
            self.abort();
            return;
        }
        self.cache.finish(Some(message.clone()));
        self.emit(
            self.done.load(Ordering::SeqCst),
            true,
            Some(message),
            None,
            None,
        );
    }

    fn abort(&self) {
        let _ = fs::remove_dir_all(&self.work_dir);
        self.cache.cancel();
        // No error payload — cancelled extract must not toast in the UI.
        self.emit(self.done.load(Ordering::SeqCst), true, None, None, None);
    }
}
