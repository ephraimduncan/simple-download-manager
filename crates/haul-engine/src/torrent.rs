//! BitTorrent engine backed by `librqbit`: magnet links, `.torrent` files, file selection,
//! sequential "Play early" piece ordering, seed ratio stop, and 40-bucket piece map.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use haul_core::{DownloadId, PIECE_MAP_BUCKETS, SeedRatioPolicy, TorrentFileItem};
use librqbit::api::TorrentIdOrHash;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, Api, ManagedTorrent, Session,
    SessionOptions, SessionPersistenceConfig,
};
use tokio::io::AsyncReadExt;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

#[derive(Clone, Debug)]
pub struct InspectedTorrent {
    pub name: String,
    pub info_hash: String,
    pub peers_found: u32,
    pub root_folder: Option<String>,
    pub files: Vec<TorrentFileItem>,
}

#[derive(Clone, Debug)]
pub struct TorrentTick {
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers_connected: u32,
    pub peers_total: u32,
    pub total_pieces: usize,
    pub piece_buckets: Vec<u8>,
    pub file_progress: Vec<u64>,
    pub finished: bool,
    pub paused: bool,
    pub error: Option<String>,
}

struct ManagedEntry {
    rqbit_id: usize,
    handle: Arc<ManagedTorrent>,
    play_early_task: Option<JoinHandle<()>>,
}

pub struct TorrentEngine {
    default_dir: PathBuf,
    persistence_dir: PathBuf,
    session: Mutex<Option<Arc<Session>>>,
    torrents: Mutex<HashMap<DownloadId, ManagedEntry>>,
}

impl TorrentEngine {
    pub fn new(default_dir: PathBuf, persistence_dir: PathBuf) -> Self {
        Self {
            default_dir,
            persistence_dir,
            session: Mutex::new(None),
            torrents: Mutex::new(HashMap::new()),
        }
    }

    async fn ensure_session(&self) -> Result<Arc<Session>> {
        let mut guard = self.session.lock().await;
        if let Some(ref s) = *guard {
            return Ok(s.clone());
        }
        tokio::fs::create_dir_all(&self.default_dir).await.ok();
        tokio::fs::create_dir_all(&self.persistence_dir).await.ok();
        let opts = SessionOptions {
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(self.persistence_dir.clone()),
            }),
            ..SessionOptions::default()
        };
        let session = Session::new_with_opts(self.default_dir.clone(), opts)
            .await
            .context("init librqbit session")?;
        *guard = Some(session.clone());
        Ok(session)
    }

    /// Inspects a magnet link or local `.torrent` file (`list_only = true`) so the Add Torrent
    /// dialog can display the file tree and peer count before downloading.
    pub async fn inspect(&self, uri_or_path: &str) -> Result<InspectedTorrent> {
        let session = self.ensure_session().await?;
        let add = add_torrent_input(uri_or_path).await?;
        let opts = AddTorrentOptions { list_only: true, ..AddTorrentOptions::default() };
        let resp = session.add_torrent(add, Some(opts)).await.context("inspect torrent")?;
        let list = match resp {
            AddTorrentResponse::ListOnly(l) => l,
            _ => anyhow::bail!("expected list_only response"),
        };

        let name = list
            .info
            .name()
            .map(|n| n.into_owned())
            .unwrap_or_else(|| list.info_hash.as_string());

        let mut files = Vec::new();
        for (idx, f) in list.info.iter_file_details().enumerate() {
            let path = f.filename.to_string();
            files.push(TorrentFileItem {
                index: idx,
                path,
                size_bytes: f.len,
                selected: true,
                downloaded_bytes: 0,
                is_dir_summary: false,
            });
        }
        let root_folder = (files.len() > 1).then(|| name.clone());

        Ok(InspectedTorrent {
            name,
            info_hash: list.info_hash.as_string(),
            peers_found: list.seen_peers.len() as u32,
            root_folder,
            files,
        })
    }

    /// Starts (or attaches) a torrent download in `output_folder` with chosen file indices,
    /// optional "Play early" sequential ordering, and rate limits.
    #[allow(clippy::too_many_arguments)]
    pub async fn start_torrent(
        &self,
        id: DownloadId,
        uri_or_path: &str,
        output_folder: PathBuf,
        only_files: Option<Vec<usize>>,
        paused: bool,
        play_early: bool,
        down_limit_bps: Option<u64>,
        up_limit_bps: Option<u64>,
    ) -> Result<String> {
        let session = self.ensure_session().await?;
        tokio::fs::create_dir_all(&output_folder).await.ok();
        let add = add_torrent_input(uri_or_path).await?;
        let opts = AddTorrentOptions {
            paused,
            only_files: only_files.clone(),
            overwrite: true,
            output_folder: Some(output_folder.to_string_lossy().into_owned()),
            ratelimits: LimitsConfig {
                download_bps: down_limit_bps.and_then(|v| NonZeroU32::new(v.min(u32::MAX as u64) as u32)),
                upload_bps: up_limit_bps.and_then(|v| NonZeroU32::new(v.min(u32::MAX as u64) as u32)),
            },
            ..AddTorrentOptions::default()
        };

        let resp = session.add_torrent(add, Some(opts)).await.context("add torrent")?;
        let (rqbit_id, handle) = match resp {
            AddTorrentResponse::Added(tid, h) | AddTorrentResponse::AlreadyManaged(tid, h) => (tid, h),
            AddTorrentResponse::ListOnly(_) => anyhow::bail!("unexpected list_only response"),
        };

        let info_hash = handle.info_hash().as_string();
        let play_early_task = if play_early && !paused {
            spawn_play_early_driver(handle.clone(), only_files.as_deref())
        } else {
            None
        };

        self.torrents.lock().await.insert(
            id,
            ManagedEntry { rqbit_id, handle, play_early_task },
        );
        Ok(info_hash)
    }

    pub async fn pause(&self, id: DownloadId) -> Result<()> {
        let session = self.ensure_session().await?;
        let mut map = self.torrents.lock().await;
        if let Some(entry) = map.get_mut(&id) {
            if let Some(t) = entry.play_early_task.take() {
                t.abort();
            }
            session.pause(&entry.handle).await?;
        }
        Ok(())
    }

    pub async fn resume(&self, id: DownloadId, play_early: bool) -> Result<()> {
        let session = self.ensure_session().await?;
        let mut map = self.torrents.lock().await;
        if let Some(entry) = map.get_mut(&id) {
            session.unpause(&entry.handle).await?;
            if play_early && entry.play_early_task.is_none() {
                let only = entry.handle.only_files();
                entry.play_early_task = spawn_play_early_driver(entry.handle.clone(), only.as_deref());
            }
        }
        Ok(())
    }

    pub async fn update_only_files(&self, id: DownloadId, selected: HashSet<usize>) -> Result<()> {
        let session = self.ensure_session().await?;
        let map = self.torrents.lock().await;
        if let Some(entry) = map.get(&id) {
            session.update_only_files(&entry.handle, &selected).await?;
        }
        Ok(())
    }

    pub async fn set_play_early(&self, id: DownloadId, enabled: bool) {
        let mut map = self.torrents.lock().await;
        if let Some(entry) = map.get_mut(&id) {
            if enabled {
                if entry.play_early_task.is_none() {
                    let only = entry.handle.only_files();
                    entry.play_early_task = spawn_play_early_driver(entry.handle.clone(), only.as_deref());
                }
            } else if let Some(task) = entry.play_early_task.take() {
                task.abort();
            }
        }
    }

    pub async fn remove(&self, id: DownloadId, delete_files: bool) -> Result<()> {
        let session = self.ensure_session().await?;
        if let Some(mut entry) = self.torrents.lock().await.remove(&id) {
            if let Some(t) = entry.play_early_task.take() {
                t.abort();
            }
            let _ = session.delete(TorrentIdOrHash::Id(entry.rqbit_id), delete_files).await;
        }
        Ok(())
    }

    pub async fn set_global_limits(&self, down_bps: Option<u64>, up_bps: Option<u64>) {
        if let Some(ref session) = *self.session.lock().await {
            session
                .ratelimits
                .set_download_bps(down_bps.and_then(|v| NonZeroU32::new(v.min(u32::MAX as u64) as u32)));
            session
                .ratelimits
                .set_upload_bps(up_bps.and_then(|v| NonZeroU32::new(v.min(u32::MAX as u64) as u32)));
        }
    }

    /// Polls live stats and 40-bucket piece bitfield for every active managed torrent.
    pub async fn poll_all(&self) -> Vec<(DownloadId, TorrentTick)> {
        let session = {
            let guard = self.session.lock().await;
            match &*guard {
                Some(s) => s.clone(),
                None => return Vec::new(),
            }
        };
        let api = Api::new(session, None);
        let entries: Vec<(DownloadId, usize, Arc<ManagedTorrent>)> = {
            let map = self.torrents.lock().await;
            map.iter().map(|(&id, e)| (id, e.rqbit_id, e.handle.clone())).collect()
        };

        let mut out = Vec::with_capacity(entries.len());
        for (id, rqbit_id, handle) in entries {
            let stats = handle.stats();
            let (down_bps, up_bps, peers_conn, peers_tot) = match &stats.live {
                Some(live) => {
                    let down = (live.download_speed.mbps * 1_000_000.0 / 8.0).max(0.0) as u64;
                    let up = (live.upload_speed.mbps * 1_000_000.0 / 8.0).max(0.0) as u64;
                    let ps = &live.snapshot.peer_stats;
                    (down, up, ps.live, ps.seen.max(ps.live))
                }
                None => (0, 0, 0, 0),
            };
            let (total_pieces, piece_buckets) = match api.api_dump_haves(TorrentIdOrHash::Id(rqbit_id)) {
                Ok((bf, total)) => (total as usize, bucketize_bitfield(bf.as_bitslice(), total as usize)),
                Err(_) => (0, vec![0u8; PIECE_MAP_BUCKETS]),
            };

            out.push((
                id,
                TorrentTick {
                    total_bytes: stats.total_bytes,
                    downloaded_bytes: stats.progress_bytes,
                    uploaded_bytes: stats.uploaded_bytes,
                    download_speed_bps: down_bps,
                    upload_speed_bps: up_bps,
                    peers_connected: peers_conn,
                    peers_total: peers_tot,
                    total_pieces,
                    piece_buckets,
                    file_progress: stats.file_progress,
                    finished: stats.finished,
                    paused: handle.is_paused(),
                    error: stats.error,
                },
            ));
        }
        out
    }

    pub async fn enforce_seed_ratio(&self, id: DownloadId, policy: SeedRatioPolicy, downloaded: u64, uploaded: u64) -> bool {
        if policy.reached(downloaded, uploaded) {
            let _ = self.pause(id).await;
            return true;
        }
        false
    }
}

async fn add_torrent_input(uri_or_path: &str) -> Result<AddTorrent<'static>> {
    if uri_or_path.starts_with("magnet:")
        || uri_or_path.starts_with("http://")
        || uri_or_path.starts_with("https://")
    {
        Ok(AddTorrent::from_url(uri_or_path.to_owned()))
    } else {
        let bytes = tokio::fs::read(uri_or_path)
            .await
            .with_context(|| format!("read torrent file {uri_or_path}"))?;
        Ok(AddTorrent::from_bytes(bytes))
    }
}

/// Opens a sequential `FileStream` on the first selected file so librqbit prioritizes pieces
/// in strict playback order ("Play early — download in order, to watch sooner").
fn spawn_play_early_driver(
    handle: Arc<ManagedTorrent>,
    only_files: Option<&[usize]>,
) -> Option<JoinHandle<()>> {
    let target_file = only_files.and_then(|v| v.first().copied()).unwrap_or(0);
    Some(tokio::spawn(async move {
        let Ok(mut stream) = handle.stream(target_file).await else {
            return;
        };
        let mut discard = vec![0u8; 64 * 1024];
        loop {
            match stream.read(&mut discard).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }))
}

/// Buckets a librqbit piece bitfield into 40 percentage buckets (`0..=100`) for the drawer piece map.
pub fn bucketize_bitfield<T: bitvec::store::BitStore, O: bitvec::order::BitOrder>(
    bits: &bitvec::slice::BitSlice<T, O>,
    total_pieces: usize,
) -> Vec<u8> {
    let mut buckets = vec![0u8; PIECE_MAP_BUCKETS];
    if total_pieces == 0 {
        return buckets;
    }
    for (b, slot) in buckets.iter_mut().enumerate() {
        let start = b * total_pieces / PIECE_MAP_BUCKETS;
        let end = ((b + 1) * total_pieces / PIECE_MAP_BUCKETS).max(start + 1).min(total_pieces);
        let mut have = 0usize;
        let mut count = 0usize;
        for idx in start..end {
            count += 1;
            if bits.get(idx).as_deref().copied().unwrap_or(false) {
                have += 1;
            }
        }
        *slot = (have * 100).checked_div(count).unwrap_or(0).min(100) as u8;
    }
    buckets
}
