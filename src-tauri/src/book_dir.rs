//! Sibling-directory browser: list openable entries and peek first-page covers
//! without touching the active reader session.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use image::imageops::FilterType;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::app_cache;
use crate::archive::extract::ExtractSink;
use crate::archive::{self, names, ERR_PASSWORD_REQUIRED};
use crate::archive::cache as comic_cache;
use crate::archive::{cbz, epub, folder, mobi, pdf, rar, sevenz};

static COVER_CACHE_FILL: Mutex<()> = Mutex::new(());
static COVER_PICK: Mutex<Option<CoverPickSession>> = Mutex::new(None);
const COVER_PICK_TMP: &str = "tmp";
const COVER_PICK_WORK_SUFFIX: &str = "coverpick";

#[derive(Clone)]
struct CoverPickSession {
    path: PathBuf,
    passwords: Vec<String>,
    locale: String,
    pdf_rasterize: bool,
    read_subfolder: bool,
}

/// Longest side for cover thumbs (`THUMB_SIZE_MAX` 320 × ~2× DPR headroom).
const COVER_MAX_SIDE: u32 = 640;
/// Slightly below neural result quality — covers are small UI tiles.
const COVER_WEBP_QUALITY: f32 = 82.0;

const OPENABLE_EXTS: &[&str] = &[
    "zip", "cbz", "rar", "cbr", "7z", "epub", "pdf", "mobi", "azw3", "azw",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookDirEntry {
    pub name: String,
    pub path: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverPeek {
    /// Relative key under the cover protocol (`covers/{file}`).
    pub key: String,
}

const RAW_COVER_EXTS: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeIconPeek {
    pub key: String,
}

pub fn list_dir(dir: &Path) -> Result<Vec<BookDirEntry>, String> {
    if !dir.is_dir() {
        return Err("not a directory".into());
    }
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let entries = fs::read_dir(dir).map_err(|err| err.to_string())?;
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else { continue };
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if file_type.is_dir() {
            dirs.push(BookDirEntry {
                name,
                path: path.to_string_lossy().into_owned(),
                kind: "dir".into(),
            });
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let ext = names::extension_of(&path);
        if !OPENABLE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        files.push(BookDirEntry {
            name,
            path: path.to_string_lossy().into_owned(),
            kind: "file".into(),
        });
    }
    dirs.sort_by(|a, b| names::natural_cmp(&a.name, &b.name));
    files.sort_by(|a, b| names::natural_cmp(&a.name, &b.name));
    dirs.extend(files);
    Ok(dirs)
}

pub fn peek_cover(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
) -> Result<CoverPeek, String> {
    if !path.exists() {
        return Err(names::tr(locale, "找不到该路径", "Path not found"));
    }
    let key_base = comic_cache::cache_key(path);
    let cover_root = app_cache::cover_cache_dir(app)?;

    // Prefer compacted WebP; otherwise serve raw `.src.*` immediately and compress async.
    // When WebP is ready the worker deletes raw and emits `book-dir-cover-ready`
    // so the UI can preload then swap without a blank frame.
    if let Some(name) = find_cover_file(&cover_root, &key_base, &["webp"]) {
        remove_raw_covers(&cover_root, &key_base);
        return Ok(CoverPeek {
            key: format!("covers/{name}"),
        });
    }
    if let Some(name) = find_raw_cover(&cover_root, &key_base) {
        schedule_cover_compress(app.clone(), key_base, name.clone());
        return Ok(CoverPeek {
            key: format!("covers/{name}"),
        });
    }

    let bytes = peek_cover_bytes(app, path, passwords, locale, pdf_rasterize)?;
    let ext = sniff_ext(&bytes);
    let file_name = format!("{key_base}.src.{ext}");
    atomic_write(&cover_root.join(&file_name), &bytes)?;
    schedule_cover_compress(app.clone(), key_base, file_name.clone());
    Ok(CoverPeek {
        key: format!("covers/{file_name}"),
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverPage {
    pub index: usize,
    pub name: String,
}

pub fn list_cover_pages(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    read_subfolder: bool,
) -> Result<Vec<CoverPage>, String> {
    if !path.exists() {
        return Err(names::tr(locale, "找不到该路径", "Path not found"));
    }
    let names = list_cover_page_names(app, path, passwords, locale, pdf_rasterize, read_subfolder)?;
    Ok(names
        .into_iter()
        .enumerate()
        .map(|(index, name)| CoverPage { index, name })
        .collect())
}

/// True when cover pick must extract/rasterize the whole book into `comic-cache/`.
pub fn cover_pick_needs_extract(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
) -> Result<bool, String> {
    if !path.exists() {
        return Err(names::tr(locale, "找不到该路径", "Path not found"));
    }
    if path.is_dir() {
        return Ok(false);
    }
    let Some(key) = comic_cache_key_for(path, pdf_rasterize) else {
        return Ok(false);
    };
    let root = comic_cache_root(app)?;
    if comic_cache::cached_files(&root, &key).is_some() {
        return Ok(false);
    }
    comic_cache_extract_needed(path, passwords, locale)
}

pub fn begin_cover_pick(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    read_subfolder: bool,
) -> Result<(), String> {
    if !path.exists() {
        return Err(names::tr(locale, "找不到该路径", "Path not found"));
    }
    store_cover_pick_session(path, passwords, locale, pdf_rasterize, read_subfolder);
    let cover_root = app_cache::cover_cache_dir(app)?;
    purge_legacy_pick_files(&cover_root);
    let tmp = cover_root.join(COVER_PICK_TMP);
    if tmp.is_dir() {
        let _ = fs::remove_dir_all(&tmp);
    }
    ensure_cover_pick_source(app, path, passwords, locale, pdf_rasterize)?;
    Ok(())
}

/// Prepare a picker page: fill comic-cache when needed, then return a protocol
/// key that serves the original page (no cover-cache thumb write).
pub fn peek_cover_page(
    app: &AppHandle,
    path: &Path,
    index: usize,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    read_subfolder: bool,
) -> Result<CoverPeek, String> {
    if !path.exists() {
        return Err(names::tr(locale, "找不到该路径", "Path not found"));
    }
    store_cover_pick_session(path, passwords, locale, pdf_rasterize, read_subfolder);
    ensure_cover_pick_source(app, path, passwords, locale, pdf_rasterize)?;
    Ok(CoverPeek {
        key: format!("covers/pick/{index}"),
    })
}

pub fn read_cover_pick_image(app: &AppHandle, index: usize) -> Result<(Vec<u8>, String), String> {
    let session = cover_pick_session()?;
    let bytes = read_cover_page_bytes(
        app,
        &session.path,
        index,
        &session.passwords,
        &session.locale,
        session.pdf_rasterize,
        session.read_subfolder,
    )?;
    let mime = cover_image_mime(&bytes).to_string();
    Ok((bytes, mime))
}

pub fn set_cover_page(
    app: &AppHandle,
    path: &Path,
    index: usize,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    read_subfolder: bool,
) -> Result<CoverPeek, String> {
    if !path.exists() {
        return Err(names::tr(locale, "找不到该路径", "Path not found"));
    }
    let bytes = read_cover_page_bytes(
        app,
        path,
        index,
        passwords,
        locale,
        pdf_rasterize,
        read_subfolder,
    )?;
    let encoded = encode_cover_thumb(&bytes)?;
    let key_base = comic_cache::cache_key(path);
    let cover_root = app_cache::cover_cache_dir(app)?;
    let webp_name = format!("{key_base}.webp");
    atomic_write(&cover_root.join(&webp_name), &encoded)?;
    remove_raw_covers(&cover_root, &key_base);
    let _ = end_cover_pick(app);
    emit_cover_ready(app, &webp_name);
    Ok(CoverPeek {
        key: format!("covers/{webp_name}"),
    })
}

pub fn end_cover_pick(app: &AppHandle) -> Result<(), String> {
    *COVER_PICK.lock().unwrap_or_else(|err| err.into_inner()) = None;
    let cover_root = app_cache::cover_cache_dir(app)?;
    purge_legacy_pick_files(&cover_root);
    let tmp = cover_root.join(COVER_PICK_TMP);
    if tmp.is_dir() {
        fs::remove_dir_all(&tmp).map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn store_cover_pick_session(
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    read_subfolder: bool,
) {
    *COVER_PICK.lock().unwrap_or_else(|err| err.into_inner()) = Some(CoverPickSession {
        path: path.to_path_buf(),
        passwords: passwords.to_vec(),
        locale: locale.to_string(),
        pdf_rasterize,
        read_subfolder,
    });
}

fn cover_pick_session() -> Result<CoverPickSession, String> {
    COVER_PICK
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .clone()
        .ok_or_else(|| "no cover pick".to_string())
}

/// Extract-backed books: reuse or fill `comic-cache/` before serving originals.
fn ensure_cover_pick_source(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
) -> Result<(), String> {
    if path.is_dir() {
        return Ok(());
    }
    let Some(key) = comic_cache_key_for(path, pdf_rasterize) else {
        return Ok(());
    };
    let root = comic_cache_root(app)?;
    if comic_cache::cached_files(&root, &key).is_some() {
        return Ok(());
    }
    if !comic_cache_extract_needed(path, passwords, locale)? {
        return Ok(());
    }
    if comic_cache::extract_in_progress(&root, &key) {
        return Ok(());
    }
    match fill_comic_cache(app, path, passwords, locale, pdf_rasterize, &key) {
        Ok(()) => Ok(()),
        Err(err) if err == "extract in progress" => Ok(()),
        Err(err) => Err(err),
    }
}

fn cover_image_mime(bytes: &[u8]) -> &'static str {
    match sniff_ext(bytes) {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "image/jpeg",
    }
}

fn purge_legacy_pick_files(cover_root: &Path) {
    let Ok(entries) = fs::read_dir(cover_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.contains(".pick.") && entry.path().is_file() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn cover_file_ready(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    fs::metadata(path).map(|meta| meta.len() > 0).unwrap_or(false)
}

fn find_cover_file(root: &Path, key_base: &str, exts: &[&str]) -> Option<String> {
    for ext in exts {
        let name = format!("{key_base}.{ext}");
        let path = root.join(&name);
        if path.is_file() {
            if let Ok(meta) = fs::metadata(&path) {
                if meta.len() > 0 {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn find_raw_cover(root: &Path, key_base: &str) -> Option<String> {
    for ext in RAW_COVER_EXTS {
        let name = format!("{key_base}.src.{ext}");
        let path = root.join(&name);
        if path.is_file() {
            if let Ok(meta) = fs::metadata(&path) {
                if meta.len() > 0 {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn remove_raw_covers(root: &Path, key_base: &str) {
    for ext in RAW_COVER_EXTS {
        let _ = fs::remove_file(root.join(format!("{key_base}.src.{ext}")));
    }
}

fn emit_cover_ready(app: &AppHandle, webp_name: &str) {
    let _ = app.emit(
        "book-dir-cover-ready",
        CoverPeek {
            key: format!("covers/{webp_name}"),
        },
    );
}

fn schedule_cover_compress(app: AppHandle, key_base: String, raw_name: String) {
    std::thread::spawn(move || {
        let Ok(root) = app_cache::cover_cache_dir(&app) else {
            return;
        };
        let webp_name = format!("{key_base}.webp");
        let webp_path = root.join(&webp_name);
        if cover_file_ready(&webp_path) {
            remove_raw_covers(&root, &key_base);
            emit_cover_ready(&app, &webp_name);
            return;
        }
        let raw_path = root.join(&raw_name);
        let Ok(bytes) = fs::read(&raw_path) else {
            return;
        };
        let Ok(encoded) = encode_cover_thumb(&bytes) else {
            return;
        };
        // A chosen cover may land while this worker is encoding the first page.
        if cover_file_ready(&webp_path) {
            remove_raw_covers(&root, &key_base);
            emit_cover_ready(&app, &webp_name);
            return;
        }
        if atomic_write(&webp_path, &encoded).is_err() {
            return;
        }
        remove_raw_covers(&root, &key_base);
        emit_cover_ready(&app, &webp_name);
    });
}

fn sniff_ext(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "png";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "webp";
    }
    if bytes.starts_with(b"GIF8") {
        return "gif";
    }
    if bytes.starts_with(b"BM") {
        return "bmp";
    }
    "jpg"
}

fn encode_cover_thumb(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes).map_err(|err| err.to_string())?;
    let mut rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let max_side = w.max(h);
    if max_side > COVER_MAX_SIDE {
        let scale = COVER_MAX_SIDE as f32 / max_side as f32;
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        rgba = image::imageops::resize(&rgba, nw, nh, FilterType::Triangle);
    }
    let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
    Ok(encoder.encode(COVER_WEBP_QUALITY).to_vec())
}

fn peek_cover_bytes(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
) -> Result<Vec<u8>, String> {
    read_listing_cover_bytes(app, path, passwords, locale, pdf_rasterize)
}

/// Listing covers: reuse a complete comic-cache page when present, otherwise
/// extract only the first image. Never fill `comic-cache/` with the whole book.
fn read_listing_cover_bytes(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
) -> Result<Vec<u8>, String> {
    if path.is_dir() {
        return read_folder_cover_page(path, 0, locale, false);
    }
    let ext = names::extension_of(path);
    if names::is_image_ext(&ext) {
        return fs::read(path).map_err(|err| err.to_string());
    }
    if let Some(key) = comic_cache_key_for(path, pdf_rasterize) {
        if let Some(bytes) = read_cached_comic_page(app, &key, 0)? {
            return Ok(bytes);
        }
    }
    read_direct_cover_page(app, path, 0, passwords, locale, pdf_rasterize)
}

fn cached_cover_page_names(
    app: &AppHandle,
    path: &Path,
    pdf_rasterize: bool,
) -> Result<Option<Vec<String>>, String> {
    let Some(key) = comic_cache_key_for(path, pdf_rasterize) else {
        return Ok(None);
    };
    let root = comic_cache_root(app)?;
    Ok(comic_cache::cached_file_names(&root, &key))
}

fn list_cover_page_names(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    read_subfolder: bool,
) -> Result<Vec<String>, String> {
    if path.is_dir() {
        let images = folder::collect(path, read_subfolder)?;
        if images.is_empty() {
            return Err(names::tr(locale, "没有找到图片", "No images found"));
        }
        return Ok(images.into_iter().map(|(rel, _)| rel).collect());
    }
    let ext = names::extension_of(path);
    if names::is_image_ext(&ext) {
        let name = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".into());
        return Ok(vec![name]);
    }
    if let Some(names) = cached_cover_page_names(app, path, pdf_rasterize)? {
        return Ok(names);
    }
    let kind = archive::sniff_archive_kind(path);
    match ext.as_str() {
        "zip" | "cbz" => match kind {
            archive::ArchiveKind::Rar => list_rar_pages(path, passwords),
            archive::ArchiveKind::SevenZ => list_7z_pages(path, passwords),
            _ => list_zip_pages(path),
        },
        "rar" | "cbr" => match kind {
            archive::ArchiveKind::Zip => list_zip_pages(path),
            archive::ArchiveKind::SevenZ => list_7z_pages(path, passwords),
            _ => list_rar_pages(path, passwords),
        },
        "7z" => match kind {
            archive::ArchiveKind::Zip => list_zip_pages(path),
            archive::ArchiveKind::Rar => list_rar_pages(path, passwords),
            _ => list_7z_pages(path, passwords),
        },
        "epub" => {
            let (rels, _) = epub::list(path)?;
            if rels.is_empty() {
                return Err(names::tr(locale, "没有找到图片", "No images found"));
            }
            Ok(rels)
        }
        "pdf" => list_pdf_pages(app, path, passwords, locale, pdf_rasterize),
        "mobi" | "azw3" | "azw" => {
            let listed = mobi::list(path, locale)?;
            if listed.rels.is_empty() {
                return Err(names::tr(locale, "没有找到图片", "No images found"));
            }
            Ok(listed.rels)
        }
        _ => Err(names::tr(locale, "不支持该文件", "Unsupported file")),
    }
}

fn comic_cache_root(app: &AppHandle) -> Result<PathBuf, String> {
    app_cache::subdir(app, app_cache::DIR_COMIC)
}

fn comic_cache_key_for(path: &Path, pdf_rasterize: bool) -> Option<String> {
    let ext = names::extension_of(path);
    let kind = archive::sniff_archive_kind(path);
    match ext.as_str() {
        "pdf" => Some(comic_cache::pdf_cache_key(path, pdf_rasterize)),
        "rar" | "cbr" => match kind {
            archive::ArchiveKind::Zip | archive::ArchiveKind::SevenZ => None,
            _ => Some(comic_cache::cache_key(path)),
        },
        "zip" | "cbz" => match kind {
            archive::ArchiveKind::Rar => Some(comic_cache::cache_key(path)),
            _ => None,
        },
        "7z" | "mobi" | "azw3" | "azw" => Some(comic_cache::cache_key(path)),
        _ => None,
    }
}

fn read_cached_comic_page(app: &AppHandle, key: &str, index: usize) -> Result<Option<Vec<u8>>, String> {
    let root = comic_cache_root(app)?;
    let Some(files) = comic_cache::cached_files(&root, key) else {
        return Ok(None);
    };
    let Some(file) = files.get(index) else {
        return Ok(None);
    };
    fs::read(file).map(Some).map_err(|err| err.to_string())
}

/// Prefer comic-cache pages for extract-backed books. Fill the cache when missing.
/// Used by cover pick (and as a reuse path). Listing covers must not call this.
/// Returns `Ok(None)` when this book is random-read, cache fill is busy, or the type
/// does not keep an extract cache (non-solid 7z / random-read MOBI).
fn read_comic_cache_page(
    app: &AppHandle,
    path: &Path,
    index: usize,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
) -> Result<Option<Vec<u8>>, String> {
    let Some(key) = comic_cache_key_for(path, pdf_rasterize) else {
        return Ok(None);
    };
    if let Some(bytes) = read_cached_comic_page(app, &key, index)? {
        return Ok(Some(bytes));
    }
    if !comic_cache_extract_needed(path, passwords, locale)? {
        return Ok(None);
    }
    let root = comic_cache_root(app)?;
    if comic_cache::extract_in_progress(&root, &key) {
        return Ok(None);
    }
    match fill_comic_cache(app, path, passwords, locale, pdf_rasterize, &key) {
        Ok(()) => read_cached_comic_page(app, &key, index),
        Err(err) if err == "extract in progress" => Ok(None),
        Err(err) => Err(err),
    }
}

fn comic_cache_extract_needed(
    path: &Path,
    passwords: &[String],
    locale: &str,
) -> Result<bool, String> {
    let ext = names::extension_of(path);
    let kind = archive::sniff_archive_kind(path);
    let rar_like = matches!(kind, archive::ArchiveKind::Rar)
        || ((ext == "rar" || ext == "cbr")
            && !matches!(kind, archive::ArchiveKind::Zip | archive::ArchiveKind::SevenZ));
    if ext == "pdf" || rar_like {
        return Ok(true);
    }
    let sevenz_like = matches!(kind, archive::ArchiveKind::SevenZ)
        || (ext == "7z" && !matches!(kind, archive::ArchiveKind::Zip | archive::ArchiveKind::Rar));
    if sevenz_like {
        let (solid, ..) = sevenz_list_with_password(path, passwords)?;
        return Ok(solid);
    }
    if matches!(ext.as_str(), "mobi" | "azw3" | "azw") {
        let listed = mobi::list(path, locale)?;
        return Ok(!listed.can_random_read);
    }
    Ok(false)
}

fn fill_comic_cache(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    key: &str,
) -> Result<(), String> {
    let _guard = COVER_CACHE_FILL
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let root = comic_cache_root(app)?;
    if comic_cache::cached_files(&root, key).is_some() {
        return Ok(());
    }
    if comic_cache::extract_in_progress(&root, key) {
        return Err("extract in progress".into());
    }
    let ext = names::extension_of(path);
    let kind = archive::sniff_archive_kind(path);
    if ext == "pdf" {
        let password = resolve_pdf_password(app, path, passwords, locale)?;
        match pdf::plan_open(app, path, locale, password.as_deref(), pdf_rasterize)? {
            pdf::PdfPlan::Pdfium { page_count, .. } => {
                let originals = pdf::list_rels_for_pdfium(page_count);
                let job = CoverCacheJob::new(app.clone(), &root, key, &originals)?;
                pdf::render_pages(path.to_path_buf(), page_count, password, &job);
                job.finish_error()?;
            }
            pdf::PdfPlan::PdfiumImages { rels } => {
                let job = CoverCacheJob::new(app.clone(), &root, key, &rels)?;
                pdf::extract_pdfium_images(path.to_path_buf(), password, &job);
                job.finish_error()?;
            }
            pdf::PdfPlan::Embedded { images } => {
                let originals: Vec<String> = images.iter().map(|image| image.rel.clone()).collect();
                let job = CoverCacheJob::new(app.clone(), &root, key, &originals)?;
                pdf::write_embedded(images, &job);
                job.finish_error()?;
            }
        }
    } else if kind == archive::ArchiveKind::Rar
        || ((ext == "rar" || ext == "cbr")
            && !matches!(kind, archive::ArchiveKind::Zip | archive::ArchiveKind::SevenZ))
    {
        let (rels, password) = rar_list_with_password(path, passwords)?;
        let job = CoverCacheJob::new(app.clone(), &root, key, &rels)?;
        rar::extract(path.to_path_buf(), rels, password, &job);
        job.finish_error()?;
    } else if kind == archive::ArchiveKind::SevenZ
        || (ext == "7z" && !matches!(kind, archive::ArchiveKind::Zip | archive::ArchiveKind::Rar))
    {
        let (_solid, _enc, rels, originals, password) = sevenz_list_with_password(path, passwords)?;
        let planned = if rels.is_empty() { &originals } else { &rels };
        let job = CoverCacheJob::new(app.clone(), &root, key, planned)?;
        sevenz::extract(path.to_path_buf(), originals, password, &job);
        job.finish_error()?;
    } else if matches!(ext.as_str(), "mobi" | "azw3" | "azw") {
        let listed = mobi::list(path, locale)?;
        let job = CoverCacheJob::new(app.clone(), &root, key, &listed.rels)?;
        mobi::extract(path.to_path_buf(), listed.book, &job);
        job.finish_error()?;
    } else {
        return Err(names::tr(locale, "不支持该文件", "Unsupported file"));
    }
    if comic_cache::cached_files(&root, key).is_none() {
        return Err(names::tr(locale, "没有找到图片", "No images found"));
    }
    Ok(())
}

fn rar_list_with_password(
    path: &Path,
    passwords: &[String],
) -> Result<(Vec<String>, Option<String>), String> {
    match rar::list(path, None) {
        Ok((rels, encrypted)) => {
            if rels.is_empty() {
                return Err("no images".into());
            }
            let password = if encrypted {
                let first = rels.first().cloned().ok_or_else(|| "no images".to_string())?;
                Some(resolve_password(passwords, |candidate| {
                    rar::verify_password(path, &first, Some(candidate.as_bytes()))
                })?)
            } else {
                None
            };
            Ok((rels, password))
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let pw = resolve_password(passwords, |candidate| {
                rar::list(path, Some(candidate.as_bytes())).map(|_| ())
            })?;
            let (rels, _) = rar::list(path, Some(pw.as_bytes()))?;
            if rels.is_empty() {
                return Err("no images".into());
            }
            Ok((rels, Some(pw)))
        }
        Err(err) => Err(err),
    }
}

fn sevenz_list_with_password(
    path: &Path,
    passwords: &[String],
) -> Result<(bool, bool, Vec<String>, Vec<String>, Option<String>), String> {
    match sevenz::list(path, None) {
        Ok((solid, encrypted, rels, originals)) => {
            if originals.is_empty() {
                return Err("no images".into());
            }
            let password = if encrypted {
                Some(resolve_password(passwords, |candidate| {
                    sevenz::verify_password(path, &originals[0], Some(candidate))
                })?)
            } else {
                None
            };
            Ok((solid, encrypted, rels, originals, password))
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let pw = resolve_password(passwords, |candidate| {
                sevenz::list(path, Some(candidate)).map(|_| ())
            })?;
            let (solid, encrypted, rels, originals) = sevenz::list(path, Some(&pw))?;
            if originals.is_empty() {
                return Err("no images".into());
            }
            Ok((solid, encrypted, rels, originals, Some(pw)))
        }
        Err(err) => Err(err),
    }
}

struct CoverCacheJob {
    app: AppHandle,
    cache: Arc<comic_cache::CacheBackend>,
    work_dir: PathBuf,
    final_dir: PathBuf,
    names: Vec<String>,
    cancelled: AtomicBool,
    error: Mutex<Option<String>>,
}

impl CoverCacheJob {
    fn new(app: AppHandle, cache_root: &Path, key: &str, originals: &[String]) -> Result<Self, String> {
        let count = originals.len();
        let work_dir = cache_root.join(format!("{key}-{COVER_PICK_WORK_SUFFIX}"));
        let final_dir = cache_root.join(key);
        if work_dir.exists() {
            fs::remove_dir_all(&work_dir).map_err(|err| err.to_string())?;
        }
        fs::create_dir_all(&work_dir).map_err(|err| err.to_string())?;
        comic_cache::evict(cache_root, &work_dir);
        Ok(Self {
            app,
            cache: Arc::new(comic_cache::CacheBackend::new(count)),
            work_dir,
            final_dir,
            names: names::plan_extract_names(originals),
            cancelled: AtomicBool::new(false),
            error: Mutex::new(None),
        })
    }

    fn finish_error(&self) -> Result<(), String> {
        if let Some(err) = self.error.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Err(err);
        }
        Ok(())
    }
}

impl ExtractSink for CoverCacheJob {
    fn app(&self) -> &AppHandle {
        &self.app
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn next_index(&self) -> Option<usize> {
        self.cache.next_unready()
    }

    fn begin_page(&self, index: usize) {
        self.cache.set_running(Some(index));
    }

    fn destination(&self, index: usize, original: &str) -> (PathBuf, String) {
        let name = self.names.get(index).cloned().unwrap_or_else(|| {
            names::plan_extract_names(&[original.to_string()]).remove(0)
        });
        (names::join_extract_path(&self.work_dir, &name), name)
    }

    fn mark_written(&self, index: usize, path: PathBuf) {
        self.cache.mark(index, path);
    }

    fn succeed(&self, files: Vec<String>) {
        if self.cancelled() {
            self.abort();
            return;
        }
        if let Err(err) = comic_cache::publish(&self.work_dir, &self.final_dir, &files) {
            self.fail(err);
            return;
        }
        self.cache.remap_prefix(&self.work_dir, &self.final_dir);
        self.cache.finish(None);
    }

    fn fail(&self, message: String) {
        *self.error.lock().unwrap_or_else(|err| err.into_inner()) = Some(message.clone());
        self.cache.finish(Some(message));
        let _ = fs::remove_dir_all(&self.work_dir);
    }

    fn abort(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.cache.cancel();
        let _ = fs::remove_dir_all(&self.work_dir);
    }
}

fn read_cover_page_bytes(
    app: &AppHandle,
    path: &Path,
    index: usize,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
    read_subfolder: bool,
) -> Result<Vec<u8>, String> {
    if path.is_dir() {
        return read_folder_cover_page(path, index, locale, read_subfolder);
    }
    let ext = names::extension_of(path);
    if names::is_image_ext(&ext) {
        if index != 0 {
            return Err(names::tr(locale, "没有找到图片", "No images found"));
        }
        return fs::read(path).map_err(|err| err.to_string());
    }
    if let Some(bytes) = read_comic_cache_page(
        app,
        path,
        index,
        passwords,
        locale,
        pdf_rasterize,
    )? {
        return Ok(bytes);
    }
    read_direct_cover_page(app, path, index, passwords, locale, pdf_rasterize)
}

fn read_direct_cover_page(
    app: &AppHandle,
    path: &Path,
    index: usize,
    passwords: &[String],
    locale: &str,
    pdf_rasterize: bool,
) -> Result<Vec<u8>, String> {
    let ext = names::extension_of(path);
    let kind = archive::sniff_archive_kind(path);
    match ext.as_str() {
        "zip" | "cbz" => match kind {
            archive::ArchiveKind::Rar => read_rar_page(path, passwords, index),
            archive::ArchiveKind::SevenZ => read_7z_page(path, passwords, index),
            _ => read_zip_page(path, passwords, index),
        },
        "rar" | "cbr" => match kind {
            archive::ArchiveKind::Zip => read_zip_page(path, passwords, index),
            archive::ArchiveKind::SevenZ => read_7z_page(path, passwords, index),
            _ => read_rar_page(path, passwords, index),
        },
        "7z" => match kind {
            archive::ArchiveKind::Zip => read_zip_page(path, passwords, index),
            archive::ArchiveKind::Rar => read_rar_page(path, passwords, index),
            _ => read_7z_page(path, passwords, index),
        },
        "epub" => read_epub_page(path, locale, index),
        "pdf" => read_pdf_page(app, path, passwords, locale, pdf_rasterize, index),
        "mobi" | "azw3" | "azw" => read_mobi_page(path, locale, index),
        _ => Err(names::tr(locale, "不支持该文件", "Unsupported file")),
    }
}

fn read_folder_cover_page(
    path: &Path,
    index: usize,
    locale: &str,
    read_subfolder: bool,
) -> Result<Vec<u8>, String> {
    let images = folder::collect(path, read_subfolder)?;
    let Some((_, img_path)) = images.get(index) else {
        return Err(names::tr(locale, "没有找到图片", "No images found"));
    };
    fs::read(img_path).map_err(|err| err.to_string())
}

fn list_zip_pages(path: &Path) -> Result<Vec<String>, String> {
    let listed = cbz::list(path)?;
    if listed.rels.is_empty() {
        return Err("no images".into());
    }
    Ok(listed.rels)
}

fn read_zip_page(path: &Path, passwords: &[String], index: usize) -> Result<Vec<u8>, String> {
    let listed = cbz::list(path)?;
    if listed.rels.is_empty() {
        return Err("no images".into());
    }
    let password = if listed.encrypted {
        Some(resolve_password(passwords, |pw| {
            cbz::verify_password(path, &listed.indices, pw)
        })?)
    } else {
        None
    };
    let book = cbz::ZipBook {
        path: path.to_path_buf(),
        indices: listed.indices,
        password,
    };
    book.read(index)
}

fn read_epub_page(path: &Path, locale: &str, index: usize) -> Result<Vec<u8>, String> {
    let (rels, book) = epub::open_book(path)?;
    if rels.is_empty() {
        return Err(names::tr(locale, "没有找到图片", "No images found"));
    }
    book.read(index)
}

fn read_mobi_page(path: &Path, locale: &str, index: usize) -> Result<Vec<u8>, String> {
    let listed = mobi::list(path, locale)?;
    if listed.book.ranges.is_empty() {
        return Err(names::tr(locale, "没有找到图片", "No images found"));
    }
    listed.book.read(index)
}

fn list_7z_pages(path: &Path, passwords: &[String]) -> Result<Vec<String>, String> {
    match sevenz::list(path, None) {
        Ok((_solid, _encrypted, rels, originals)) => {
            if originals.is_empty() {
                return Err("no images".into());
            }
            Ok(if rels.is_empty() { originals } else { rels })
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let pw = resolve_password(passwords, |candidate| {
                sevenz::list(path, Some(candidate)).map(|_| ())
            })?;
            let (_solid, _enc, rels, originals) = sevenz::list(path, Some(&pw))?;
            if originals.is_empty() {
                return Err("no images".into());
            }
            Ok(if rels.is_empty() { originals } else { rels })
        }
        Err(err) => Err(err),
    }
}

fn read_7z_page(path: &Path, passwords: &[String], index: usize) -> Result<Vec<u8>, String> {
    match sevenz::list(path, None) {
        Ok((_solid, encrypted, _rels, originals)) => {
            if originals.is_empty() {
                return Err("no images".into());
            }
            let password = if encrypted {
                let pw = resolve_password(passwords, |candidate| {
                    sevenz::verify_password(path, &originals[0], Some(candidate))
                })?;
                Some(pw)
            } else {
                None
            };
            let book = sevenz::SevenBook {
                path: path.to_path_buf(),
                names: originals,
                password,
            };
            book.read(index)
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let pw = resolve_password(passwords, |candidate| {
                sevenz::list(path, Some(candidate)).map(|_| ())
            })?;
            let (_solid, _enc, _rels, originals) = sevenz::list(path, Some(&pw))?;
            if originals.is_empty() {
                return Err("no images".into());
            }
            let book = sevenz::SevenBook {
                path: path.to_path_buf(),
                names: originals,
                password: Some(pw),
            };
            book.read(index)
        }
        Err(err) => Err(err),
    }
}

fn list_rar_pages(path: &Path, passwords: &[String]) -> Result<Vec<String>, String> {
    match rar::list(path, None) {
        Ok((rels, _encrypted)) => {
            if rels.is_empty() {
                return Err("no images".into());
            }
            Ok(rels)
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let pw = resolve_password(passwords, |candidate| {
                rar::list(path, Some(candidate.as_bytes())).map(|_| ())
            })?;
            let (rels, _) = rar::list(path, Some(pw.as_bytes()))?;
            if rels.is_empty() {
                return Err("no images".into());
            }
            Ok(rels)
        }
        Err(err) => Err(err),
    }
}

fn read_rar_page(path: &Path, passwords: &[String], index: usize) -> Result<Vec<u8>, String> {
    match rar::list(path, None) {
        Ok((rels, encrypted)) => {
            let rel = rels
                .get(index)
                .cloned()
                .ok_or_else(|| "no images".to_string())?;
            if encrypted {
                let first = rels.first().cloned().ok_or_else(|| "no images".to_string())?;
                let pw = resolve_password(passwords, |candidate| {
                    rar::verify_password(path, &first, Some(candidate.as_bytes()))
                })?;
                rar::read_entry(path, &rel, Some(pw.as_bytes()))
            } else {
                rar::read_entry(path, &rel, None)
            }
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let pw = resolve_password(passwords, |candidate| {
                rar::list(path, Some(candidate.as_bytes())).map(|_| ())
            })?;
            let (rels, _) = rar::list(path, Some(pw.as_bytes()))?;
            let rel = rels
                .get(index)
                .cloned()
                .ok_or_else(|| "no images".to_string())?;
            rar::read_entry(path, &rel, Some(pw.as_bytes()))
        }
        Err(err) => Err(err),
    }
}

fn resolve_pdf_password(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
) -> Result<Option<String>, String> {
    if !pdf::is_encrypted(path) {
        return Ok(None);
    }
    let pw = resolve_password(passwords, |candidate| {
        pdf::verify_password(app, path, locale, candidate)
    })?;
    Ok(Some(pw))
}

fn list_pdf_pages(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    rasterize: bool,
) -> Result<Vec<String>, String> {
    let password = resolve_pdf_password(app, path, passwords, locale)?;
    pdf::cover_page_names(app, path, locale, password.as_deref(), rasterize)
}

fn read_pdf_page(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    rasterize: bool,
    index: usize,
) -> Result<Vec<u8>, String> {
    let password = resolve_pdf_password(app, path, passwords, locale)?;
    pdf::cover_page_bytes(app, path, locale, password.as_deref(), rasterize, index)
}

fn resolve_password(
    passwords: &[String],
    mut try_one: impl FnMut(&str) -> Result<(), String>,
) -> Result<String, String> {
    if passwords.is_empty() {
        return Err(ERR_PASSWORD_REQUIRED.to_string());
    }
    for password in passwords {
        if try_one(password).is_ok() {
            return Ok(password.clone());
        }
    }
    Err(ERR_PASSWORD_REQUIRED.to_string())
}

fn atomic_write(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let tmp = dest.with_extension(format!(
        "{}.tmp",
        dest.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin")
    ));
    {
        let mut file = fs::File::create(&tmp).map_err(|err| err.to_string())?;
        file.write_all(bytes).map_err(|err| err.to_string())?;
        file.sync_all().ok();
    }
    fs::rename(&tmp, dest).map_err(|err| err.to_string())
}

pub fn file_type_icon(app: &AppHandle, ext: &str, force: bool) -> Result<TypeIconPeek, String> {
    let ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if ext.is_empty() || ext.contains('/') || ext.contains('\\') || ext.contains("..") || ext.len() > 16 {
        return Err("bad extension".into());
    }
    let root = app_cache::type_icon_cache_dir(app)?;
    let file_name = format!("{ext}.png");
    let dest = root.join(&file_name);
    if !force && dest.is_file() {
        if let Ok(meta) = fs::metadata(&dest) {
            if meta.len() > 0 {
                return Ok(TypeIconPeek {
                    key: format!("icons/{file_name}"),
                });
            }
        }
    }
    let png = extract_type_icon_png(&ext)?;
    atomic_write(&dest, &png)?;
    Ok(TypeIconPeek {
        key: format!("icons/{file_name}"),
    })
}

fn extract_type_icon_png(ext: &str) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        // Sentinel `folder` → system default folder icon (not a file extension).
        if ext == "folder" {
            return windows_shell_icon_png("folder", true);
        }
        return windows_shell_icon_png(&format!("file.{ext}"), false);
    }
    #[cfg(not(windows))]
    {
        let _ = ext;
        Err("type icon unavailable".into())
    }
}

#[cfg(windows)]
fn windows_shell_icon_png(fake_name: &str, directory: bool) -> Result<Vec<u8>, String> {
    use std::mem::size_of;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL};

    let wide: Vec<u16> = fake_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut info = SHFILEINFOW::default();
    let attrs = if directory {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let flags = SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES;
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attrs,
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if result == 0 || info.hIcon.is_invalid() {
        return Err("SHGetFileInfo failed".into());
    }
    let hicon = info.hIcon;
    let size = 32i32;
    let rgba = unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            let _ = DestroyIcon(hicon);
            return Err("GetDC failed".into());
        }
        let hdc = CreateCompatibleDC(Some(screen));
        let hbmp = CreateCompatibleBitmap(screen, size, size);
        let old = SelectObject(hdc, HGDIOBJ(hbmp.0));
        let _ = DrawIconEx(hdc, 0, 0, hicon, size, size, 0, None, DI_NORMAL);
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0 as u32,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let mut bmi = BITMAPINFO {
            bmiHeader: header,
            bmiColors: [Default::default()],
        };
        let got = GetDIBits(
            hdc,
            hbmp,
            0,
            size as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        let _ = DeleteDC(hdc);
        ReleaseDC(None, screen);
        let _ = DestroyIcon(hicon);
        if got == 0 {
            return Err("GetDIBits failed".into());
        }
        // BGRA -> RGBA
        for chunk in pixels.chunks_exact_mut(4) {
            chunk.swap(0, 2);
        }
        pixels
    };
    let image = image::RgbaImage::from_raw(size as u32, size as u32, rgba)
        .ok_or_else(|| "invalid icon bitmap".to_string())?;
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut out),
            image::ImageFormat::Png,
        )
        .map_err(|err| err.to_string())?;
    Ok(out)
}

pub fn resolve_cached_file(app: &AppHandle, key: &str) -> Result<(PathBuf, String), String> {
    let key = key.trim().trim_start_matches('/');
    if key.is_empty() || key.contains("..") {
        return Err("bad key".into());
    }
    let (root, rest) = if let Some(rest) = key.strip_prefix("covers/") {
        (app_cache::cover_cache_dir(app)?, rest)
    } else if let Some(rest) = key.strip_prefix("icons/") {
        (app_cache::type_icon_cache_dir(app)?, rest)
    } else {
        return Err("bad key prefix".into());
    };
    if rest.is_empty() || rest.contains(['/', '\\']) || rest.contains("..") {
        return Err("bad key".into());
    }
    let path = root.join(rest);
    if !path.is_file() {
        return Err("missing".into());
    }
    let mime = names::mime_of(rest).to_string();
    Ok((path, mime))
}
