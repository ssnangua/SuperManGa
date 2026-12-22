//! PDF support:
//! - Path B1 (rasterize on): local/downloaded pdfium full-page rasterization.
//! - Path B2 (rasterize off + pdfium): decrypt if needed, export embedded image
//!   *files* only (jpg/png/gif/webp). Wrapper filters such as FlateDecode are
//!   undone first so a Flate-wrapped JPEG still exports as the original file.
//!   No page rasterization fallback.
//! - Path A (rasterize off, unencrypted, no pdfium): lopdf page-order extract,
//!   then byte-scrape if the page tree yields nothing. Same wrapper-filter unwrap.
//! Rasterize and encryption both require pdfium (download attempted when missing).
//! Runtime download from GitHub is best-effort only (often blocked on some networks).

use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use pdfium_render::prelude::*;
use tauri::{AppHandle, Manager};

use super::extract::ExtractSink;
use super::names::tr;

const MAX_EDGE: f32 = 4096.0;
const PDFIUM_VERSION: &str = "chromium/8152";
const MIN_IMAGE_BYTES: usize = 32;
/// Cap decoded image streams (decompression-bomb guard).
const MAX_PATH_A_DECODE: usize = 64 * 1024 * 1024;
const MAX_IMAGE_FILTERS: usize = 16;
const MAX_FORM_DEPTH: usize = 32;

pub enum PdfPlan {
    /// B1: full-book pdfium rasterize (MediaBox sizes up front; ExtractJob prefers current page).
    Pdfium {
        page_count: usize,
        sizes: Vec<(u32, u32)>,
    },
    /// B2: export image XObject file bytes via pdfium (rels listed; bytes written in job).
    PdfiumImages { rels: Vec<String> },
    /// Path A: embedded image files in page order (no pdfium).
    Embedded { images: Vec<EmbeddedImage> },
}

pub struct EmbeddedImage {
    pub rel: String,
    pub bytes: Vec<u8>,
}

pub use super::{ERR_PASSWORD_INCORRECT, ERR_PASSWORD_REQUIRED};

/// Trailer/catalog `/Encrypt` probe (no pdfium).
pub fn is_encrypted(path: &Path) -> bool {
    pdf_is_encrypted(path)
}

/// Verify a PDF password without opening a comic session. Does not trim `password`.
pub fn verify_password(
    app: &AppHandle,
    path: &Path,
    locale: &str,
    password: &str,
) -> Result<(), String> {
    let pdfium = try_load_pdfium(app)?;
    pdfium
        .load_pdf_from_file(path, Some(password))
        .map_err(|err| format_pdf_err(err, locale, true))?;
    Ok(())
}

pub fn plan_open(
    app: &AppHandle,
    path: &Path,
    locale: &str,
    password: Option<&str>,
    rasterize: bool,
) -> Result<PdfPlan, String> {
    let encrypted = pdf_is_encrypted(path);
    if encrypted && password.is_none() {
        return Err(ERR_PASSWORD_REQUIRED.to_string());
    }

    // Prefer local pdfium for B1/B2 whenever present.
    if let Ok(pdfium) = try_load_pdfium_local(app) {
        return plan_with_pdfium(pdfium, path, locale, password, rasterize);
    }

    // Rasterize and encryption both hard-require pdfium — try a best-effort download.
    if rasterize || encrypted {
        if let Ok(pdfium) = try_load_pdfium_with_download(app) {
            return plan_with_pdfium(pdfium, path, locale, password, rasterize);
        }
        if encrypted {
            return Err(tr(
                locale,
                &format!(
                    "无法打开加密 PDF：未找到 {}。请重新安装应用，或将该文件放到程序目录后重试。",
                    library_file_name()
                ),
                &format!(
                    "Cannot open encrypted PDF: {} is missing. Reinstall the app, or place the library next to the executable and retry.",
                    library_file_name()
                ),
            ));
        }
        return Err(tr(
            locale,
            &format!(
                "PDF 栅格化需要 {}。请重新安装应用，或将该文件放到程序目录后重试；也可在设置中关闭「PDF 使用栅格化」。",
                library_file_name()
            ),
            &format!(
                "PDF rasterize requires {}. Reinstall the app, or place the library next to the executable and retry; or turn off Rasterize PDF in Settings.",
                library_file_name()
            ),
        ));
    }

    // Path A: rasterize off + unencrypted + no pdfium.
    let images = extract_embedded_images(path)?;
    if !images.is_empty() {
        return Ok(PdfPlan::Embedded { images });
    }

    // Path A empty: last chance download for B2 extract.
    if let Ok(pdfium) = try_load_pdfium_with_download(app) {
        return plan_with_pdfium(pdfium, path, locale, password, false);
    }

    Err(tr(
        locale,
        &format!(
            "无法打开此 PDF：未找到可导出的原始图片，且未找到 {}。请重新安装应用，或将该文件放到程序目录后重试。",
            library_file_name()
        ),
        &format!(
            "Cannot open this PDF: no extractable images found, and {} is missing. Reinstall the app, or place the library next to the executable and retry.",
            library_file_name()
        ),
    ))
}

/// Detect standard PDF password encryption via `/Encrypt` in the trailer / catalog.
fn pdf_is_encrypted(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    let len = meta.len();
    let tail_len = 256 * 1024u64;
    let start = len.saturating_sub(tail_len);
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return false;
    }
    looks_like_encrypt_ref(&buf)
}

fn looks_like_encrypt_ref(haystack: &[u8]) -> bool {
    let mut search = 0;
    while let Some(rel) = find_bytes(&haystack[search..], b"/Encrypt") {
        let at = search + rel + b"/Encrypt".len();
        let rest = skip_ws(&haystack[at..]);
        let encrypted = rest
            .first()
            .map(|byte| byte.is_ascii_digit() || *byte == b'<')
            .unwrap_or(false);
        if encrypted {
            return true;
        }
        search = at;
    }
    false
}

fn plan_with_pdfium(
    pdfium: Pdfium,
    path: &Path,
    locale: &str,
    password: Option<&str>,
    rasterize: bool,
) -> Result<PdfPlan, String> {
    let document = pdfium
        .load_pdf_from_file(path, password)
        .map_err(|err| format_pdf_err(err, locale, password.is_some()))?;
    if rasterize {
        let page_count = document.pages().len() as usize;
        if page_count == 0 {
            return Err(tr(locale, "没有找到图片", "No images found"));
        }
        let mut sizes = Vec::with_capacity(page_count);
        for index in 0..page_count {
            let page = document
                .pages()
                .get(index as u16)
                .map_err(|err| err.to_string())?;
            sizes.push(page_pixel_size(&page));
        }
        return Ok(PdfPlan::Pdfium { page_count, sizes });
    }

    // B2: list exportable image files only (bytes written later in the extract job).
    let rels = list_pdfium_image_rels(&document);
    if rels.is_empty() {
        return Err(tr(
            locale,
            "未找到可导出的原始图片。",
            "No extractable images found.",
        ));
    }
    Ok(PdfPlan::PdfiumImages { rels })
}

pub fn list_rels_for_pdfium(page_count: usize) -> Vec<String> {
    (0..page_count)
        .map(|index| format!("page-{index:05}.jpg"))
        .collect()
}

pub fn list_rels_for_embedded(images: &[EmbeddedImage]) -> Vec<String> {
    images.iter().map(|image| image.rel.clone()).collect()
}

fn page_pixel_size(page: &PdfPage<'_>) -> (u32, u32) {
    let width = page.width().value;
    let height = page.height().value;
    let scale = scale_for(width, height);
    (
        (width * scale).round().max(1.0) as u32,
        (height * scale).round().max(1.0) as u32,
    )
}

pub fn render_pages(path: PathBuf, page_count: usize, password: Option<String>, job: &dyn ExtractSink) {
    if let Err(err) = render_pages_inner(&path, page_count, password.as_deref(), job) {
        if job.cancelled() {
            job.abort();
        } else {
            job.fail(err);
        }
    }
}

/// Page / image names for the book-directory cover picker (no reader session).
pub fn cover_page_names(
    app: &AppHandle,
    path: &Path,
    locale: &str,
    password: Option<&str>,
    rasterize: bool,
) -> Result<Vec<String>, String> {
    match plan_open(app, path, locale, password, rasterize)? {
        PdfPlan::Embedded { images } => Ok(list_rels_for_embedded(&images)),
        PdfPlan::Pdfium { page_count, .. } => Ok(list_rels_for_pdfium(page_count)),
        PdfPlan::PdfiumImages { rels } => Ok(rels),
    }
}

/// Bytes for one cover-picker page / embedded image.
pub fn cover_page_bytes(
    app: &AppHandle,
    path: &Path,
    locale: &str,
    password: Option<&str>,
    rasterize: bool,
    index: usize,
) -> Result<Vec<u8>, String> {
    match plan_open(app, path, locale, password, rasterize)? {
        PdfPlan::Embedded { images } => images
            .into_iter()
            .nth(index)
            .map(|image| image.bytes)
            .ok_or_else(|| tr(locale, "没有找到图片", "No images found")),
        PdfPlan::Pdfium { page_count, .. } => {
            if index >= page_count {
                return Err(tr(locale, "没有找到图片", "No images found"));
            }
            render_page_jpeg(app, path, locale, password, index)
        }
        PdfPlan::PdfiumImages { .. } => peek_pdfium_image(app, path, locale, password, index),
    }
}

fn render_page_jpeg(
    app: &AppHandle,
    path: &Path,
    locale: &str,
    password: Option<&str>,
    index: usize,
) -> Result<Vec<u8>, String> {
    let pdfium = try_load_pdfium(app)?;
    let document = pdfium
        .load_pdf_from_file(path, password)
        .map_err(|err| format_pdf_err(err, locale, password.is_some()))?;
    let page = document
        .pages()
        .get(index as u16)
        .map_err(|err| err.to_string())?;
    let width = page.width().value;
    let height = page.height().value;
    let scale = scale_for(width, height);
    let config = PdfRenderConfig::new()
        .set_target_width((width * scale).round() as i32)
        .set_maximum_height((height * scale).round() as i32);
    let image = page
        .render_with_config(&config)
        .map_err(|err| err.to_string())?
        .as_image();
    encode_jpeg_bytes(&image)
}

fn peek_pdfium_image(
    app: &AppHandle,
    path: &Path,
    locale: &str,
    password: Option<&str>,
    index: usize,
) -> Result<Vec<u8>, String> {
    let pdfium = try_load_pdfium(app)?;
    let document = pdfium
        .load_pdf_from_file(path, password)
        .map_err(|err| format_pdf_err(err, locale, password.is_some()))?;
    let mut seen = 0usize;
    for page in document.pages().iter() {
        let mut found: Option<Vec<u8>> = None;
        visit_page_objects(page.objects().iter(), &mut |img| {
            if found.is_some() {
                return;
            }
            if let Some((_ext, bytes)) = image_object_file_bytes(img) {
                if seen == index {
                    found = Some(bytes);
                }
                seen += 1;
            }
        });
        if let Some(bytes) = found {
            return Ok(bytes);
        }
    }
    Err(tr(
        locale,
        "未找到可导出的原始图片。",
        "No extractable images found.",
    ))
}

fn encode_jpeg_bytes(image: &image::DynamicImage) -> Result<Vec<u8>, String> {
    let rgb = image.to_rgb8();
    let mut out = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    rgb.write_with_encoder(encoder)
        .map_err(|err| err.to_string())?;
    Ok(out)
}

pub fn extract_pdfium_images(path: PathBuf, password: Option<String>, job: &dyn ExtractSink) {
    if let Err(err) = extract_pdfium_images_inner(&path, password.as_deref(), job) {
        if job.cancelled() {
            job.abort();
        } else {
            job.fail(err);
        }
    }
}

pub fn write_embedded(images: Vec<EmbeddedImage>, job: &dyn ExtractSink) {
    let total = images.len();
    let mut files = vec![None; total];
    let mut remaining: Vec<Option<EmbeddedImage>> = images.into_iter().map(Some).collect();
    while let Some(index) = job.next_index() {
        if job.cancelled() {
            job.abort();
            return;
        }
        let Some(image) = remaining.get_mut(index).and_then(|slot| slot.take()) else {
            job.fail(format!("embedded image {index} missing"));
            return;
        };
        job.begin_page(index);
        let (dest, name) = job.destination(index, &image.rel);
        if let Some(parent) = dest.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                job.fail(err.to_string());
                return;
            }
        }
        if let Err(err) = fs::write(&dest, &image.bytes) {
            job.fail(err.to_string());
            return;
        }
        files[index] = Some(name);
        job.mark_written(index, dest);
    }
    if job.cancelled() {
        job.abort();
        return;
    }
    let files = match files.into_iter().collect::<Option<Vec<_>>>() {
        Some(files) => files,
        None => {
            job.fail("embedded image extract incomplete".into());
            return;
        }
    };
    job.succeed(files);
}

fn list_pdfium_image_rels(document: &PdfDocument<'_>) -> Vec<String> {
    let mut rels = Vec::new();
    let mut index = 0usize;
    for page in document.pages().iter() {
        visit_page_objects(page.objects().iter(), &mut |img| {
            if let Some(ext) = image_object_file_ext(img) {
                index += 1;
                rels.push(format!("img-{index:05}.{ext}"));
            }
        });
    }
    rels
}

fn extract_pdfium_images_inner(
    path: &Path,
    password: Option<&str>,
    job: &dyn ExtractSink,
) -> Result<(), String> {
    let pdfium = try_load_pdfium(job.app())?;
    let document = pdfium
        .load_pdf_from_file(path, password)
        .map_err(|err| format_pdf_err(err, "en", password.is_some()))?;
    let mut files = Vec::new();
    let mut index = 0usize;
    for page in document.pages().iter() {
        let mut err: Option<String> = None;
        visit_page_objects(page.objects().iter(), &mut |img| {
            if err.is_some() {
                return;
            }
            if job.cancelled() {
                return;
            }
            let Some((ext, bytes)) = image_object_file_bytes(img) else {
                return;
            };
            job.begin_page(index);
            let rel = format!("img-{:05}.{ext}", index + 1);
            let (dest, name) = job.destination(index, &rel);
            if let Some(parent) = dest.parent() {
                if let Err(dir_err) = fs::create_dir_all(parent) {
                    err = Some(dir_err.to_string());
                    return;
                }
            }
            if let Err(write_err) = fs::write(&dest, &bytes) {
                err = Some(write_err.to_string());
                return;
            }
            files.push(name);
            job.mark_written(index, dest);
            index += 1;
        });
        if job.cancelled() {
            job.abort();
            return Ok(());
        }
        if let Some(write_err) = err {
            return Err(write_err);
        }
    }
    if files.is_empty() {
        return Err("No extractable images found.".into());
    }
    job.succeed(files);
    Ok(())
}

fn visit_page_objects<'a>(
    objects: impl Iterator<Item = PdfPageObject<'a>>,
    visit: &mut dyn FnMut(&PdfPageImageObject<'_>),
) {
    for object in objects {
        if let Some(image) = object.as_image_object() {
            visit(image);
        } else if let Some(form) = object.as_x_object_form_object() {
            visit_page_objects(form.iter(), visit);
        }
    }
}

fn image_object_file_ext(img: &PdfPageImageObject<'_>) -> Option<&'static str> {
    image_object_file_bytes(img).map(|(ext, _)| ext)
}

fn image_object_file_bytes(img: &PdfPageImageObject<'_>) -> Option<(&'static str, Vec<u8>)> {
    let raw = img.get_raw_image_data().ok()?;
    if raw.len() < MIN_IMAGE_BYTES {
        return None;
    }
    let filters: Vec<String> = img
        .filters()
        .iter()
        .map(|filter| filter.name().to_string())
        .collect();
    let width = img.width().ok().map(i64::from);
    let height = img.height().ok().map(i64::from);
    recover_image_file(&raw, &filters, width, height)
}

fn sniff_image_ext(data: &[u8]) -> Option<&'static str> {
    if data.len() >= 3 && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF {
        return Some("jpg");
    }
    if data.len() >= 8
        && data[0] == 0x89
        && data[1] == b'P'
        && data[2] == b'N'
        && data[3] == b'G'
        && data[4] == b'\r'
        && data[5] == b'\n'
        && data[6] == 0x1a
        && data[7] == b'\n'
    {
        return Some("png");
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some("gif");
    }
    if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

/// Export an embedded image file, undoing wrapper filters such as FlateDecode.
/// Image codecs (`DCTDecode` and similar) are left in place so the payload stays a JPEG/PNG/GIF/WEBP file.
fn recover_image_file(
    raw: &[u8],
    filters: &[String],
    expect_w: Option<i64>,
    expect_h: Option<i64>,
) -> Option<(&'static str, Vec<u8>)> {
    if raw.len() >= MIN_IMAGE_BYTES {
        if let Some(ext) = sniff_image_ext(raw) {
            return Some((ext, raw.to_vec()));
        }
    }
    let wrapped = filters
        .iter()
        .any(|name| is_wrapper_filter(canonical_filter_name(name)));
    // Search for a JPEG marker only after wrapper filters are undone. Compressed
    // payloads can contain accidental `FF D8` bytes that are not image files.
    if wrapped || filters.is_empty() {
        if let Some(unwrapped) = unwrap_wrapper_filters(raw, filters) {
            if let Some(file) = image_file_from_payload(&unwrapped, expect_w, expect_h) {
                return Some(file);
            }
        }
    }
    if wrapped {
        return None;
    }
    first_jpeg_in(raw, expect_w, expect_h)
        .filter(|jpeg| jpeg.len() >= MIN_IMAGE_BYTES)
        .map(|jpeg| ("jpg", jpeg))
}

fn image_file_from_payload(
    data: &[u8],
    expect_w: Option<i64>,
    expect_h: Option<i64>,
) -> Option<(&'static str, Vec<u8>)> {
    if data.len() < MIN_IMAGE_BYTES {
        return None;
    }
    if let Some(ext) = sniff_image_ext(data) {
        return Some((ext, data.to_vec()));
    }
    first_jpeg_in(data, expect_w, expect_h)
        .filter(|jpeg| jpeg.len() >= MIN_IMAGE_BYTES)
        .map(|jpeg| ("jpg", jpeg))
}

fn unwrap_wrapper_filters(raw: &[u8], filters: &[String]) -> Option<Vec<u8>> {
    if filters.len() > MAX_IMAGE_FILTERS {
        return None;
    }
    if filters.is_empty() {
        return inflate_pdf_flate(raw);
    }
    let mut current = raw.to_vec();
    let mut applied = false;
    for filter in filters {
        let name = canonical_filter_name(filter);
        if is_image_codec_filter(name) {
            break;
        }
        current = apply_wrapper_filter(name, &current)?;
        applied = true;
        if current.len() > MAX_PATH_A_DECODE {
            return None;
        }
    }
    if applied {
        Some(current)
    } else {
        inflate_pdf_flate(raw)
    }
}

fn canonical_filter_name(name: &str) -> &str {
    match name.trim().trim_start_matches('/') {
        "Fl" => "FlateDecode",
        "DCT" => "DCTDecode",
        "A85" => "ASCII85Decode",
        "AHx" => "ASCIIHexDecode",
        "LZW" => "LZWDecode",
        "RL" => "RunLengthDecode",
        "CCF" => "CCITTFaxDecode",
        other => other,
    }
}

fn is_image_codec_filter(name: &str) -> bool {
    matches!(
        name,
        "DCTDecode" | "JPXDecode" | "CCITTFaxDecode" | "JBIG2Decode"
    )
}

fn is_wrapper_filter(name: &str) -> bool {
    matches!(
        name,
        "FlateDecode"
            | "LZWDecode"
            | "ASCII85Decode"
            | "ASCIIHexDecode"
            | "RunLengthDecode"
            | "BrotliDecode"
    )
}

fn apply_wrapper_filter(name: &str, input: &[u8]) -> Option<Vec<u8>> {
    match name {
        "FlateDecode" => inflate_pdf_flate(input),
        "ASCII85Decode" => decode_ascii85(input),
        "ASCIIHexDecode" => decode_ascii_hex(input),
        "RunLengthDecode" => decode_run_length(input),
        _ => None,
    }
}

fn inflate_pdf_flate(input: &[u8]) -> Option<Vec<u8>> {
    if input.is_empty() {
        return None;
    }
    let mut output = Vec::new();
    let zlib_ok = read_capped(
        flate2::read::ZlibDecoder::new(input),
        &mut output,
        MAX_PATH_A_DECODE,
    )
    .is_ok();
    if zlib_ok && !output.is_empty() && output.len() <= MAX_PATH_A_DECODE {
        return Some(output);
    }
    if input.len() <= 2 {
        return None;
    }
    output.clear();
    read_capped(
        flate2::read::DeflateDecoder::new(&input[2..]),
        &mut output,
        MAX_PATH_A_DECODE,
    )
    .ok()?;
    if output.is_empty() || output.len() > MAX_PATH_A_DECODE {
        return None;
    }
    Some(output)
}

fn read_capped<R: Read>(reader: R, output: &mut Vec<u8>, limit: usize) -> std::io::Result<()> {
    reader
        .take((limit as u64).saturating_add(1))
        .read_to_end(output)
        .map(|_| ())
}

fn decode_ascii_hex(input: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    let mut high: Option<u8> = None;
    for &byte in input {
        if byte == b'>' {
            break;
        }
        if byte.is_ascii_whitespace() {
            continue;
        }
        let nibble = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        if let Some(prev) = high.take() {
            output.push((prev << 4) | nibble);
        } else {
            high = Some(nibble);
        }
        if output.len() > MAX_PATH_A_DECODE {
            return None;
        }
    }
    if let Some(prev) = high {
        output.push(prev << 4);
    }
    Some(output)
}

fn decode_ascii85(input: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    let mut buffer: u32 = 0;
    let mut count = 0u8;
    let body = if input.len() >= 2 && &input[input.len() - 2..] == b"~>" {
        &input[..input.len() - 2]
    } else {
        input
    };
    for &ch in body {
        if ch.is_ascii_whitespace() {
            continue;
        }
        if ch == b'z' {
            if count != 0 {
                return None;
            }
            output.extend_from_slice(&[0, 0, 0, 0]);
        } else if (b'!'..=b'u').contains(&ch) {
            buffer = buffer
                .checked_mul(85)?
                .checked_add(u32::from(ch - b'!'))?;
            count += 1;
            if count == 5 {
                output.extend_from_slice(&buffer.to_be_bytes());
                buffer = 0;
                count = 0;
            }
        } else {
            return None;
        }
        if output.len() > MAX_PATH_A_DECODE {
            return None;
        }
    }
    if count > 0 {
        for _ in count..5 {
            buffer = buffer.checked_mul(85)?.checked_add(84)?;
        }
        let bytes = buffer.to_be_bytes();
        output.extend_from_slice(&bytes[..(count as usize - 1)]);
    }
    if output.len() > MAX_PATH_A_DECODE {
        return None;
    }
    Some(output)
}

fn decode_run_length(input: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let marker = input[i];
        i += 1;
        if marker == 128 {
            break;
        }
        if marker < 128 {
            let count = marker as usize + 1;
            if i + count > input.len() {
                return None;
            }
            output.extend_from_slice(&input[i..i + count]);
            i += count;
        } else {
            if i >= input.len() {
                return None;
            }
            let count = 257 - marker as usize;
            output.extend(std::iter::repeat(input[i]).take(count));
            i += 1;
        }
        if output.len() > MAX_PATH_A_DECODE {
            return None;
        }
    }
    Some(output)
}

fn recover_scraped_image(
    dict: &[u8],
    payload: &[u8],
    expect_w: Option<i64>,
    expect_h: Option<i64>,
) -> Option<(&'static str, Vec<u8>)> {
    let filters = scrape_dict_filters(dict);
    recover_image_file(payload, &filters, expect_w, expect_h)
}

fn scrape_dict_filters(dict: &[u8]) -> Vec<String> {
    let Some(rel) = find_bytes(dict, b"/Filter") else {
        return Vec::new();
    };
    let rest = skip_ws(&dict[rel + b"/Filter".len()..]);
    if rest.starts_with(b"[") {
        let end = find_bytes(rest, b"]").unwrap_or(rest.len());
        return scrape_filter_names(&rest[..end]);
    }
    scrape_filter_names(rest)
}

fn scrape_filter_names(data: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut i = 0;
    while i < data.len() {
        if data[i] != b'/' {
            i += 1;
            continue;
        }
        i += 1;
        let start = i;
        while i < data.len() && !data[i].is_ascii_whitespace() && data[i] != b'/' && data[i] != b']'
        {
            i += 1;
        }
        if i > start {
            names.push(String::from_utf8_lossy(&data[start..i]).into_owned());
        }
    }
    names
}

fn render_pages_inner(
    path: &Path,
    page_count: usize,
    password: Option<&str>,
    job: &dyn ExtractSink,
) -> Result<(), String> {
    let pdfium = try_load_pdfium(job.app())?;
    let document = pdfium
        .load_pdf_from_file(path, password)
        .map_err(|err| format_pdf_err(err, "en", password.is_some()))?;
    let available = document.pages().len() as usize;
    if available != page_count {
        return Err(format!(
            "PDF page count mismatch (expected {page_count}, got {available})"
        ));
    }
    let mut files = vec![None; page_count];
    while let Some(index) = job.next_index() {
        if job.cancelled() {
            job.abort();
            return Ok(());
        }
        job.begin_page(index);
        let page = document
            .pages()
            .get(index as u16)
            .map_err(|err| err.to_string())?;
        let width = page.width().value;
        let height = page.height().value;
        let scale = scale_for(width, height);
        let config = PdfRenderConfig::new()
            .set_target_width((width * scale).round() as i32)
            .set_maximum_height((height * scale).round() as i32);
        let image = page
            .render_with_config(&config)
            .map_err(|err| err.to_string())?
            .as_image();
        let original = format!("page-{index:05}.jpg");
        let (dest, name) = job.destination(index, &original);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        save_jpeg(&image, &dest)?;
        files[index] = Some(name);
        job.mark_written(index, dest);
    }
    if job.cancelled() {
        job.abort();
        return Ok(());
    }
    let files = files
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            name.ok_or_else(|| format!("PDF page {index} was not rendered"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    job.succeed(files);
    Ok(())
}

fn is_password_error(err: &PdfiumError) -> bool {
    matches!(
        err,
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError)
    ) || err.to_string().to_ascii_lowercase().contains("password")
}

fn format_pdf_err(err: PdfiumError, _locale: &str, had_password: bool) -> String {
    if is_password_error(&err) {
        if had_password {
            ERR_PASSWORD_INCORRECT.to_string()
        } else {
            ERR_PASSWORD_REQUIRED.to_string()
        }
    } else {
        err.to_string()
    }
}

fn scale_for(width: f32, height: f32) -> f32 {
    let long = width.max(height).max(1.0);
    let dpi_scale: f32 = 150.0 / 72.0;
    dpi_scale.min(MAX_EDGE / long)
}

fn save_jpeg(image: &image::DynamicImage, path: &Path) -> Result<(), String> {
    let rgb = image.to_rgb8();
    let mut file = fs::File::create(path).map_err(|err| err.to_string())?;
    let mut cursor = std::io::BufWriter::new(&mut file);
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 92);
    rgb.write_with_encoder(encoder)
        .map_err(|err| err.to_string())?;
    cursor.flush().map_err(|err| err.to_string())?;
    Ok(())
}

fn try_load_pdfium(app: &AppHandle) -> Result<Pdfium, String> {
    try_load_pdfium_local(app).or_else(|_| try_load_pdfium_with_download(app))
}

fn try_load_pdfium_local(app: &AppHandle) -> Result<Pdfium, String> {
    let mut errors = Vec::new();
    for dir in candidate_dirs(app) {
        match bind_pdfium(&dir) {
            Ok(pdfium) => return Ok(pdfium),
            Err(err) => errors.push(format!("{} ({err})", dir.display())),
        }
    }
    Err(format!("pdfium not available locally: {}", errors.join("; ")))
}

fn try_load_pdfium_with_download(app: &AppHandle) -> Result<Pdfium, String> {
    if let Ok(cache) = pdfium_cache_dir(app) {
        let _ = ensure_pdfium_downloaded(&cache);
    }
    try_load_pdfium_local(app)
}

fn candidate_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // Prefer the packaged library at the resource root / next to the exe.
    // Nested `pdfium/` paths remain as fallbacks for older bundles and `tauri dev`.
    if let Ok(resource) = app.path().resource_dir() {
        dirs.push(resource.clone());
        dirs.push(resource.join("pdfium"));
        // Earlier 1.3.11 bundles kept the fetch folder: `$RESOURCE/resources/pdfium`.
        dirs.push(resource.join("resources").join("pdfium"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.to_path_buf());
            dirs.push(parent.join("pdfium"));
            // `tauri build --no-bundle` / `tauri dev` may leave resources under the crate root.
            dirs.push(parent.join("../resources/pdfium"));
            dirs.push(parent.join("../../resources/pdfium"));
        }
    }
    if let Ok(dir) = pdfium_cache_dir(app) {
        dirs.push(dir);
    }
    dirs
}

fn pdfium_cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = crate::app_cache::subdir(app, crate::app_cache::DIR_PDFIUM)?
        .join(PDFIUM_VERSION.replace('/', "-"));
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

fn bind_pdfium(dir: &Path) -> Result<Pdfium, String> {
    let bare = dir.join(library_file_name());
    let named = PathBuf::from(Pdfium::pdfium_platform_library_name_at_path(dir));
    for candidate in [&named, &bare] {
        if candidate.exists() {
            let bindings =
                Pdfium::bind_to_library(candidate).map_err(|err| err.to_string())?;
            return Ok(Pdfium::new(bindings));
        }
        for nested in ["bin", "lib"] {
            let path = dir.join(nested).join(library_file_name());
            if path.exists() {
                let bindings = Pdfium::bind_to_library(&path).map_err(|err| err.to_string())?;
                return Ok(Pdfium::new(bindings));
            }
        }
    }
    Err("library not found".into())
}

fn ensure_pdfium_downloaded(dir: &Path) -> Result<(), String> {
    if bind_pdfium(dir).is_ok() {
        return Ok(());
    }
    download_pdfium(dir)?;
    // Flatten nested extract layout.
    let bare = dir.join(library_file_name());
    if !bare.exists() {
        for candidate in ["bin", "lib"] {
            let nested = dir.join(candidate).join(library_file_name());
            if nested.exists() {
                fs::copy(&nested, &bare).map_err(|err| err.to_string())?;
                break;
            }
        }
    }
    if bind_pdfium(dir).is_ok() {
        Ok(())
    } else {
        Err("pdfium library missing after download".into())
    }
}

fn library_file_name() -> &'static str {
    #[cfg(windows)]
    {
        "pdfium.dll"
    }
    #[cfg(target_os = "macos")]
    {
        "libpdfium.dylib"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "libpdfium.so"
    }
}

fn download_pdfium(dir: &Path) -> Result<(), String> {
    let asset = pdfium_asset_name()?;
    let official = format!(
        "https://github.com/bblanchon/pdfium-binaries/releases/download/{PDFIUM_VERSION}/{asset}"
    );
    let mirrors = [
        format!("https://ghfast.top/{official}"),
        format!("https://gh-proxy.com/{official}"),
        format!("https://mirror.ghproxy.com/{official}"),
        official.clone(),
    ];
    let mut last_err = String::from("no mirror tried");
    for url in mirrors {
        match download_url(&url) {
            Ok(bytes) if bytes.len() > 1_000_000 => {
                let archive_path = dir.join(asset);
                fs::write(&archive_path, &bytes).map_err(|err| err.to_string())?;
                extract_pdfium_archive(&archive_path, dir)?;
                let _ = fs::remove_file(&archive_path);
                return Ok(());
            }
            Ok(bytes) => {
                last_err = format!("download too small from {url} ({} bytes)", bytes.len());
            }
            Err(err) => last_err = format!("{url}: {err}"),
        }
    }
    Err(format!("failed to download pdfium: {last_err}"))
}

fn download_url(url: &str) -> Result<Vec<u8>, String> {
    let agent = crate::http::agent_for_url(url, Duration::from_secs(60))?;
    let response = agent.get(url).call().map_err(|err| err.to_string())?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .read_to_end(&mut bytes)
        .map_err(|err| err.to_string())?;
    Ok(bytes)
}

fn extract_pdfium_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.ends_with(".zip") {
        let file = fs::File::open(archive).map_err(|err| err.to_string())?;
        let mut zip =
            zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|err| err.to_string())?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|err| err.to_string())?;
            let out_path = match entry.enclosed_name() {
                Some(path) => dest.join(path),
                None => continue,
            };
            if entry.is_dir() {
                fs::create_dir_all(&out_path).map_err(|err| err.to_string())?;
                continue;
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            let mut out = fs::File::create(&out_path).map_err(|err| err.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|err| err.to_string())?;
        }
        return Ok(());
    }
    let file = fs::File::open(archive).map_err(|err| err.to_string())?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    archive.unpack(dest).map_err(|err| err.to_string())?;
    Ok(())
}

fn pdfium_asset_name() -> Result<&'static str, String> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        return Ok("pdfium-win-x64.tgz");
    }
    #[cfg(all(windows, target_arch = "x86"))]
    {
        return Ok("pdfium-win-x86.tgz");
    }
    #[cfg(all(windows, target_arch = "aarch64"))]
    {
        return Ok("pdfium-win-arm64.tgz");
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        return Ok("pdfium-mac-x64.tgz");
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        return Ok("pdfium-mac-arm64.tgz");
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        return Ok("pdfium-linux-x64.tgz");
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        return Ok("pdfium-linux-arm64.tgz");
    }
    #[allow(unreachable_code)]
    Err("unsupported platform for pdfium download".into())
}

/// Path A: extract embedded image *files* (jpg/png/gif/webp) without pdfium.
///
/// Prefer lopdf page-tree order (and content-stream `Do` order within a page).
/// Fall back to raw byte scrape when the page tree yields nothing.
fn extract_embedded_images(path: &Path) -> Result<Vec<EmbeddedImage>, String> {
    if let Ok(images) = extract_embedded_images_lopdf(path) {
        if !images.is_empty() {
            return Ok(images);
        }
    }
    extract_embedded_images_bytescrape(path)
}

fn extract_embedded_images_lopdf(path: &Path) -> Result<Vec<EmbeddedImage>, String> {
    let doc = Document::load(path).map_err(|err| err.to_string())?;
    let mut files: Vec<(&'static str, Vec<u8>)> = Vec::new();
    let mut seen: HashSet<ObjectId> = HashSet::new();
    for (_num, page_id) in doc.get_pages() {
        collect_page_file_images(&doc, page_id, &mut files, &mut seen);
    }
    Ok(files
        .into_iter()
        .enumerate()
        .map(|(index, (ext, bytes))| EmbeddedImage {
            rel: format!("page-{:05}.{ext}", index + 1),
            bytes,
        })
        .collect())
}

fn collect_page_file_images(
    doc: &Document,
    page_id: ObjectId,
    out: &mut Vec<(&'static str, Vec<u8>)>,
    seen: &mut HashSet<ObjectId>,
) {
    let Some(resources) = page_resources(doc, page_id) else {
        return;
    };
    let mut emitted = false;
    // Prefer paint order from the page content stream (`/Name Do`).
    let content = doc.get_page_content(page_id);
    if let Ok(parsed) = Content::decode(&content) {
        for operation in parsed.operations {
            if operation.operator != "Do" {
                continue;
            }
            let Some(Object::Name(name)) = operation.operands.first() else {
                continue;
            };
            if push_named_xobject_images(doc, resources, name, out, seen, 0) {
                emitted = true;
            }
        }
    }
    // No usable Do ops (or only non-file images): still collect Image XObjects.
    if !emitted {
        visit_resource_images(doc, resources, out, seen, 0);
    }
}

fn page_resources<'a>(doc: &'a Document, page_id: ObjectId) -> Option<&'a Dictionary> {
    let mut node = doc.get_dictionary(page_id).ok()?;
    let mut guard = HashSet::new();
    guard.insert(page_id);
    loop {
        if let Ok(resources) = doc.get_dict_in_dict(node, b"Resources") {
            return Some(resources);
        }
        let parent = node.get(b"Parent").ok()?.as_reference().ok()?;
        if !guard.insert(parent) {
            return None;
        }
        node = doc.get_dictionary(parent).ok()?;
    }
}

fn push_named_xobject_images(
    doc: &Document,
    resources: &Dictionary,
    name: &[u8],
    out: &mut Vec<(&'static str, Vec<u8>)>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> bool {
    if depth > MAX_FORM_DEPTH {
        return false;
    }
    let Ok(xobjects) = doc.get_dict_in_dict(resources, b"XObject") else {
        return false;
    };
    let Ok(entry) = xobjects.get(name) else {
        return false;
    };
    let Ok(id) = entry.as_reference() else {
        return false;
    };
    push_xobject_id(doc, id, out, seen, depth)
}

fn visit_resource_images(
    doc: &Document,
    resources: &Dictionary,
    out: &mut Vec<(&'static str, Vec<u8>)>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) {
    if depth > MAX_FORM_DEPTH {
        return;
    }
    let Ok(xobjects) = doc.get_dict_in_dict(resources, b"XObject") else {
        return;
    };
    for (_, value) in xobjects.iter() {
        let Ok(id) = value.as_reference() else {
            continue;
        };
        let _ = push_xobject_id(doc, id, out, seen, depth);
    }
}

fn push_xobject_id(
    doc: &Document,
    id: ObjectId,
    out: &mut Vec<(&'static str, Vec<u8>)>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> bool {
    if depth > MAX_FORM_DEPTH || !seen.insert(id) {
        return false;
    }
    let Ok(object) = doc.get_object(id) else {
        return false;
    };
    let Ok(stream) = object.as_stream() else {
        return false;
    };
    let subtype = stream
        .dict
        .get(b"Subtype")
        .ok()
        .and_then(|obj| obj.as_name().ok());
    match subtype {
        Some(b"Image") => {
            if let Some(file) = stream_image_file_bytes(stream) {
                out.push(file);
                true
            } else {
                false
            }
        }
        Some(b"Form") => {
            let before = out.len();
            if let Ok(form_res) = doc.get_dict_in_dict(&stream.dict, b"Resources") {
                visit_resource_images(doc, form_res, out, seen, depth + 1);
            }
            out.len() > before
        }
        _ => false,
    }
}

fn stream_image_file_bytes(stream: &Stream) -> Option<(&'static str, Vec<u8>)> {
    let expect_w = stream.dict.get(b"Width").ok().and_then(|o| o.as_i64().ok());
    let expect_h = stream.dict.get(b"Height").ok().and_then(|o| o.as_i64().ok());
    let filters: Vec<String> = stream
        .filters()
        .ok()
        .unwrap_or_default()
        .into_iter()
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect();
    if let Some(file) = recover_image_file(&stream.content, &filters, expect_w, expect_h) {
        return Some(file);
    }
    // Streams whose remaining filters lopdf can fully decode (e.g. LZW, predictors).
    let decoded = stream
        .decompressed_content_with_limit(MAX_PATH_A_DECODE)
        .ok()?;
    image_file_from_payload(&decoded, expect_w, expect_h)
}

fn extract_embedded_images_bytescrape(path: &Path) -> Result<Vec<EmbeddedImage>, String> {
    let data = fs::read(path).map_err(|err| err.to_string())?;
    let mut images = extract_image_file_streams(&data);
    if images.is_empty() {
        // Fallback for odd PDFs without parseable Image dicts (JPEG only).
        let blobs = extract_jpeg_blobs(&data);
        let max_len = blobs.iter().map(Vec::len).max().unwrap_or(0);
        let min_keep = (max_len / 5).max(8_192);
        images = blobs
            .into_iter()
            .filter(|bytes| bytes.len() >= min_keep)
            .filter_map(|bytes| sniff_image_ext(&bytes).map(|ext| (ext, bytes)))
            .collect();
    }
    if images.is_empty() {
        return Ok(Vec::new());
    }
    Ok(images
        .into_iter()
        .enumerate()
        .map(|(index, (ext, bytes))| EmbeddedImage {
            rel: format!("page-{:05}.{ext}", index + 1),
            bytes,
        })
        .collect())
}

fn extract_image_file_streams(data: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    let mut out = Vec::new();
    let mut search_from = 0;
    while search_from < data.len() {
        let Some(rel) = find_bytes(&data[search_from..], b"/Subtype") else {
            break;
        };
        let subtype_at = search_from + rel;
        let after = skip_ws(&data[subtype_at + b"/Subtype".len()..]);
        if !after.starts_with(b"/Image") {
            search_from = subtype_at + b"/Subtype".len();
            continue;
        }
        let dict_start = match rfind_bytes(&data[..subtype_at], b"<<") {
            Some(pos) => pos,
            None => {
                search_from = subtype_at + b"/Subtype".len();
                continue;
            }
        };
        let dict_end = match find_bytes(&data[subtype_at..], b">>") {
            Some(rel) => subtype_at + rel + 2,
            None => {
                search_from = subtype_at + b"/Subtype".len();
                continue;
            }
        };
        let dict = &data[dict_start..dict_end];
        search_from = dict_end;
        let Some(length) = dict_int(dict, b"/Length") else {
            continue;
        };
        let length = length as usize;
        let expect_h = dict_int(dict, b"/Height");
        let expect_w = dict_int(dict, b"/Width");
        let after_dict = skip_ws(&data[dict_end..]);
        let Some(stream_body) = after_dict.strip_prefix(b"stream") else {
            continue;
        };
        let stream_body = if stream_body.starts_with(b"\r\n") {
            &stream_body[2..]
        } else if stream_body.starts_with(b"\n") {
            &stream_body[1..]
        } else if stream_body.starts_with(b"\r") {
            &stream_body[1..]
        } else {
            continue;
        };
        if stream_body.len() < length {
            continue;
        }
        let payload = &stream_body[..length];
        if let Some((ext, bytes)) = recover_scraped_image(dict, payload, expect_w, expect_h) {
            if bytes.len() >= 1024 {
                out.push((ext, bytes));
            }
        }
    }
    out
}

fn first_jpeg_in(data: &[u8], expect_w: Option<i64>, expect_h: Option<i64>) -> Option<Vec<u8>> {
    let blobs = extract_jpeg_blobs(data);
    if blobs.is_empty() {
        return None;
    }
    if expect_w.is_some() || expect_h.is_some() {
        if let Some(matched) = blobs.iter().find(|blob| {
            jpeg_dimensions(blob)
                .map(|(w, h)| {
                    expect_w.map(|ew| ew as u32 == w).unwrap_or(true)
                        && expect_h.map(|eh| eh as u32 == h).unwrap_or(true)
                })
                .unwrap_or(false)
        }) {
            return Some(matched.clone());
        }
    }
    // Exporters sometimes append a second full-bleed JPEG; the page image is first.
    Some(blobs.into_iter().next().unwrap())
}

fn jpeg_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = data[i + 1];
        if marker == 0xD9 {
            break;
        }
        if marker == 0x00 || marker == 0xFF || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 1;
            continue;
        }
        if i + 3 >= data.len() {
            break;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if len < 2 || i + 2 + len > data.len() {
            i += 1;
            continue;
        }
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) && len >= 7 {
            let height = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
            let width = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
            return Some((width, height));
        }
        i += 2 + len;
    }
    None
}

fn dict_int(dict: &[u8], key: &[u8]) -> Option<i64> {
    let rel = find_bytes(dict, key)?;
    let rest = skip_ws(&dict[rel + key.len()..]);
    let mut end = 0;
    while end < rest.len() && rest[end].is_ascii_digit() {
        end += 1;
    }
    if end == 0 {
        return None;
    }
    std::str::from_utf8(&rest[..end])
        .ok()?
        .parse()
        .ok()
}

fn skip_ws(data: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < data.len() && data[i].is_ascii_whitespace() {
        i += 1;
    }
    &data[i..]
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn rfind_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    (0..=haystack.len() - needle.len())
        .rev()
        .find(|&i| &haystack[i..i + needle.len()] == needle)
}

fn extract_jpeg_blobs(data: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < data.len() {
        if data[i] != 0xFF || data[i + 1] != 0xD8 {
            i += 1;
            continue;
        }
        let start = i;
        i += 2;
        let mut end = None;
        while i + 1 < data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = data[i + 1];
            if marker == 0xD9 {
                end = Some(i + 2);
                break;
            }
            if marker == 0xD8 {
                break;
            }
            if marker == 0x00 || marker == 0xFF || (0xD0..=0xD7).contains(&marker) || marker == 0x01
            {
                i += 1;
                continue;
            }
            if i + 3 >= data.len() {
                break;
            }
            let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
            if len < 2 || i + 2 + len > data.len() {
                i += 1;
                continue;
            }
            i += 2 + len;
        }
        if let Some(end) = end {
            let blob = data[start..end].to_vec();
            if blob.len() >= 1024 {
                out.push(blob);
            }
            i = end;
        } else {
            i = start + 2;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Dictionary, Object, Stream};
    use std::io::Write;

    fn sample_jpeg() -> Vec<u8> {
        let rgb = image::RgbImage::from_fn(96, 64, |x, y| {
            let n = x.wrapping_mul(73).wrapping_add(y.wrapping_mul(151));
            image::Rgb([(n % 256) as u8, ((n / 3) % 256) as u8, ((n / 7) % 256) as u8])
        });
        let mut jpeg = Vec::new();
        let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90);
        rgb.write_with_encoder(encoder).expect("encode jpeg");
        jpeg
    }

    fn zlib_wrap(data: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(data).expect("zlib write");
        encoder.finish().expect("zlib finish")
    }

    #[test]
    fn recover_plain_jpeg() {
        let jpeg = sample_jpeg();
        let (ext, bytes) =
            recover_image_file(&jpeg, &["DCTDecode".into()], Some(96), Some(64)).unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes, jpeg);
    }

    #[test]
    fn recover_flate_wrapped_jpeg() {
        let jpeg = sample_jpeg();
        let wrapped = zlib_wrap(&jpeg);
        assert!(sniff_image_ext(&wrapped).is_none());
        let filters = vec!["FlateDecode".into(), "DCTDecode".into()];
        assert!(wrapped.len() >= 1024);
        let (ext, bytes) = recover_image_file(&wrapped, &filters, Some(96), Some(64)).unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes, jpeg);
    }

    #[test]
    fn recover_flate_wrapped_jpeg_without_filter_list() {
        let jpeg = sample_jpeg();
        let wrapped = zlib_wrap(&jpeg);
        let (ext, bytes) = recover_image_file(&wrapped, &[], Some(96), Some(64)).unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes, jpeg);
    }

    #[test]
    fn lopdf_stream_flate_wrapped_jpeg() {
        let jpeg = sample_jpeg();
        let wrapped = zlib_wrap(&jpeg);
        let mut dict = Dictionary::new();
        dict.set("Type", "XObject");
        dict.set("Subtype", "Image");
        dict.set("Width", 96);
        dict.set("Height", 64);
        dict.set(
            "Filter",
            vec![
                Object::Name(b"FlateDecode".to_vec()),
                Object::Name(b"DCTDecode".to_vec()),
            ],
        );
        let stream = Stream::new(dict, wrapped);
        assert!(
            stream
                .decompressed_content_with_limit(MAX_PATH_A_DECODE)
                .is_err(),
            "lopdf stops at DCTDecode"
        );
        let (ext, bytes) = stream_image_file_bytes(&stream).unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes, jpeg);
    }

    #[test]
    fn scrape_flate_wrapped_jpeg_dict() {
        let dict = b"<< /Subtype /Image /Width 96 /Height 64 /Filter [/FlateDecode /DCTDecode] >>";
        let names = scrape_dict_filters(dict);
        assert_eq!(names, vec!["FlateDecode", "DCTDecode"]);
        let jpeg = sample_jpeg();
        let wrapped = zlib_wrap(&jpeg);
        let (ext, bytes) = recover_scraped_image(dict, &wrapped, Some(96), Some(64)).unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes, jpeg);
    }

}
