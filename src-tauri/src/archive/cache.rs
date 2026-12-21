use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use super::names::{join_extract_path, plan_extract_names};

pub const CACHE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
/// Bump when on-disk comic-cache layout or manifest fields change.
pub const CACHE_MANIFEST_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Manifest {
    #[serde(default)]
    version: u32,
    complete: bool,
    files: Vec<String>,
}

struct CacheInner {
    paths: Vec<Option<PathBuf>>,
    finished: bool,
    error: Option<String>,
}

pub struct CacheBackend {
    inner: Mutex<CacheInner>,
    cv: Condvar,
    cancel: std::sync::atomic::AtomicBool,
    /// Preferred page indexes (front = highest). Demand from `wait` / UI bumps this.
    priority: Mutex<Vec<usize>>,
    /// Index currently being extracted, or -1.
    running: AtomicIsize,
}

impl CacheBackend {
    pub fn new(count: usize) -> Self {
        Self {
            inner: Mutex::new(CacheInner {
                paths: vec![None; count],
                finished: false,
                error: None,
            }),
            cv: Condvar::new(),
            cancel: std::sync::atomic::AtomicBool::new(false),
            priority: Mutex::new(Vec::new()),
            running: AtomicIsize::new(-1),
        }
    }

    pub fn len(&self) -> usize {
        let guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        guard.paths.len()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn set_priority(&self, pages: Vec<usize>) {
        let mut guard = self.priority.lock().unwrap_or_else(|err| err.into_inner());
        *guard = pages;
    }

    pub fn boost_priority(&self, index: usize) {
        let mut guard = self.priority.lock().unwrap_or_else(|err| err.into_inner());
        guard.retain(|&page| page != index);
        guard.insert(0, index);
    }

    pub fn set_running(&self, index: Option<usize>) {
        self.running.store(
            index.map(|value| value as isize).unwrap_or(-1),
            Ordering::SeqCst,
        );
    }

    pub fn running(&self) -> Option<usize> {
        let value = self.running.load(Ordering::SeqCst);
        if value < 0 {
            None
        } else {
            Some(value as usize)
        }
    }

    /// Next page that still needs extraction (UI priority order first, then lowest index).
    /// Frontend typically sends a full radiate-from-focus list while extracting.
    pub fn next_unready(&self) -> Option<usize> {
        let inner = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        let priority = self.priority.lock().unwrap_or_else(|err| err.into_inner());
        for &page in priority.iter() {
            if inner.paths.get(page).is_some_and(|slot| slot.is_none()) {
                return Some(page);
            }
        }
        inner.paths.iter().position(|slot| slot.is_none())
    }

    pub fn mark(&self, index: usize, path: PathBuf) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(slot) = guard.paths.get_mut(index) {
            *slot = Some(path);
        }
        self.cv.notify_all();
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.running.store(-1, Ordering::SeqCst);
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        guard.finished = true;
        if guard.error.is_none() {
            guard.error = Some("cancelled".to_string());
        }
        self.cv.notify_all();
    }

    pub fn finish(&self, error: Option<String>) {
        self.running.store(-1, Ordering::SeqCst);
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        guard.finished = true;
        if error.is_some() {
            guard.error = error;
        }
        self.cv.notify_all();
    }

    pub fn wait(&self, index: usize) -> Result<PathBuf, String> {
        // Prefer the page the UI is actually trying to show.
        self.boost_priority(index);
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        loop {
            if let Some(Some(path)) = guard.paths.get(index) {
                return Ok(path.clone());
            }
            if guard.finished || self.is_cancelled() {
                return Err(guard
                    .error
                    .clone()
                    .unwrap_or_else(|| "page is not available".to_string()));
            }
            guard = self.cv.wait(guard).unwrap_or_else(|err| err.into_inner());
        }
    }

    /// Non-blocking: path if this page is already extracted.
    pub fn try_path(&self, index: usize) -> Option<PathBuf> {
        let guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        guard.paths.get(index).and_then(|slot| slot.clone())
    }

    /// After work_dir is renamed to final_dir, rewrite stored page paths.
    pub fn remap_prefix(&self, from: &Path, to: &Path) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        for slot in guard.paths.iter_mut() {
            if let Some(path) = slot {
                if let Ok(rel) = path.strip_prefix(from) {
                    *path = to.join(rel);
                }
            }
        }
        self.cv.notify_all();
    }
}

fn mix_bytes(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x100000001b3);
    }
}

/// Sanitize a file name for use as a cache directory component (readable, cross-platform).
fn sanitize_dir_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let mut trimmed = out.trim_end_matches([' ', '.']).to_string();
    // Keep names readable but bound path length; identity still lives in the hash suffix.
    const MAX_CHARS: usize = 120;
    if trimmed.chars().count() > MAX_CHARS {
        trimmed = trimmed.chars().take(MAX_CHARS).collect::<String>();
        trimmed = trimmed.trim_end_matches([' ', '.']).to_string();
    }
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "book".into()
    } else {
        trimmed
    }
}

fn content_hash(name: &str, len: u64, modified: u64) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    // Salt so keys differ from older schemes.
    mix_bytes(&mut hash, b"v2-name\0");
    mix_bytes(&mut hash, name.as_bytes());
    mix_bytes(&mut hash, &len.to_le_bytes());
    mix_bytes(&mut hash, &modified.to_le_bytes());
    hash
}

/// Path-independent dir id: `{fileName}-{hash}` (hash = name + size + mtime).
pub fn cache_key(path: &Path) -> String {
    let meta = fs::metadata(path).ok();
    let len = meta.as_ref().map(|meta| meta.len()).unwrap_or(0);
    let modified = meta
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let safe = sanitize_dir_component(&name);
    let hash = content_hash(&name, len, modified);
    format!("{safe}-{hash:016x}")
}

/// PDF rasterize vs image-extract must not share a cache directory.
/// `{fileName}-{hash}-pdf-r` / `{fileName}-{hash}-pdf-i`.
pub fn pdf_cache_key(path: &Path, rasterize: bool) -> String {
    let mode = if rasterize { "pdf-r" } else { "pdf-i" };
    format!("{}-{mode}", cache_key(path))
}

pub fn pdf_other_cache_key(path: &Path, rasterize: bool) -> String {
    pdf_cache_key(path, !rasterize)
}

fn final_dir(cache_root: &Path, key: &str) -> PathBuf {
    cache_root.join(key)
}

/// Remove a completed cache dir and any in-progress work dirs for `key`.
pub fn purge_key(cache_root: &Path, key: &str) {
    let _ = fs::remove_dir_all(final_dir(cache_root, key));
    let prefix = format!("{key}-");
    let Ok(entries) = fs::read_dir(cache_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&prefix) {
            let path = entry.path();
            if path.is_dir() {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
}

pub fn try_reuse(cache_root: &Path, key: &str, count: usize) -> Option<Vec<PathBuf>> {
    let paths = cached_files(cache_root, key)?;
    if paths.len() != count {
        return None;
    }
    Some(paths)
}

/// Completed extract cache files for `key`, if the manifest and every page exist.
pub fn cached_files(cache_root: &Path, key: &str) -> Option<Vec<PathBuf>> {
    let (dir, files) = cached_manifest(cache_root, key)?;
    let mut paths = Vec::with_capacity(files.len());
    for file in &files {
        let path = join_extract_path(&dir, file);
        if !path.is_file() {
            return None;
        }
        paths.push(path);
    }
    Some(paths)
}

/// Page-ordered on-disk names from a complete comic-cache manifest.
pub fn cached_file_names(cache_root: &Path, key: &str) -> Option<Vec<String>> {
    let (dir, files) = cached_manifest(cache_root, key)?;
    if files
        .iter()
        .all(|file| join_extract_path(&dir, file).is_file())
    {
        Some(files)
    } else {
        None
    }
}

fn cached_manifest(cache_root: &Path, key: &str) -> Option<(PathBuf, Vec<String>)> {
    let dir = final_dir(cache_root, key);
    let manifest: Manifest =
        serde_json::from_str(&fs::read_to_string(dir.join("manifest.json")).ok()?).ok()?;
    if manifest.version != CACHE_MANIFEST_VERSION || !manifest.complete || manifest.files.is_empty()
    {
        return None;
    }
    let mut files = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        files.push(super::names::archive_rel_path(file)?);
    }
    Some((dir, files))
}

/// True when a reader extract is writing `{key}-{session}` work dirs.
pub fn extract_in_progress(cache_root: &Path, key: &str) -> bool {
    let prefix = format!("{key}-");
    let Ok(entries) = fs::read_dir(cache_root) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name.starts_with(&prefix)
            && name.as_ref() != format!("{key}-coverpick")
            && entry.path().is_dir()
    })
}

/// Write manifest into `work_dir`, then atomically replace `final_dir` with it.
pub fn publish(work_dir: &Path, final_dir: &Path, files: &[String]) -> Result<(), String> {
    let manifest = Manifest {
        version: CACHE_MANIFEST_VERSION,
        complete: true,
        files: files.to_vec(),
    };
    let text = serde_json::to_string(&manifest).map_err(|err| err.to_string())?;
    fs::write(work_dir.join("manifest.json"), text).map_err(|err| err.to_string())?;
    if final_dir.exists() {
        fs::remove_dir_all(final_dir).map_err(|err| err.to_string())?;
    }
    fs::rename(work_dir, final_dir).map_err(|err| err.to_string())?;
    Ok(())
}

pub fn file_names(originals: &[String]) -> Vec<String> {
    plan_extract_names(originals)
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0;
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += dir_size(&path);
        } else {
            total += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        }
    }
    total
}

pub fn evict(root: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || path == keep {
            continue;
        }
        let modified = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        dirs.push((modified, dir_size(&path), path));
    }
    let mut total: u64 = dirs.iter().map(|(_, size, _)| size).sum();
    dirs.sort_by_key(|(modified, _, _)| *modified);
    for (_, size, path) in dirs {
        if total <= CACHE_LIMIT {
            break;
        }
        if fs::remove_dir_all(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, SystemTime};

    fn touch_file(path: &Path, contents: &[u8], modified: SystemTime) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut file = fs::File::create(path).unwrap();
        file.write_all(contents).unwrap();
        file.set_modified(modified).unwrap();
    }

    #[test]
    fn cache_key_ignores_parent_directory() {
        let root = std::env::temp_dir().join(format!(
            "supermanga-cache-key-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        let modified = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let left = root.join("a").join("book.cbz");
        let right = root.join("b").join("book.cbz");
        touch_file(&left, b"same-bytes", modified);
        touch_file(&right, b"same-bytes", modified);
        let key = cache_key(&left);
        assert_eq!(key, cache_key(&right));
        assert!(key.starts_with("book.cbz-"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cache_key_keeps_readable_name_and_pdf_mode() {
        let root = std::env::temp_dir().join(format!(
            "supermanga-cache-key-pdf-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let modified = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let path = root.join("寻秦记 01-05.pdf");
        touch_file(&path, b"pdf-bytes", modified);
        let key = pdf_cache_key(&path, false);
        assert!(key.starts_with("寻秦记 01-05.pdf-"));
        assert!(key.ends_with("-pdf-i"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn publish_renames_work_dir_and_try_reuse_hits() {
        let root = std::env::temp_dir().join(format!(
            "supermanga-cache-publish-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let key = "abc123";
        let work = root.join(format!("{key}-9"));
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(work.join("ch1")).unwrap();
        fs::write(work.join("ch1").join("001.webp"), b"img").unwrap();
        publish(&work, &root.join(key), &["ch1/001.webp".into()]).unwrap();
        assert!(!work.exists());
        assert!(root.join(key).join("manifest.json").is_file());
        let reused = try_reuse(&root, key, 1).unwrap();
        assert_eq!(reused.len(), 1);
        assert!(reused[0].is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn old_or_mismatched_manifest_version_is_invalid() {
        let root = std::env::temp_dir().join(format!(
            "supermanga-cache-version-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let key = "verkey";
        let dir = root.join(key);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("00000.jpg"), b"img").unwrap();
        fs::write(
            dir.join("manifest.json"),
            r#"{"complete":true,"files":["00000.jpg"]}"#,
        )
        .unwrap();
        assert!(try_reuse(&root, key, 1).is_none());
        fs::write(
            dir.join("manifest.json"),
            r#"{"version":0,"complete":true,"files":["00000.jpg"]}"#,
        )
        .unwrap();
        assert!(try_reuse(&root, key, 1).is_none());
        fs::write(
            dir.join("manifest.json"),
            format!(
                r#"{{"version":{},"complete":true,"files":["00000.jpg"]}}"#,
                CACHE_MANIFEST_VERSION
            ),
        )
        .unwrap();
        assert!(try_reuse(&root, key, 1).is_some());
        assert_eq!(
            cached_file_names(&root, key).as_deref(),
            Some(["00000.jpg".to_string()].as_slice())
        );
        let _ = fs::remove_dir_all(&root);
    }
}
