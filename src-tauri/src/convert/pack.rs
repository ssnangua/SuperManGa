use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipWriter};

/// Pack ordered image files into a CBZ (zip) at `dest`.
/// `files` is `(disk path, zip entry name)`; entry names may include folders.
/// When `encrypt_password` is set, entries are AES-256 encrypted.
pub fn pack_cbz_files(
    files: &[(PathBuf, String)],
    dest: &Path,
    encrypt_password: Option<&str>,
    on_progress: &mut dyn FnMut(usize),
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let tmp = dest.with_extension("cbz.partial");
    if tmp.exists() {
        fs::remove_file(&tmp).map_err(|err| err.to_string())?;
    }
    {
        let file = File::create(&tmp).map_err(|err| err.to_string())?;
        let mut zip = ZipWriter::new(BufWriter::new(file));
        // Images are already compressed; Store avoids a useless Deflate pass.
        let mut options =
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        if let Some(password) = encrypt_password {
            options = options.with_aes_encryption(AesMode::Aes256, password);
        }
        for (index, (path, name)) in files.iter().enumerate() {
            let bytes = fs::read(path).map_err(|err| err.to_string())?;
            zip.start_file(name, options)
                .map_err(|err| err.to_string())?;
            zip.write_all(&bytes).map_err(|err| err.to_string())?;
            on_progress(index + 1);
        }
        zip.finish().map_err(|err| err.to_string())?;
    }
    if dest.exists() {
        fs::remove_file(dest).map_err(|err| err.to_string())?;
    }
    fs::rename(&tmp, dest).map_err(|err| err.to_string())?;
    Ok(())
}
