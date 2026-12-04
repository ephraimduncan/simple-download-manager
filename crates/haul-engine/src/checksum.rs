//! Off-UI-thread SHA-256 computation and verification.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use haul_core::ChecksumStatus;
use sha2::{Digest, Sha256};

pub async fn compute_sha256(path: PathBuf) -> Result<String> {
    tokio::task::spawn_blocking(move || compute_sha256_sync(&path))
        .await
        .context("sha256 task join error")?
}

pub fn compute_sha256_sync(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("open {} for sha256", path.display()))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub async fn verify_file(path: PathBuf, expected: Option<String>) -> ChecksumStatus {
    match compute_sha256(path).await {
        Ok(actual) => match expected.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
            Some(exp) if exp == actual => ChecksumStatus::Matched { sha256: actual },
            Some(exp) => ChecksumStatus::Mismatch { expected: exp, actual },
            None => ChecksumStatus::Computed { sha256: actual },
        },
        Err(err) => ChecksumStatus::Error { message: err.to_string() },
    }
}
