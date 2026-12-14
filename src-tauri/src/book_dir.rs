//! Sibling-directory browser: list openable entries and peek first-page covers
//! without touching the active reader session.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::app_cache;
use crate::archive::{self, names, ERR_PASSWORD_REQUIRED};
use crate::archive::cache as comic_cache;
use crate::archive::{cbz, epub, folder, mobi, pdf, rar, sevenz};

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
        if webp_path.is_file() {
            if let Ok(meta) = fs::metadata(&webp_path) {
                if meta.len() > 0 {
                    remove_raw_covers(&root, &key_base);
                    emit_cover_ready(&app, &webp_name);
                    return;
                }
            }
        }
        let raw_path = root.join(&raw_name);
        let Ok(bytes) = fs::read(&raw_path) else {
            return;
        };
        let Ok(encoded) = encode_cover_thumb(&bytes) else {
            return;
        };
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
    if path.is_dir() {
        return peek_folder_cover(path, locale);
    }
    let ext = names::extension_of(path);
    if names::is_image_ext(&ext) {
        return fs::read(path).map_err(|err| err.to_string());
    }
    let kind = archive::sniff_archive_kind(path);
    match ext.as_str() {
        "zip" | "cbz" => match kind {
            archive::ArchiveKind::Rar => peek_rar(path, passwords),
            archive::ArchiveKind::SevenZ => peek_7z(path, passwords),
            _ => peek_zip(path, passwords),
        },
        "rar" | "cbr" => match kind {
            archive::ArchiveKind::Zip => peek_zip(path, passwords),
            archive::ArchiveKind::SevenZ => peek_7z(path, passwords),
            _ => peek_rar(path, passwords),
        },
        "7z" => match kind {
            archive::ArchiveKind::Zip => peek_zip(path, passwords),
            archive::ArchiveKind::Rar => peek_rar(path, passwords),
            _ => peek_7z(path, passwords),
        },
        "epub" => peek_epub(path, locale),
        "pdf" => peek_pdf(app, path, passwords, locale, pdf_rasterize),
        "mobi" | "azw3" | "azw" => peek_mobi(path, locale),
        _ => Err(names::tr(locale, "不支持该文件", "Unsupported file")),
    }
}

fn peek_folder_cover(path: &Path, locale: &str) -> Result<Vec<u8>, String> {
    let images = folder::collect(path, false)?;
    let Some((_, img_path)) = images.first() else {
        return Err(names::tr(locale, "没有找到图片", "No images found"));
    };
    fs::read(img_path).map_err(|err| err.to_string())
}

fn peek_zip(path: &Path, passwords: &[String]) -> Result<Vec<u8>, String> {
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
    book.read(0)
}

fn peek_epub(path: &Path, locale: &str) -> Result<Vec<u8>, String> {
    let (rels, book) = epub::open_book(path)?;
    if rels.is_empty() {
        return Err(names::tr(locale, "没有找到图片", "No images found"));
    }
    book.read(0)
}

fn peek_mobi(path: &Path, locale: &str) -> Result<Vec<u8>, String> {
    let listed = mobi::list(path, locale)?;
    if listed.book.ranges.is_empty() {
        return Err(names::tr(locale, "没有找到图片", "No images found"));
    }
    listed.book.read(0)
}

fn peek_7z(path: &Path, passwords: &[String]) -> Result<Vec<u8>, String> {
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
            book.read(0)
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
            book.read(0)
        }
        Err(err) => Err(err),
    }
}

fn peek_rar(path: &Path, passwords: &[String]) -> Result<Vec<u8>, String> {
    match rar::list(path, None) {
        Ok((rels, encrypted)) => {
            let first = rels.first().cloned().ok_or_else(|| "no images".to_string())?;
            if encrypted {
                let pw = resolve_password(passwords, |candidate| {
                    rar::verify_password(path, &first, Some(candidate.as_bytes()))
                })?;
                rar::read_entry(path, &first, Some(pw.as_bytes()))
            } else {
                rar::read_entry(path, &first, None)
            }
        }
        Err(err) if err == ERR_PASSWORD_REQUIRED => {
            let pw = resolve_password(passwords, |candidate| {
                rar::list(path, Some(candidate.as_bytes())).map(|_| ())
            })?;
            let (rels, _) = rar::list(path, Some(pw.as_bytes()))?;
            let first = rels.first().cloned().ok_or_else(|| "no images".to_string())?;
            rar::read_entry(path, &first, Some(pw.as_bytes()))
        }
        Err(err) => Err(err),
    }
}

fn peek_pdf(
    app: &AppHandle,
    path: &Path,
    passwords: &[String],
    locale: &str,
    rasterize: bool,
) -> Result<Vec<u8>, String> {
    if pdf::is_encrypted(path) {
        let pw = resolve_password(passwords, |candidate| {
            pdf::verify_password(app, path, locale, candidate)
        })?;
        return pdf::peek_cover_bytes(app, path, locale, Some(&pw), rasterize);
    }
    pdf::peek_cover_bytes(app, path, locale, None, rasterize)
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
