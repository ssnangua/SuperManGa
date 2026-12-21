pub(crate) mod cache;
pub(crate) mod cbz;
pub(crate) mod epub;
pub(crate) mod extract;
pub(crate) mod folder;
pub(crate) mod measure;
pub(crate) mod mobi;
pub(crate) mod names;
pub(crate) mod pdf;
pub(crate) mod rar;
pub(crate) mod sevenz;
mod zip_cd;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use cache::CacheBackend;
use cbz::ZipBook;
use extract::ExtractJob;
use mobi::MobiBook;
use names::{file_title, tr};
use sevenz::SevenBook;

/// Stable error token for the frontend password dialog (locale-independent).
pub const ERR_PASSWORD_REQUIRED: &str = "password_required";
/// Stable error token when a password was supplied but rejected.
pub const ERR_PASSWORD_INCORRECT: &str = "password_incorrect";

fn normalize_password(password: Option<&str>) -> Option<String> {
    password
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageDto {
    pub name: String,
    pub rel_path: String,
    pub width: u32,
    pub height: u32,
}

pub enum Backend {
    Files(Vec<PathBuf>),
    Zip(ZipBook),
    Seven(SevenBook),
    Mobi(MobiBook),
    Cache(Arc<CacheBackend>),
}

impl Backend {
    pub fn read(&self, index: usize) -> Result<Vec<u8>, String> {
        match self {
            Backend::Files(paths) => {
                let path = paths.get(index).ok_or("page is out of range")?;
                std::fs::read(path).map_err(|err| err.to_string())
            }
            Backend::Zip(book) => book.read(index),
            Backend::Seven(book) => book.read(index),
            Backend::Mobi(book) => book.read(index),
            Backend::Cache(cache) => {
                let path = cache.wait(index)?;
                std::fs::read(path).map_err(|err| err.to_string())
            }
        }
    }

    pub fn file_stat(&self, index: usize, rel: &str) -> FileStat {
        match self {
            Backend::Files(paths) => paths
                .get(index)
                .map(|path| stat_path(path))
                .unwrap_or_default(),
            Backend::Zip(book) => zip_stat(book, index, rel),
            Backend::Cache(cache) => cache
                .wait(index)
                .ok()
                .map(|path| stat_path(&path))
                .unwrap_or_default(),
            Backend::Seven(_) | Backend::Mobi(_) => FileStat::default(),
        }
    }

    /// Like `file_stat`, but never blocks on in-progress cache extract.
    pub fn file_stat_nowait(&self, index: usize, rel: &str) -> FileStat {
        match self {
            Backend::Cache(cache) => cache
                .try_path(index)
                .map(|path| stat_path(&path))
                .unwrap_or_default(),
            _ => self.file_stat(index, rel),
        }
    }

    pub fn cancel(&self) {
        if let Backend::Cache(cache) = self {
            cache.cancel();
        }
    }

    pub fn set_extract_priority(&self, pages: Vec<usize>) {
        if let Backend::Cache(cache) = self {
            cache.set_priority(pages);
        }
    }

    pub fn page_count(&self) -> usize {
        match self {
            Backend::Files(paths) => paths.len(),
            Backend::Zip(book) => book.indices.len(),
            Backend::Seven(book) => book.names.len(),
            Backend::Mobi(book) => book.ranges.len(),
            Backend::Cache(cache) => cache.len(),
        }
    }

    /// Header size for one page. Cache pages that are still extracting return `None`.
    pub fn probe_size_nowait(&self, index: usize) -> Option<(u32, u32)> {
        match self {
            Backend::Files(paths) => paths.get(index).and_then(|path| measure::file(path)),
            Backend::Zip(book) => book.probe_one(index),
            Backend::Seven(book) => book
                .read(index)
                .ok()
                .and_then(|bytes| measure::bytes(&bytes).or_else(|| measure::reader(std::io::Cursor::new(bytes)))),
            Backend::Mobi(book) => book
                .read(index)
                .ok()
                .and_then(|bytes| measure::reader(std::io::Cursor::new(bytes))),
            Backend::Cache(cache) => cache.try_path(index).and_then(|path| measure::file(&path)),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FileStat {
    pub path: Option<String>,
    pub bytes: Option<u64>,
    pub modified_ms: Option<i64>,
    pub modified_text: Option<String>,
}

fn join_inner(root: &Path, rel: &str) -> String {
    let inner = rel.replace('/', std::path::MAIN_SEPARATOR_STR);
    format!("{}{}{}", root.display(), std::path::MAIN_SEPARATOR, inner)
}

fn system_time_ms(time: SystemTime) -> Option<i64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
}

fn stat_path(path: &Path) -> FileStat {
    let meta = std::fs::metadata(path).ok();
    FileStat {
        path: Some(path.to_string_lossy().into_owned()),
        bytes: meta.as_ref().map(|m| m.len()),
        modified_ms: meta
            .and_then(|m| m.modified().ok())
            .and_then(system_time_ms),
        modified_text: None,
    }
}

fn zip_stat(book: &ZipBook, index: usize, rel: &str) -> FileStat {
    let Ok(file) = std::fs::File::open(&book.path) else {
        return FileStat {
            path: Some(join_inner(&book.path, rel)),
            ..FileStat::default()
        };
    };
    let Ok(mut archive) = zip::ZipArchive::new(std::io::BufReader::new(file)) else {
        return FileStat {
            path: Some(join_inner(&book.path, rel)),
            ..FileStat::default()
        };
    };
    let Some(&zip_index) = book.indices.get(index) else {
        return FileStat::default();
    };
    let entry = match book.password.as_deref() {
        Some(password) => archive.by_index_decrypt(zip_index, password.as_bytes()),
        None => archive.by_index(zip_index),
    };
    let Ok(entry) = entry else {
        return FileStat {
            path: Some(join_inner(&book.path, rel)),
            ..FileStat::default()
        };
    };
    let modified_text = entry.last_modified().map(|dt| {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second()
        )
    });
    FileStat {
        path: Some(join_inner(&book.path, rel)),
        bytes: Some(entry.size()),
        modified_ms: None,
        modified_text,
    }
}

pub struct Loaded {
    pub root: PathBuf,
    pub title: String,
    pub pages: Vec<PageDto>,
    pub backend: Arc<Backend>,
    pub extracting: bool,
    pub initial_index: Option<usize>,
}

pub fn open(
    app: AppHandle,
    path: &Path,
    read_subfolder: bool,
    pdf_rasterize: bool,
    locale: &str,
    session_id: u64,
    password: Option<&str>,
) -> Result<Loaded, String> {
    if !path.exists() {
        return Err(tr(locale, "找不到该路径", "Path not found"));
    }
    if path.is_dir() {
        return open_folder(path, path, read_subfolder, None, locale);
    }
    let ext = names::extension_of(path);
    if names::is_image_ext(&ext) {
        let Some(parent) = path.parent() else {
            return Err(tr(locale, "找不到该路径", "Path not found"));
        };
        let target = path
            .strip_prefix(parent)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        return open_folder(parent, parent, false, Some(target), locale);
    }
    // Many "cbz"/"cbr" dumps are mislabeled; prefer file magic over extension.
    let kind = sniff_archive_kind(path);
    let password = normalize_password(password);
    let password = password.as_deref();
    match ext.as_str() {
        "zip" | "cbz" => match kind {
            ArchiveKind::Rar => open_rar(app, path, locale, session_id, password),
            ArchiveKind::SevenZ => open_7z(app, path, locale, session_id, password),
            _ => open_zip(path, locale, password),
        },
        "rar" | "cbr" => match kind {
            ArchiveKind::Zip => open_zip(path, locale, password),
            ArchiveKind::SevenZ => open_7z(app, path, locale, session_id, password),
            _ => open_rar(app, path, locale, session_id, password),
        },
        "7z" => match kind {
            ArchiveKind::Zip => open_zip(path, locale, password),
            ArchiveKind::Rar => open_rar(app, path, locale, session_id, password),
            _ => open_7z(app, path, locale, session_id, password),
        },
        "epub" => open_epub(path, locale),
        "pdf" => open_pdf(app, path, locale, session_id, password, pdf_rasterize),
        "mobi" | "azw3" | "azw" => open_mobi(app, path, locale, session_id),
        _ => Err(tr(locale, "不支持该文件", "Unsupported file")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArchiveKind {
    Zip,
    Rar,
    SevenZ,
    Pdf,
    Unknown,
}

pub(crate) fn sniff_archive_kind(path: &Path) -> ArchiveKind {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return ArchiveKind::Unknown;
    };
    let mut buf = [0u8; 8];
    let Ok(n) = file.read(&mut buf) else {
        return ArchiveKind::Unknown;
    };
    if n >= 2 && buf[0] == b'P' && buf[1] == b'K' {
        return ArchiveKind::Zip;
    }
    // RAR4: Rar!\x1a\x07\x00 ; RAR5: Rar!\x1a\x07\x01
    if n >= 6 && &buf[..6] == b"Rar!\x1a\x07" {
        return ArchiveKind::Rar;
    }
    if n >= 6 && &buf[..6] == b"7z\xbc\xaf\x27\x1c" {
        return ArchiveKind::SevenZ;
    }
    if n >= 5 && &buf[..5] == b"%PDF-" {
        return ArchiveKind::Pdf;
    }
    ArchiveKind::Unknown
}

fn pages_of(rels: &[String], sizes: &[(u32, u32)]) -> Vec<PageDto> {
    rels.iter()
        .enumerate()
        .map(|(index, rel)| {
            let (width, height) = sizes.get(index).copied().unwrap_or((0, 0));
            PageDto {
                name: file_title(rel),
                rel_path: rel.clone(),
                width,
                height,
            }
        })
        .collect()
}

fn no_images(locale: &str) -> String {
    tr(locale, "没有找到图片", "No images found")
}

fn open_folder(
    root: &Path,
    title_path: &Path,
    recursive: bool,
    focus: Option<String>,
    locale: &str,
) -> Result<Loaded, String> {
    let total = Instant::now();
    let list_started = Instant::now();
    let found = folder::collect(root, recursive)?;
    let list_ms = list_started.elapsed().as_secs_f64() * 1000.0;
    if found.is_empty() {
        return Err(no_images(locale));
    }
    let initial_index = focus.as_ref().and_then(|target| {
        found.iter().position(|(rel, _)| rel == target)
    });
    if focus.is_some() && initial_index.is_none() {
        return Err(no_images(locale));
    }
    let count = found.len();
    let rels: Vec<String> = found.iter().map(|(rel, _)| rel.clone()).collect();
    let pages = pages_of(&rels, &[]);
    let files = found.into_iter().map(|(_, path)| path).collect();
    crate::app_log::info(
        "archive",
        format!(
            "[open] folder pages={count} list={list_ms:.1}ms measure=deferred total={:.1}ms path={}",
            total.elapsed().as_secs_f64() * 1000.0,
            root.display()
        ),
    );
    Ok(Loaded {
        root: root.to_path_buf(),
        title: names::title_of(title_path),
        pages,
        backend: Arc::new(Backend::Files(files)),
        extracting: false,
        initial_index,
    })
}

fn open_zip(path: &Path, locale: &str, password: Option<&str>) -> Result<Loaded, String> {
    let total = Instant::now();
    let list_started = Instant::now();
    let listed = cbz::list(path)?;
    let list_ms = list_started.elapsed().as_secs_f64() * 1000.0;
    if listed.rels.is_empty() {
        return Err(no_images(locale));
    }
    let encrypted = listed.encrypted;
    let rels = listed.rels;
    let indices = listed.indices;
    let password = if encrypted {
        match password {
            None => return Err(ERR_PASSWORD_REQUIRED.to_string()),
            Some(password) => {
                cbz::verify_password(path, &indices, password)?;
                Some(password.to_owned())
            }
        }
    } else {
        None
    };
    let count = rels.len();
    crate::app_log::info(
        "archive",
        format!(
            "[open] zip pages={count} list={list_ms:.1}ms measure=deferred total={:.1}ms path={}",
            total.elapsed().as_secs_f64() * 1000.0,
            path.display()
        ),
    );
    Ok(Loaded {
        root: path.to_path_buf(),
        title: names::title_of(path),
        pages: pages_of(&rels, &[]),
        backend: Arc::new(Backend::Zip(ZipBook {
            path: path.to_path_buf(),
            indices,
            password,
        })),
        extracting: false,
        initial_index: None,
    })
}

fn open_epub(path: &Path, locale: &str) -> Result<Loaded, String> {
    let total = Instant::now();
    let list_started = Instant::now();
    let (rels, book) = epub::open_book(path)?;
    let list_ms = list_started.elapsed().as_secs_f64() * 1000.0;
    if rels.is_empty() {
        return Err(no_images(locale));
    }
    let count = rels.len();
    crate::app_log::info(
        "archive",
        format!(
            "[open] epub pages={count} list={list_ms:.1}ms measure=deferred total={:.1}ms path={}",
            total.elapsed().as_secs_f64() * 1000.0,
            path.display()
        ),
    );
    Ok(Loaded {
        root: path.to_path_buf(),
        title: names::title_of(path),
        pages: pages_of(&rels, &[]),
        backend: Arc::new(Backend::Zip(book)),
        extracting: false,
        initial_index: None,
    })
}

fn open_pdf(
    app: AppHandle,
    path: &Path,
    locale: &str,
    session_id: u64,
    password: Option<&str>,
    rasterize: bool,
) -> Result<Loaded, String> {
    let password = password.map(str::to_owned);
    let root = cache_root(&app)?;
    // Stop any in-flight extract/rasterize before deleting sibling-mode cache dirs.
    // Otherwise a mid-write page can fail with "path not found" and toast via fail().
    {
        let state = app.state::<crate::state::AppState>();
        if let Some(session) = crate::state::lock(&state.session).as_ref() {
            // Only this PDF's in-flight extract/rasterize must stop before the
            // sibling-mode cache dir is deleted. Other books keep their sessions.
            if session.path == *path {
                session.backend.cancel();
            }
        }
    }
    // Drop the other mode's cache so a setting flip never reuses stale pages.
    cache::purge_key(&root, &cache::pdf_other_cache_key(path, rasterize));
    let key = cache::pdf_cache_key(path, rasterize);
    if let Some(loaded) = load_from_cache(&app, path, &key)? {
        return Ok(loaded);
    }
    match pdf::plan_open(&app, path, locale, password.as_deref(), rasterize)? {
        pdf::PdfPlan::Pdfium { page_count, sizes } => {
            let rels = pdf::list_rels_for_pdfium(page_count);
            let archive_path = path.to_path_buf();
            // MediaBox sizes are known up front; background job still rasterizes all pages
            // with current-page priority via CacheBackend::set_priority.
            start_cache(app, path, rels, locale, session_id, &key, &sizes, move |job| {
                pdf::render_pages(archive_path, page_count, password, &job);
            })
        }
        pdf::PdfPlan::PdfiumImages { rels } => {
            let archive_path = path.to_path_buf();
            start_cache(app, path, rels, locale, session_id, &key, &[], move |job| {
                pdf::extract_pdfium_images(archive_path, password, &job);
            })
        }
        pdf::PdfPlan::Embedded { images } => {
            let rels = pdf::list_rels_for_embedded(&images);
            start_cache(app, path, rels, locale, session_id, &key, &[], move |job| {
                pdf::write_embedded(images, &job);
            })
        }
    }
}

fn open_mobi(app: AppHandle, path: &Path, locale: &str, session_id: u64) -> Result<Loaded, String> {
    let key = cache::cache_key(path);
    if let Some(loaded) = load_from_cache(&app, path, &key)? {
        return Ok(loaded);
    }
    let listed = mobi::list(path, locale)?;
    if listed.can_random_read {
        return Ok(Loaded {
            root: path.to_path_buf(),
            title: names::title_of(path),
            pages: pages_of(&listed.rels, &[]),
            backend: Arc::new(Backend::Mobi(listed.book)),
            extracting: false,
            initial_index: None,
        });
    }
    let archive_path = path.to_path_buf();
    let book = listed.book;
    let rels = listed.rels;
    start_cache(app, path, rels, locale, session_id, &key, &[], move |job| {
        mobi::extract(archive_path, book, &job);
    })
}

fn cache_root(app: &AppHandle) -> Result<PathBuf, String> {
    crate::app_cache::subdir(app, crate::app_cache::DIR_COMIC)
}

/// Reuse a complete comic-cache without listing or opening the original book.
fn load_from_cache(app: &AppHandle, path: &Path, key: &str) -> Result<Option<Loaded>, String> {
    let started = Instant::now();
    let root = cache_root(app)?;
    let Some(files) = cache::cached_files(&root, key) else {
        return Ok(None);
    };
    let Some(names) = cache::cached_file_names(&root, key) else {
        return Ok(None);
    };
    if files.len() != names.len() || files.is_empty() {
        return Ok(None);
    }
    let count = files.len();
    crate::app_log::info(
        "archive",
        format!(
            "[open] archive-cache-hit pages={count} measure=deferred total={:.1}ms path={}",
            started.elapsed().as_secs_f64() * 1000.0,
            path.display()
        ),
    );
    Ok(Some(Loaded {
        root: path.to_path_buf(),
        title: names::title_of(path),
        pages: pages_of(&names, &[]),
        backend: Arc::new(Backend::Files(files)),
        extracting: false,
        initial_index: None,
    }))
}

fn start_cache(
    app: AppHandle,
    path: &Path,
    rels: Vec<String>,
    locale: &str,
    session_id: u64,
    key: &str,
    sizes: &[(u32, u32)],
    spawn: impl FnOnce(ExtractJob) + Send + 'static,
) -> Result<Loaded, String> {
    if rels.is_empty() {
        return Err(no_images(locale));
    }
    let total = Instant::now();
    let root = cache_root(&app)?;
    let count = rels.len();
    if let Some(files) = cache::try_reuse(&root, &key, rels.len()) {
        crate::app_log::info(
            "archive",
            format!(
                "[open] archive-cache-hit pages={count} measure=deferred total={:.1}ms path={}",
                total.elapsed().as_secs_f64() * 1000.0,
                path.display()
            ),
        );
        return Ok(Loaded {
            root: path.to_path_buf(),
            title: names::title_of(path),
            pages: pages_of(&rels, sizes),
            backend: Arc::new(Backend::Files(files)),
            extracting: false,
            initial_index: None,
        });
    }
    let cache = Arc::new(CacheBackend::new(rels.len()));
    let job = ExtractJob::new(cache.clone(), app, session_id, &rels, &root, &key)?;
    let owner = crate::app_log::current_owner();
    std::thread::spawn(move || {
        if let Some(owner) = owner {
            crate::app_log::scope(owner, || spawn(job));
        } else {
            spawn(job);
        }
    });
    crate::app_log::info(
        "archive",
        format!(
            "[open] archive-extract-start pages={count} total={:.1}ms path={}",
            total.elapsed().as_secs_f64() * 1000.0,
            path.display()
        ),
    );
    Ok(Loaded {
        root: path.to_path_buf(),
        title: names::title_of(path),
        pages: pages_of(&rels, sizes),
        backend: Arc::new(Backend::Cache(cache)),
        extracting: true,
        initial_index: None,
    })
}

fn open_7z(
    app: AppHandle,
    path: &Path,
    locale: &str,
    session_id: u64,
    password: Option<&str>,
) -> Result<Loaded, String> {
    let key = cache::cache_key(path);
    if let Some(loaded) = load_from_cache(&app, path, &key)? {
        return Ok(loaded);
    }
    let (solid, encrypted, rels, originals) = sevenz::list(path, password)?;
    if rels.is_empty() {
        return Err(no_images(locale));
    }
    if encrypted && password.is_none() {
        return Err(ERR_PASSWORD_REQUIRED.to_string());
    }
    if encrypted || password.is_some() {
        sevenz::verify_password(path, &originals[0], password)?;
    }
    let password = password.map(str::to_owned);
    if !solid {
        return Ok(Loaded {
            root: path.to_path_buf(),
            title: names::title_of(path),
            pages: pages_of(&rels, &[]),
            backend: Arc::new(Backend::Seven(SevenBook {
                path: path.to_path_buf(),
                names: originals,
                password,
            })),
            extracting: false,
            initial_index: None,
        });
    }
    let archive_path = path.to_path_buf();
    start_cache(app, path, rels, locale, session_id, &key, &[], move |job| {
        sevenz::extract(archive_path, originals, password, &job);
    })
}

fn open_rar(
    app: AppHandle,
    path: &Path,
    locale: &str,
    session_id: u64,
    password: Option<&str>,
) -> Result<Loaded, String> {
    let key = cache::cache_key(path);
    if let Some(loaded) = load_from_cache(&app, path, &key)? {
        return Ok(loaded);
    }
    let password_bytes = password.map(str::as_bytes);
    let (rels, encrypted) = rar::list(path, password_bytes)?;
    if rels.is_empty() {
        return Err(no_images(locale));
    }
    if encrypted && password.is_none() {
        return Err(ERR_PASSWORD_REQUIRED.to_string());
    }
    if encrypted || password.is_some() {
        rar::verify_password(path, &rels[0], password_bytes)?;
    }
    let archive_path = path.to_path_buf();
    let names = rels.clone();
    let password = password.map(str::to_owned);
    start_cache(app, path, rels, locale, session_id, &key, &[], move |job| {
        rar::extract(archive_path, names, password, &job);
    })
}

pub fn cancel_measure(app: &AppHandle) {
    app.state::<crate::state::AppState>()
        .measuring
        .store(0, std::sync::atomic::Ordering::SeqCst);
}

pub fn measure_pages(
    app: AppHandle,
    session_id: u64,
    indexes: Vec<usize>,
) -> Result<Vec<measure::PageMetric>, String> {
    let backend = {
        let state = app.state::<crate::state::AppState>();
        let guard = crate::state::lock(&state.session);
        let session = guard.as_ref().ok_or_else(|| "no comic".to_string())?;
        if session.id != session_id {
            return Err("stale comic".to_string());
        }
        session.backend.clone()
    };
    let mut pages = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for index in indexes {
        if !seen.insert(index) || index >= backend.page_count() {
            continue;
        }
        if let Some(size) = backend.probe_size_nowait(index) {
            pages.push(measure::metric(session_id, index, size, None));
        }
    }
    measure::emit_batch(&app, session_id, pages.clone());
    Ok(pages)
}

pub fn start_measure(app: AppHandle, session_id: u64) -> Result<(), String> {
    let state = app.state::<crate::state::AppState>();
    let previous = state.measuring.swap(session_id, std::sync::atomic::Ordering::SeqCst);
    if previous == session_id {
        return Ok(());
    }
    let backend = {
        let guard = crate::state::lock(&state.session);
        let session = guard.as_ref().ok_or_else(|| "no comic".to_string())?;
        if session.id != session_id {
            state
                .measuring
                .compare_exchange(
                    session_id,
                    previous,
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                )
                .ok();
            return Err("stale comic".to_string());
        }
        session.backend.clone()
    };
    let total = backend.page_count();
    let probe_app = app.clone();
    let owner = crate::app_log::current_owner();
    std::thread::spawn(move || {
        let run = || {
        let started = Instant::now();
        let alive = || {
            let state = probe_app.state::<crate::state::AppState>();
            let guard = crate::state::lock(&state.session);
            guard
                .as_ref()
                .map(|session| session.id == session_id)
                .unwrap_or(false)
                && state.measuring.load(std::sync::atomic::Ordering::SeqCst) == session_id
        };
        let mut ticker = measure::ProgressTicker::new(probe_app.clone(), session_id, total);
        let pages = match &*backend {
            Backend::Zip(book) => {
                book.probe_all(session_id, &alive, &mut |done| ticker.update(done))
            }
            Backend::Files(paths) => {
                let mut pages = Vec::with_capacity(paths.len());
                for (index, path) in paths.iter().enumerate() {
                    if !alive() {
                        break;
                    }
                    if let Some(size) = measure::file(path) {
                        pages.push(measure::metric(session_id, index, size, None));
                    }
                    ticker.update(index + 1);
                }
                pages
            }
            Backend::Seven(book) => sevenz::probe(
                book.path.clone(),
                book.names.clone(),
                book.password.clone(),
                session_id,
                &alive,
                &mut |done| ticker.update(done),
            ),
            Backend::Cache(cache) => {
                let mut pages = Vec::with_capacity(total);
                for index in 0..total {
                    if !alive() {
                        break;
                    }
                    if let Ok(path) = cache.wait(index) {
                        if let Some(size) = measure::file(&path) {
                            pages.push(measure::metric(session_id, index, size, None));
                        }
                    }
                    ticker.update(index + 1);
                }
                pages
            }
            Backend::Mobi(book) => {
                let mut pages = Vec::with_capacity(total);
                for index in 0..total {
                    if !alive() {
                        break;
                    }
                    if let Ok(bytes) = book.read(index) {
                        if let Some(size) = measure::reader(std::io::Cursor::new(bytes)) {
                            pages.push(measure::metric(session_id, index, size, None));
                        }
                    }
                    ticker.update(index + 1);
                }
                pages
            }
        };
        if alive() {
            measure::emit_batch(&probe_app, session_id, pages);
            ticker.finish();
            crate::app_log::info(
                "archive",
                format!(
                    "[measure] session={session_id} pages={total} elapsed={:.1}ms",
                    started.elapsed().as_secs_f64() * 1000.0
                ),
            );
        }
        let state = probe_app.state::<crate::state::AppState>();
        let _ = state.measuring.compare_exchange(
            session_id,
            0,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        );
        };
        if let Some(owner) = owner {
            crate::app_log::scope(owner, run);
        } else {
            run();
        }
    });
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TryArchivePasswordsResult {
    /// `Some` when a password book entry works; `None` when the file is not encrypted.
    pub password: Option<String>,
}

/// Try passwords in order without opening a comic. Entries are used as-is (no trim).
/// Emits `password-book-progress` with `{ current, total }` (`current` is 1-based).
pub fn try_passwords(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
) -> Result<TryArchivePasswordsResult, String> {
    if !path.exists() {
        return Err(tr(locale, "找不到该路径", "Path not found"));
    }
    if path.is_dir() {
        return Ok(TryArchivePasswordsResult { password: None });
    }
    let ext = names::extension_of(path);
    if names::is_image_ext(&ext) {
        return Ok(TryArchivePasswordsResult { password: None });
    }
    let kind = sniff_archive_kind(path);
    match ext.as_str() {
        "zip" | "cbz" => match kind {
            ArchiveKind::Rar => try_rar_passwords(app, path, passwords),
            ArchiveKind::SevenZ => try_7z_passwords(app, path, passwords),
            _ => try_zip_passwords(app, path, passwords),
        },
        "rar" | "cbr" => match kind {
            ArchiveKind::Zip => try_zip_passwords(app, path, passwords),
            ArchiveKind::SevenZ => try_7z_passwords(app, path, passwords),
            _ => try_rar_passwords(app, path, passwords),
        },
        "7z" => match kind {
            ArchiveKind::Zip => try_zip_passwords(app, path, passwords),
            ArchiveKind::Rar => try_rar_passwords(app, path, passwords),
            _ => try_7z_passwords(app, path, passwords),
        },
        "pdf" => try_pdf_passwords(app, path, passwords, locale),
        _ => Ok(TryArchivePasswordsResult { password: None }),
    }
}

fn emit_password_book_progress(app: &AppHandle, current: usize, total: usize) {
    let _ = app.emit(
        "password-book-progress",
        serde_json::json!({ "current": current, "total": total }),
    );
}

fn try_zip_passwords(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
) -> Result<TryArchivePasswordsResult, String> {
    let listed = cbz::list(path)?;
    if !listed.encrypted {
        return Ok(TryArchivePasswordsResult { password: None });
    }
    let total = passwords.len();
    for (index, password) in passwords.iter().enumerate() {
        emit_password_book_progress(app, index + 1, total);
        if cbz::verify_password(path, &listed.indices, password).is_ok() {
            return Ok(TryArchivePasswordsResult {
                password: Some(password.clone()),
            });
        }
    }
    Err(ERR_PASSWORD_REQUIRED.to_string())
}

fn try_rar_passwords(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
) -> Result<TryArchivePasswordsResult, String> {
    match rar::list(path, None) {
        Ok((rels, encrypted)) => {
            if !encrypted {
                return Ok(TryArchivePasswordsResult { password: None });
            }
            let total = passwords.len();
            let first = rels.first().map(String::as_str).unwrap_or("");
            for (index, password) in passwords.iter().enumerate() {
                emit_password_book_progress(app, index + 1, total);
                let bytes = password.as_bytes();
                if rar::verify_password(path, first, Some(bytes)).is_ok() {
                    return Ok(TryArchivePasswordsResult {
                        password: Some(password.clone()),
                    });
                }
            }
            Err(ERR_PASSWORD_REQUIRED.to_string())
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let total = passwords.len();
            for (index, password) in passwords.iter().enumerate() {
                emit_password_book_progress(app, index + 1, total);
                let bytes = password.as_bytes();
                match rar::list(path, Some(bytes)) {
                    Ok((rels, _)) if !rels.is_empty() => {
                        // Header decrypt succeeded; confirm content when possible.
                        let _ = rar::verify_password(path, &rels[0], Some(bytes));
                        return Ok(TryArchivePasswordsResult {
                            password: Some(password.clone()),
                        });
                    }
                    Ok(_) | Err(_) => {}
                }
            }
            Err(ERR_PASSWORD_REQUIRED.to_string())
        }
        Err(err) => Err(err),
    }
}

fn try_7z_passwords(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
) -> Result<TryArchivePasswordsResult, String> {
    match sevenz::list(path, None) {
        Ok((_solid, encrypted, _rels, originals)) => {
            if !encrypted {
                return Ok(TryArchivePasswordsResult { password: None });
            }
            let total = passwords.len();
            let first = originals.first().map(String::as_str).unwrap_or("");
            for (index, password) in passwords.iter().enumerate() {
                emit_password_book_progress(app, index + 1, total);
                if sevenz::verify_password(path, first, Some(password)).is_ok() {
                    return Ok(TryArchivePasswordsResult {
                        password: Some(password.clone()),
                    });
                }
            }
            Err(ERR_PASSWORD_REQUIRED.to_string())
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let total = passwords.len();
            for (index, password) in passwords.iter().enumerate() {
                emit_password_book_progress(app, index + 1, total);
                match sevenz::list(path, Some(password)) {
                    Ok((_solid, _encrypted, _rels, originals)) if !originals.is_empty() => {
                        let _ = sevenz::verify_password(path, &originals[0], Some(password));
                        return Ok(TryArchivePasswordsResult {
                            password: Some(password.clone()),
                        });
                    }
                    Ok(_) | Err(_) => {}
                }
            }
            Err(ERR_PASSWORD_REQUIRED.to_string())
        }
        Err(err) => Err(err),
    }
}

fn try_pdf_passwords(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
) -> Result<TryArchivePasswordsResult, String> {
    if !pdf::is_encrypted(path) {
        return Ok(TryArchivePasswordsResult { password: None });
    }
    let total = passwords.len();
    for (index, password) in passwords.iter().enumerate() {
        emit_password_book_progress(app, index + 1, total);
        if pdf::verify_password(app, path, locale, password).is_ok() {
            return Ok(TryArchivePasswordsResult {
                password: Some(password.clone()),
            });
        }
    }
    Err(ERR_PASSWORD_REQUIRED.to_string())
}
