//! App-wide HTTP egress: Settings → Proxy applied to every ureq request.
//! Loopback hosts bypass the proxy. Call sites use [`agent`] / [`agent_for_url`]
//! instead of bare `ureq::` builders.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

static NETWORK: OnceLock<Mutex<NetworkConfig>> = OnceLock::new();

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConfig {
    pub proxy_enabled: Option<bool>,
    pub proxy_type: Option<String>,
    pub proxy_host: Option<String>,
    pub proxy_port: Option<u16>,
    pub proxy_user: Option<String>,
    pub proxy_pass: Option<String>,
}

fn network_slot() -> &'static Mutex<NetworkConfig> {
    NETWORK.get_or_init(|| Mutex::new(NetworkConfig::default()))
}

/// Replace the process-wide proxy settings (synced from the reader UI).
pub fn set_network_config(cfg: NetworkConfig) {
    if let Ok(mut guard) = network_slot().lock() {
        *guard = cfg;
    }
}

pub fn network_config() -> NetworkConfig {
    network_slot()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
pub fn set_app_network_config(network: NetworkConfig) {
    set_network_config(network);
}

fn proxy_url(cfg: &NetworkConfig) -> Result<Option<String>, String> {
    if !cfg.proxy_enabled.unwrap_or(false) {
        return Ok(None);
    }
    let host = cfg.proxy_host.as_deref().unwrap_or("").trim();
    if host.is_empty() {
        return Err("proxy host is empty".into());
    }
    let port = cfg.proxy_port.unwrap_or(0);
    if port == 0 {
        return Err("proxy port is invalid".into());
    }
    let scheme = match cfg.proxy_type.as_deref().unwrap_or("http").to_ascii_lowercase().as_str() {
        "socks4" | "socks4a" => "socks4",
        "socks5" | "socks" => "socks5",
        _ => "http",
    };
    let user = cfg.proxy_user.as_deref().unwrap_or("").trim();
    let pass = cfg.proxy_pass.as_deref().unwrap_or("");
    if !user.is_empty() {
        let enc_user = urlencoding_lite(user);
        let enc_pass = urlencoding_lite(pass);
        Ok(Some(format!(
            "{scheme}://{enc_user}:{enc_pass}@{host}:{port}"
        )))
    } else {
        Ok(Some(format!("{scheme}://{host}:{port}")))
    }
}

fn urlencoding_lite(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// True for hosts that must not go through the configured proxy.
pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    h == "localhost"
        || h == "127.0.0.1"
        || h == "::1"
        || h == "0:0:0:0:0:0:0:1"
        || h.ends_with(".localhost")
}

fn host_from_url(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next()?;
    if let Some(inner) = hostport.strip_prefix('[') {
        return inner.split(']').next();
    }
    Some(hostport.split(':').next().unwrap_or(hostport))
}

pub fn is_loopback_url(url: &str) -> bool {
    host_from_url(url).is_some_and(is_loopback_host)
}

fn build_agent_from_cfg(cfg: &NetworkConfig, timeout: Duration) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new().timeout(timeout);
    if let Some(proxy) = proxy_url(cfg)? {
        let proxy = ureq::Proxy::new(&proxy).map_err(|err| err.to_string())?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build())
}

fn direct_agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new().timeout(timeout).build()
}

/// Agent using the process-wide proxy settings.
pub fn agent_with_timeout(timeout: Duration) -> Result<ureq::Agent, String> {
    build_agent_from_cfg(&network_config(), timeout)
}

pub fn agent() -> Result<ureq::Agent, String> {
    agent_with_timeout(Duration::from_secs(120))
}

/// Same as [`agent_with_timeout`], but loopback URLs always go direct.
pub fn agent_for_url(url: &str, timeout: Duration) -> Result<ureq::Agent, String> {
    if is_loopback_url(url) {
        return Ok(direct_agent(timeout));
    }
    agent_with_timeout(timeout)
}

/// Build an agent from an explicit config (proxy test / temporary override).
pub fn agent_from_config(cfg: &NetworkConfig, timeout: Duration) -> Result<ureq::Agent, String> {
    build_agent_from_cfg(cfg, timeout)
}

/// Build an agent for `url` from an explicit config (loopback still bypasses).
pub fn agent_from_config_for_url(
    cfg: &NetworkConfig,
    url: &str,
    timeout: Duration,
) -> Result<ureq::Agent, String> {
    if is_loopback_url(url) {
        return Ok(direct_agent(timeout));
    }
    build_agent_from_cfg(cfg, timeout)
}
