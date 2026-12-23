//! Convert archives / ebooks / PDFs into CBZ (zip), outside the reader session.

mod job;
mod pack;
pub(crate) mod window;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Emitter};

use crate::archive::extract::ExtractSink;
use crate::archive::names::{self, extension_of};
use crate::archive::{self, ArchiveKind};
use crate::app_cache;

use job::ConvertJob;
use pack::pack_cbz_files;

pub use app_cache::DIR_CONVERT;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertProgress {
    pub path: String,
    pub phase: String,
    pub done: usize,
    pub total: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertResult {
    pub path: String,
    pub outcome: String,
    pub output: Option<String>,
}

fn emit_progress(
    app: &AppHandle,
    path: &str,
    phase: &str,
    done: usize,
    total: usize,
    error: Option<String>,
) {
    let _ = app.emit(
        "convert-progress",
        ConvertProgress {
            path: path.to_string(),
            phase: phase.to_string(),
            done,
            total,
            error,
        },
    );
}

fn normalize_password(password: Option<&str>) -> Option<String> {
    password
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn target_cbz(path: &Path) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "invalid path".to_string())?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "invalid file name".to_string())?;
    Ok(parent.join(format!("{stem}.cbz")))
}

fn err_target_exists(locale: &str) -> String {
    names::tr(locale, "目标 CBZ 已存在", "Target CBZ already exists")
}

fn err_no_images(locale: &str) -> String {
    names::tr(locale, "找不到图片", "No images found")
}

fn convert_root(app: &AppHandle) -> Result<PathBuf, String> {
    app_cache::subdir(app, DIR_CONVERT)
}

const CONVERT_SOURCE_EXTS: &[&str] = &[
    "zip", "cbr", "rar", "7z", "pdf", "epub", "mobi", "azw3", "azw",
];

fn is_convert_source(path: &Path) -> bool {
    CONVERT_SOURCE_EXTS.contains(&extension_of(path).as_str())
}

fn hidden_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}

fn collect_convert_dir(
    dir: &Path,
    recursive: bool,
    out: &mut Vec<PathBuf>,
    seen: &mut HashSet<PathBuf>,
) {
    let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !seen.insert(canon) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if hidden_name(&path) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if recursive {
                collect_convert_dir(&path, true, out, seen);
            }
            continue;
        }
        if meta.is_file() && is_convert_source(&path) {
            out.push(path);
        }
    }
}

fn collect_convert_sources(paths: Vec<String>, recursive: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen_dirs = HashSet::new();
    let mut seen_files = HashSet::new();
    for raw in paths {
        let path = PathBuf::from(raw.trim());
        if path.as_os_str().is_empty() {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_convert_dir(&path, recursive, &mut out, &mut seen_dirs);
            continue;
        }
        if meta.is_file() && is_convert_source(&path) {
            out.push(path);
        }
    }
    let mut unique = Vec::new();
    for path in out {
        let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if seen_files.insert(key) {
            unique.push(path.to_string_lossy().into_owned());
        }
    }
    unique
}

fn unique_work_dir(root: &Path) -> Result<PathBuf, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = root.join(format!("job-{nanos}-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

fn trash_path(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|err| err.to_string())
}

fn pack_work_dir(
    app: &AppHandle,
    source_path: &str,
    locale: &str,
    work: &ConvertJob,
    dest: &Path,
    encrypt: Option<&str>,
) -> Result<(), String> {
    let files = work.ordered_entries()?;
    let total = files.len();
    if total == 0 {
        return Err(err_no_images(locale));
    }
    emit_progress(app, source_path, "packing", 0, total, None);
    let mut last_pack = std::time::Instant::now();
    pack_cbz_files(&files, dest, encrypt, &mut |done| {
        if crate::archive::measure::progress_due(&mut last_pack, done >= total) {
            emit_progress(app, source_path, "packing", done, total, None);
        }
    })?;
    Ok(())
}

fn write_pages_from_reader(
    app: &AppHandle,
    source_path: &str,
    work: &ConvertJob,
    total: usize,
    mut read: impl FnMut(usize) -> Result<(String, Vec<u8>), String>,
) -> Result<(), String> {
    emit_progress(app, source_path, "extracting", 0, total, None);
    let mut names = Vec::with_capacity(total);
    for index in 0..total {
        work.begin_page(index);
        let (original, bytes) = read(index)?;
        let (dest, name) = work.destination(index, &original);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        fs::write(&dest, &bytes).map_err(|err| err.to_string())?;
        names.push(name);
        work.mark_written(index, dest);
    }
    work.succeed(names);
    Ok(())
}

fn finish_with_optional_trash(
    app: &AppHandle,
    source: &Path,
    source_key: &str,
    delete_source: bool,
) -> Result<ConvertResult, String> {
    let output = target_cbz(source)?;
    if delete_source {
        emit_progress(app, source_key, "deleting", 0, 0, None);
        trash_path(source)?;
    }
    emit_progress(app, source_key, "done", 0, 0, None);
    Ok(ConvertResult {
        path: source_key.to_string(),
        outcome: "ok".into(),
        output: Some(output.to_string_lossy().into_owned()),
    })
}

fn convert_zip_plain(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    // Encrypting requires a rewrite — cannot just rename/copy the zip.
    if encrypt.is_some() {
        return convert_zip_encrypted(app, path, source_key, locale, "", delete_source, encrypt);
    }
    let dest = target_cbz(path)?;
    if dest.exists() {
        return Err(err_target_exists(locale));
    }
    emit_progress(app, source_key, "processing", 0, 0, None);
    if delete_source {
        fs::rename(path, &dest).map_err(|err| err.to_string())?;
    } else {
        fs::copy(path, &dest).map_err(|err| err.to_string())?;
    }
    emit_progress(app, source_key, "done", 0, 0, None);
    Ok(ConvertResult {
        path: source_key.to_string(),
        outcome: "ok".into(),
        output: Some(dest.to_string_lossy().into_owned()),
    })
}

fn convert_via_job_extract(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    phase: &str,
    originals: &[String],
    delete_source: bool,
    encrypt: Option<&str>,
    extract: impl FnOnce(&ConvertJob),
) -> Result<ConvertResult, String> {
    let total = originals.len();
    let dest = target_cbz(path)?;
    if dest.exists() {
        return Err(err_target_exists(locale));
    }
    let root = convert_root(app)?;
    let work_dir = unique_work_dir(&root)?;
    let job = ConvertJob::new(app.clone(), source_key, phase, originals, work_dir)?;
    emit_progress(app, source_key, phase, 0, total, None);
    extract(&job);
    if let Some(err) = job.take_error() {
        let _ = job.cleanup();
        return Err(err);
    }
    if !job.is_ok() {
        let _ = job.cleanup();
        return Err("extract failed".into());
    }
    let pack_result = pack_work_dir(app, source_key, locale, &job, &dest, encrypt);
    let _ = job.cleanup();
    pack_result?;
    finish_with_optional_trash(app, path, source_key, delete_source)
}

fn convert_zip_encrypted(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    password: &str,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    let listed = archive::cbz::list(path)?;
    if listed.rels.is_empty() {
        return Err(err_no_images(locale));
    }
    let source_password = password.trim();
    let source_password = if source_password.is_empty() {
        None
    } else {
        archive::cbz::verify_password(path, &listed.indices, source_password)?;
        Some(source_password.to_owned())
    };
    let book = archive::cbz::ZipBook {
        path: path.to_path_buf(),
        indices: listed.indices,
        password: source_password,
    };
    let total = listed.rels.len();
    let dest = target_cbz(path)?;
    if dest.exists() {
        return Err(err_target_exists(locale));
    }
    let root = convert_root(app)?;
    let work_dir = unique_work_dir(&root)?;
    let job = ConvertJob::new(app.clone(), source_key, "extracting", &listed.rels, work_dir)?;
    write_pages_from_reader(app, source_key, &job, total, |index| {
        let bytes = book.read(index)?;
        let original = listed.rels[index].clone();
        Ok((original, bytes))
    })?;
    let pack_result = pack_work_dir(app, source_key, locale, &job, &dest, encrypt);
    let _ = job.cleanup();
    pack_result?;
    finish_with_optional_trash(app, path, source_key, delete_source)
}

fn convert_rar(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    password: Option<&str>,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    let password_owned = password.map(str::to_owned);
    let password_bytes = password_owned.as_ref().map(|v| v.as_bytes());
    let (rels, encrypted) = archive::rar::list(path, password_bytes)?;
    if rels.is_empty() {
        return Err(err_no_images(locale));
    }
    if encrypted && password.is_none() {
        return Err(archive::ERR_PASSWORD_REQUIRED.to_string());
    }
    if encrypted || password.is_some() {
        archive::rar::verify_password(path, &rels[0], password_bytes)?;
    }
    let names = rels.clone();
    let extract_names = names.clone();
    let archive_path = path.to_path_buf();
    convert_via_job_extract(
        app,
        path,
        source_key,
        locale,
        "unpacking",
        &names,
        delete_source,
        encrypt,
        move |job| {
            archive::rar::extract(archive_path, extract_names, password_owned, job);
        },
    )
}

fn convert_7z(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    password: Option<&str>,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    let (solid, encrypted, rels, originals) = archive::sevenz::list(path, password)?;
    if rels.is_empty() {
        return Err(err_no_images(locale));
    }
    if encrypted && password.is_none() {
        return Err(archive::ERR_PASSWORD_REQUIRED.to_string());
    }
    if encrypted || password.is_some() {
        archive::sevenz::verify_password(path, &originals[0], password)?;
    }
    if !solid {
        let book = archive::sevenz::SevenBook {
            path: path.to_path_buf(),
            names: originals.clone(),
            password: password.map(str::to_owned),
        };
        let total = originals.len();
        let dest = target_cbz(path)?;
        if dest.exists() {
            return Err(err_target_exists(locale));
        }
        let root = convert_root(app)?;
        let work_dir = unique_work_dir(&root)?;
        let job = ConvertJob::new(app.clone(), source_key, "extracting", &originals, work_dir)?;
        write_pages_from_reader(app, source_key, &job, total, |index| {
            let bytes = book.read(index)?;
            Ok((originals[index].clone(), bytes))
        })?;
        let pack_result = pack_work_dir(app, source_key, locale, &job, &dest, encrypt);
        let _ = job.cleanup();
        pack_result?;
        return finish_with_optional_trash(app, path, source_key, delete_source);
    }
    let archive_path = path.to_path_buf();
    let password_owned = password.map(str::to_owned);
    let extract_names = originals.clone();
    convert_via_job_extract(
        app,
        path,
        source_key,
        locale,
        "unpacking",
        &originals,
        delete_source,
        encrypt,
        move |job| {
            archive::sevenz::extract(archive_path, extract_names, password_owned, job);
        },
    )
}

fn convert_pdf(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    password: Option<&str>,
    rasterize: bool,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    let plan = archive::pdf::plan_open(app, path, locale, password, rasterize)?;
    let dest = target_cbz(path)?;
    if dest.exists() {
        return Err(err_target_exists(locale));
    }
    let password_owned = password.map(str::to_owned);
    let archive_path = path.to_path_buf();
    match plan {
        archive::pdf::PdfPlan::Embedded { images } => {
            if images.is_empty() {
                return Err(err_no_images(locale));
            }
            let total = images.len();
            let root = convert_root(app)?;
            let work_dir = unique_work_dir(&root)?;
            let originals: Vec<String> = images.iter().map(|image| image.rel.clone()).collect();
            let job = ConvertJob::new(app.clone(), source_key, "extracting", &originals, work_dir)?;
            emit_progress(app, source_key, "extracting", 0, total, None);
            archive::pdf::write_embedded(images, &job);
            if let Some(err) = job.take_error() {
                let _ = job.cleanup();
                return Err(err);
            }
            let pack_result = pack_work_dir(app, source_key, locale, &job, &dest, encrypt);
            let _ = job.cleanup();
            pack_result?;
            finish_with_optional_trash(app, path, source_key, delete_source)
        }
        archive::pdf::PdfPlan::Pdfium { page_count, .. } => {
            let phase = if rasterize { "rasterizing" } else { "extracting" };
            let originals = archive::pdf::list_rels_for_pdfium(page_count);
            convert_via_job_extract(
                app,
                path,
                source_key,
                locale,
                phase,
                &originals,
                delete_source,
                encrypt,
                move |job| {
                    archive::pdf::render_pages(archive_path, page_count, password_owned, job);
                },
            )
        }
        archive::pdf::PdfPlan::PdfiumImages { rels } => {
            let total = rels.len();
            if total == 0 {
                return Err(err_no_images(locale));
            }
            convert_via_job_extract(
                app,
                path,
                source_key,
                locale,
                "extracting",
                &rels,
                delete_source,
                encrypt,
                move |job| {
                    archive::pdf::extract_pdfium_images(archive_path, password_owned, job);
                },
            )
        }
    }
}

fn convert_epub(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    let (rels, book) = archive::epub::open_book(path)?;
    if rels.is_empty() {
        return Err(err_no_images(locale));
    }
    let total = rels.len();
    let dest = target_cbz(path)?;
    if dest.exists() {
        return Err(err_target_exists(locale));
    }
    let root = convert_root(app)?;
    let work_dir = unique_work_dir(&root)?;
    let job = ConvertJob::new(app.clone(), source_key, "extracting", &rels, work_dir)?;
    write_pages_from_reader(app, source_key, &job, total, |index| {
        let bytes = book.read(index)?;
        Ok((rels[index].clone(), bytes))
    })?;
    let pack_result = pack_work_dir(app, source_key, locale, &job, &dest, encrypt);
    let _ = job.cleanup();
    pack_result?;
    finish_with_optional_trash(app, path, source_key, delete_source)
}

fn convert_mobi(
    app: &AppHandle,
    path: &Path,
    source_key: &str,
    locale: &str,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    let listed = archive::mobi::list(path, locale)?;
    if listed.rels.is_empty() {
        return Err(err_no_images(locale));
    }
    let book = listed.book;
    let rels = listed.rels;
    let total = rels.len();
    let dest = target_cbz(path)?;
    if dest.exists() {
        return Err(err_target_exists(locale));
    }
    let root = convert_root(app)?;
    let work_dir = unique_work_dir(&root)?;
    let job = ConvertJob::new(app.clone(), source_key, "extracting", &rels, work_dir)?;
    write_pages_from_reader(app, source_key, &job, total, |index| {
        let bytes = book.read(index)?;
        Ok((rels[index].clone(), bytes))
    })?;
    let pack_result = pack_work_dir(app, source_key, locale, &job, &dest, encrypt);
    let _ = job.cleanup();
    pack_result?;
    finish_with_optional_trash(app, path, source_key, delete_source)
}

fn convert_one_sync(
    app: &AppHandle,
    path: &Path,
    locale: &str,
    password: Option<&str>,
    pdf_rasterize: bool,
    delete_source: bool,
    encrypt: Option<&str>,
) -> Result<ConvertResult, String> {
    if !path.is_file() {
        return Err(names::tr(locale, "不是文件", "Not a file"));
    }
    let source_key = path.to_string_lossy().into_owned();
    let ext = extension_of(path);
    let kind = archive::sniff_archive_kind(path);
    let password = normalize_password(password);
    let password = password.as_deref();

    if ext == "cbz" && kind != ArchiveKind::Rar && kind != ArchiveKind::SevenZ {
        emit_progress(app, &source_key, "skipped", 0, 0, None);
        return Ok(ConvertResult {
            path: source_key,
            outcome: "skipped".into(),
            output: None,
        });
    }

    match ext.as_str() {
        "cbz" => match kind {
            ArchiveKind::Rar => {
                convert_rar(app, path, &source_key, locale, password, delete_source, encrypt)
            }
            ArchiveKind::SevenZ => {
                convert_7z(app, path, &source_key, locale, password, delete_source, encrypt)
            }
            _ => {
                emit_progress(app, &source_key, "skipped", 0, 0, None);
                Ok(ConvertResult {
                    path: source_key,
                    outcome: "skipped".into(),
                    output: None,
                })
            }
        },
        "zip" => match kind {
            ArchiveKind::Rar => {
                convert_rar(app, path, &source_key, locale, password, delete_source, encrypt)
            }
            ArchiveKind::SevenZ => {
                convert_7z(app, path, &source_key, locale, password, delete_source, encrypt)
            }
            _ => {
                let listed = archive::cbz::list(path)?;
                if listed.encrypted {
                    match password {
                        None => Err(archive::ERR_PASSWORD_REQUIRED.to_string()),
                        Some(pwd) => convert_zip_encrypted(app, path, &source_key, locale, pwd, delete_source, encrypt),
                    }
                } else {
                    convert_zip_plain(app, path, &source_key, locale, delete_source, encrypt)
                }
            }
        },
        "rar" | "cbr" => match kind {
            ArchiveKind::Zip => {
                let listed = archive::cbz::list(path)?;
                if listed.encrypted {
                    match password {
                        None => Err(archive::ERR_PASSWORD_REQUIRED.to_string()),
                        Some(pwd) => convert_zip_encrypted(app, path, &source_key, locale, pwd, delete_source, encrypt),
                    }
                } else {
                    convert_zip_plain(app, path, &source_key, locale, delete_source, encrypt)
                }
            }
            ArchiveKind::SevenZ => {
                convert_7z(app, path, &source_key, locale, password, delete_source, encrypt)
            }
            _ => convert_rar(app, path, &source_key, locale, password, delete_source, encrypt),
        },
        "7z" => match kind {
            ArchiveKind::Zip => {
                let listed = archive::cbz::list(path)?;
                if listed.encrypted {
                    match password {
                        None => Err(archive::ERR_PASSWORD_REQUIRED.to_string()),
                        Some(pwd) => convert_zip_encrypted(app, path, &source_key, locale, pwd, delete_source, encrypt),
                    }
                } else {
                    convert_zip_plain(app, path, &source_key, locale, delete_source, encrypt)
                }
            }
            ArchiveKind::Rar => {
                convert_rar(app, path, &source_key, locale, password, delete_source, encrypt)
            }
            _ => convert_7z(app, path, &source_key, locale, password, delete_source, encrypt),
        },
        "pdf" => convert_pdf(
            app,
            path,
            &source_key,
            locale,
            password,
            pdf_rasterize,
            delete_source,
            encrypt,
        ),
        "epub" => convert_epub(app, path, &source_key, locale, delete_source, encrypt),
        "mobi" | "azw3" | "azw" => convert_mobi(app, path, &source_key, locale, delete_source, encrypt),
        _ => Err(names::tr(locale, "不支持该文件", "Unsupported file")),
    }
}

/// Expand files / folders into convertible source paths for the convert queue.
#[tauri::command]
pub async fn list_convert_sources(
    paths: Vec<String>,
    recursive: bool,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || collect_convert_sources(paths, recursive))
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn convert_one_to_cbz(
    app: AppHandle,
    path: String,
    locale: Option<String>,
    password: Option<String>,
    pdf_rasterize: bool,
    delete_source: bool,
    encrypt_password: Option<String>,
) -> Result<ConvertResult, String> {
    let locale = locale.unwrap_or_else(|| "zh-CN".into());
    let path_buf = PathBuf::from(path);
    let encrypt_password = normalize_password(encrypt_password.as_deref());
    tauri::async_runtime::spawn_blocking(move || {
        convert_one_sync(
            &app,
            &path_buf,
            &locale,
            password.as_deref(),
            pdf_rasterize,
            delete_source,
            encrypt_password.as_deref(),
        )
    })
    .await
    .map_err(|err| err.to_string())?
}
