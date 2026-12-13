use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::http;
use super::ProgressEvent;

pub use crate::http::NetworkConfig;

pub(crate) fn build_agent(cfg: &NetworkConfig) -> Result<ureq::Agent, String> {
    http::agent_from_config(cfg, Duration::from_secs(120))
}

pub(crate) fn build_agent_with_timeout(
    cfg: &NetworkConfig,
    timeout: Duration,
) -> Result<ureq::Agent, String> {
    http::agent_from_config(cfg, timeout)
}

pub fn download_to_file_with_options(
    app: &AppHandle,
    kind: &str,
    id: &str,
    url: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
    cfg: &NetworkConfig,
    emit_completion: bool,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let part = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|s| s.to_str()).unwrap_or("bin")
    ));
    // Keep install invoke payloads working, and refresh the process-wide proxy.
    http::set_network_config(cfg.clone());
    let agent = http::agent_for_url(url, Duration::from_secs(120))?;
    let response = agent
        .get(url)
        .call()
        .map_err(|err| format!("download failed: {err}"))?;
    let total = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let mut reader = response.into_reader();
    let mut file = File::create(&part).map_err(|err| err.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let mut last_emit = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|err| err.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|err| err.to_string())?;
        hasher.update(&buf[..n]);
        done += n as u64;
        let crossed_percent = match (total, last_emit) {
            (Some(t), last) if t > 0 => {
                let prev = ((last.min(t) as f64 / t as f64) * 100.0).floor() as u32;
                let curr = ((done.min(t) as f64 / t as f64) * 100.0).floor() as u32;
                curr > prev
            }
            _ => false,
        };
        if done - last_emit >= 512 * 1024 || crossed_percent || total.is_some_and(|t| done >= t) {
            last_emit = done;
            let percent = total.map(|t| ((done.min(t) as f64 / t as f64) * 100.0).round() as u32);
            let _ = app.emit(
                "asset-progress",
                ProgressEvent {
                    kind: kind.into(),
                    id: id.into(),
                    done,
                    total,
                    percent,
                },
            );
        }
    }
    file.flush().map_err(|err| err.to_string())?;
    drop(file);
    let digest = hex::encode(hasher.finalize());
    if let Some(expected) = expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        if !digest.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "checksum mismatch: expected {expected}, got {digest}"
            ));
        }
    }
    if dest.exists() {
        fs::remove_file(dest).map_err(|err| err.to_string())?;
    }
    fs::rename(&part, dest).map_err(|err| err.to_string())?;
    if emit_completion {
        let _ = app.emit(
            "asset-progress",
            ProgressEvent {
                kind: kind.into(),
                id: id.into(),
                done,
                total: total.or(Some(done)),
                percent: Some(100),
            },
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn test_download_proxy(cfg: NetworkConfig, test_url: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let url = test_url.trim();
        if url.is_empty() {
            return Err("test url is empty".into());
        }
        let agent = http::agent_from_config_for_url(&cfg, url, Duration::from_secs(30))?;
        let response = agent
            .get(url)
            .call()
            .map_err(|err| format!("proxy test failed: {err}"))?;
        Ok(format!("HTTP {}", response.status()))
    })
    .await
    .map_err(|err| err.to_string())?
}
