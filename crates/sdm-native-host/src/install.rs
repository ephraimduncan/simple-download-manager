//! Generates and installs macOS NativeMessagingHosts JSON manifests for Chromium browsers
//! (Chrome, Edge, Chromium, Brave, Arc) and Firefox pointing at `sdm-native-host`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use directories::BaseDirs;
use sdm_core::protocol::NATIVE_HOST_NAME;
use serde_json::json;

pub const DEFAULT_FIREFOX_EXT_ID: &str = "simple-download-manager@ephraimduncan";
/// The Chrome and Edge extension ID, fixed by the `key` in the extension's Chrome manifest.
pub const DEFAULT_CHROME_EXT_ID: &str = "bcbahoblgdghhnkloclmlbgfgbjkjkca";

pub fn chrome_manifest_json(host_binary: &Path, allowed_origins: &[String]) -> serde_json::Value {
    json!({
        "name": NATIVE_HOST_NAME,
        "description": "Simple Download Manager native messaging host",
        "path": host_binary.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": allowed_origins,
    })
}

pub fn firefox_manifest_json(host_binary: &Path) -> serde_json::Value {
    json!({
        "name": NATIVE_HOST_NAME,
        "description": "Simple Download Manager native messaging host",
        "path": host_binary.to_string_lossy(),
        "type": "stdio",
        "allowed_extensions": [DEFAULT_FIREFOX_EXT_ID],
    })
}

pub fn install_macos_manifests(host_binary: &Path, chrome_ext_id: Option<&str>) -> Result<Vec<PathBuf>> {
    let base = BaseDirs::new().context("resolve home directory")?;
    let app_support = base.home_dir().join("Library/Application Support");

    let id = chrome_ext_id.unwrap_or(DEFAULT_CHROME_EXT_ID);
    let origins = vec![format!("chrome-extension://{id}/")];
    let chrome_payload = serde_json::to_vec_pretty(&chrome_manifest_json(host_binary, &origins))?;
    let firefox_payload = serde_json::to_vec_pretty(&firefox_manifest_json(host_binary))?;

    let targets: [(&str, &[u8]); 6] = [
        ("Google/Chrome/NativeMessagingHosts", &chrome_payload),
        ("Microsoft Edge/NativeMessagingHosts", &chrome_payload),
        ("Chromium/NativeMessagingHosts", &chrome_payload),
        ("BraveSoftware/Brave-Browser/NativeMessagingHosts", &chrome_payload),
        ("Arc/User Data/NativeMessagingHosts", &chrome_payload),
        ("Mozilla/NativeMessagingHosts", &firefox_payload),
    ];

    let mut written = Vec::new();
    for (rel, body) in targets {
        let dir = app_support.join(rel);
        if let Err(err) = fs::create_dir_all(&dir) {
            eprintln!("skip {}: {err}", dir.display());
            continue;
        }
        let manifest_path = dir.join(format!("{NATIVE_HOST_NAME}.json"));
        fs::write(&manifest_path, body)?;
        written.push(manifest_path);
    }
    Ok(written)
}
