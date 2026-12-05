//! Off-UI-thread state persistence, directory resolution, and volume disk-space queries.

use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use directories::{BaseDirs, UserDirs};
use sdm_core::format::expand_tilde;
use sdm_core::{DiskInfo, PersistedState};

#[derive(Clone, Debug)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub state_file: PathBuf,
    pub ipc_socket: PathBuf,
    pub torrent_dir: PathBuf,
    pub home_dir: Option<String>,
}

impl AppPaths {
    pub fn default_macos() -> Self {
        let home_dir = BaseDirs::new().map(|b| b.home_dir().to_string_lossy().into_owned());
        let data_dir = home_dir
            .as_deref()
            .map(|h| PathBuf::from(h).join("Library/Application Support/Simple Download Manager"))
            .unwrap_or_else(|| PathBuf::from("/tmp/simple-download-manager"));
        Self::from_root(data_dir, home_dir)
    }

    pub fn from_root(data_dir: PathBuf, home_dir: Option<String>) -> Self {
        let state_file = data_dir.join("state.json");
        let ipc_socket = data_dir.join("ipc.sock");
        let torrent_dir = data_dir.join("rqbit");
        Self { data_dir, state_file, ipc_socket, torrent_dir, home_dir }
    }

    pub fn resolve_folder(&self, raw: &str) -> PathBuf {
        PathBuf::from(expand_tilde(raw, self.home_dir.as_deref()))
    }

    pub fn default_downloads_dir(&self) -> PathBuf {
        UserDirs::new()
            .and_then(|u| u.download_dir().map(Path::to_path_buf))
            .unwrap_or_else(|| self.resolve_folder("~/Downloads"))
    }
}

pub async fn load_state(path: PathBuf) -> Result<PersistedState> {
    tokio::task::spawn_blocking(move || load_state_sync(&path))
        .await
        .context("load state join")?
}

pub fn load_state_sync(path: &Path) -> Result<PersistedState> {
    if !path.exists() {
        return Ok(PersistedState::default());
    }
    let data = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let parsed: PersistedState = serde_json::from_str(&data)?;
    Ok(parsed)
}

/// Atomically writes `state` via a sibling temp file + sync + rename (always run off the UI thread).
pub async fn save_state(path: PathBuf, state: PersistedState) -> Result<()> {
    tokio::task::spawn_blocking(move || save_state_sync(&path, &state))
        .await
        .context("save state join")?
}

pub fn save_state_sync(path: &Path, state: &PersistedState) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(state)?;
    let tmp = path.with_extension("json.tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(&json)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Queries free and total bytes on the filesystem containing `path` using POSIX `statvfs`.
pub async fn query_disk_info(path: PathBuf) -> DiskInfo {
    tokio::task::spawn_blocking(move || query_disk_info_sync(&path))
        .await
        .unwrap_or_default()
}

#[allow(unsafe_code)]
pub fn query_disk_info_sync(path: &Path) -> DiskInfo {
    let target = if path.exists() { path } else { Path::new("/") };
    let Ok(cpath) = CString::new(target.as_os_str().as_bytes()) else {
        return DiskInfo::default();
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `cpath` is a valid NUL-terminated path and `stat` is a valid out-pointer.
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc != 0 {
        return DiskInfo::default();
    }
    let frag = stat.f_frsize as u64;
    let total_bytes = (stat.f_blocks as u64).saturating_mul(frag);
    let free_bytes = (stat.f_bavail as u64).saturating_mul(frag);
    DiskInfo { volume_name: volume_name_for(target), total_bytes, free_bytes }
}

fn volume_name_for(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix("/Volumes/")
        && let Some(vol) = rest.split('/').next()
        && !vol.is_empty()
    {
        return vol.to_owned();
    }
    "Macintosh HD".into()
}

/// Picks a non-colliding file path (`report.pdf` -> `report (1).pdf` if needed).
pub fn unique_dest_path(dir: &Path, filename: &str) -> PathBuf {
    let clean = sanitize_filename(filename);
    let candidate = dir.join(&clean);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(&clean).file_stem().and_then(|s| s.to_str()).unwrap_or("download");
    let ext = Path::new(&clean).extension().and_then(|s| s.to_str());
    for i in 1..10_000 {
        let name = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let next = dir.join(name);
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}-{}", uuid::Uuid::new_v4()))
}

pub fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("download").trim();
    let cleaned: String = base
        .chars()
        .map(|c| if matches!(c, '\0'..='\x1f' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "download.bin".into()
    } else {
        cleaned
    }
}
