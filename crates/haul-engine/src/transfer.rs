//! Transfer spawning, HTTP header extraction, and post-completion actions.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use haul_core::model::{ChecksumStatus, DiskInfo, DoneAction, Download, DownloadId, DownloadSource};
use haul_core::state::download::{self, DownloadEvent};
use reqwest::Client;
use rune_core::machine::{Attempt, Seq};
use tokio::sync::mpsc;

use crate::http::downloader::{
    DEFAULT_MIN_SPLIT, HttpJobConfig, HttpOutcome, HttpProgress, run_http_download,
};
use crate::http::probe::{ProbeResult, RequestHeaders, probe_url};
use crate::limiter::SpeedLimiter;
use crate::storage::{AppPaths, unique_dest_path};
use crate::torrent::TorrentEngine;

pub(crate) struct ActiveHttp {
    pub cancel: Arc<AtomicBool>,
    pub local_limiter: Arc<SpeedLimiter>,
    pub started_at: Instant,
}

pub(crate) enum InternalMsg {
    HttpProgress { id: DownloadId, progress: HttpProgress },
    HttpFinished { id: DownloadId, outcome: HttpOutcome },
    RefreshProbed {
        id: DownloadId,
        attempt: Attempt,
        new_url: String,
        result: Result<ProbeResult, String>,
    },
    Sha256Done { id: DownloadId, attempt: Attempt, status: ChecksumStatus },
    DiskUpdated(DiskInfo),
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn start_or_queue_now(
    id: DownloadId,
    seq: &mut Seq,
    downloads: &mut [Download],
    paths: &AppPaths,
    client: &Client,
    global_limiter: &Arc<SpeedLimiter>,
    torrent_engine: &Arc<TorrentEngine>,
    active_http: &mut HashMap<DownloadId, ActiveHttp>,
    int_tx: &mpsc::UnboundedSender<InternalMsg>,
) {
    if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
        let _ = download::step(seq, &mut d.state, DownloadEvent::Resume);
    }
    spawn_download_transfer(
        id,
        downloads,
        paths,
        client,
        global_limiter,
        torrent_engine,
        active_http,
        int_tx,
    )
    .await;
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn spawn_download_transfer(
    id: DownloadId,
    downloads: &mut [Download],
    paths: &AppPaths,
    client: &Client,
    global_limiter: &Arc<SpeedLimiter>,
    torrent_engine: &Arc<TorrentEngine>,
    active_http: &mut HashMap<DownloadId, ActiveHttp>,
    int_tx: &mpsc::UnboundedSender<InternalMsg>,
) {
    if active_http.contains_key(&id) {
        return;
    }
    let Some(dl) = downloads.iter().find(|d| d.id == id).cloned() else {
        return;
    };

    if dl.source.is_torrent() {
        let play_early = dl.torrent.as_ref().is_some_and(|t| t.play_early);
        let _ = torrent_engine.resume(id, play_early).await;
        return;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let local_limiter = Arc::new(SpeedLimiter::new(dl.speed_limit_bps));
    active_http.insert(
        id,
        ActiveHttp {
            cancel: cancel.clone(),
            local_limiter: local_limiter.clone(),
            started_at: Instant::now(),
        },
    );

    let client = client.clone();
    let global_limiter = global_limiter.clone();
    let int_tx = int_tx.clone();
    let save_dir_abs = paths.resolve_folder(&dl.save_dir);

    tokio::spawn(async move {
        let headers = headers_for(&dl.source);
        let url = dl.source.primary_uri().to_owned();
        let (total_bytes, supports_ranges, dest_path) =
            if dl.total_bytes.is_some() && !dl.segments.is_empty() {
                (dl.total_bytes, dl.source.supports_resume(), PathBuf::from(&dl.file_path))
            } else {
                match probe_url(&client, &url, &headers).await {
                    Ok(p) => {
                        let dest = if dl.file_path.is_empty() {
                            unique_dest_path(&save_dir_abs, &p.filename)
                        } else {
                            PathBuf::from(&dl.file_path)
                        };
                        (p.total_bytes.or(dl.total_bytes), p.supports_ranges, dest)
                    }
                    Err(err) => {
                        let _ = int_tx.send(InternalMsg::HttpFinished {
                            id,
                            outcome: HttpOutcome::Failed {
                                reason: err.to_string(),
                                expired_link: err.to_string().contains("403")
                                    || err.to_string().contains("401"),
                                downloaded_bytes: dl.downloaded_bytes,
                                segments: dl.segments,
                            },
                        });
                        return;
                    }
                }
            };

        let cfg = HttpJobConfig {
            url,
            dest_path,
            total_bytes,
            supports_ranges,
            max_connections: dl.max_connections.clamp(1, 16),
            min_split_bytes: DEFAULT_MIN_SPLIT,
            existing_segments: dl.segments,
            headers,
        };

        let (ptx, mut prx) = mpsc::unbounded_channel();
        let fwd_tx = int_tx.clone();
        let fwd = tokio::spawn(async move {
            while let Some(progress) = prx.recv().await {
                let _ = fwd_tx.send(InternalMsg::HttpProgress { id, progress });
            }
        });

        let outcome =
            run_http_download(client, cfg, cancel, global_limiter, local_limiter, ptx).await;
        let _ = fwd.await;
        let _ = int_tx.send(InternalMsg::HttpFinished { id, outcome });
    });
}

pub(crate) fn headers_for(source: &DownloadSource) -> RequestHeaders {
    match source {
        DownloadSource::Http { referrer, cookies, user_agent, .. } => RequestHeaders {
            referrer: referrer.clone(),
            cookies: cookies.clone(),
            user_agent: user_agent.clone(),
        },
        DownloadSource::Torrent { .. } => RequestHeaders::default(),
    }
}

pub(crate) fn run_done_action(action: DoneAction, folder: &str, paths: &AppPaths) {
    match action {
        DoneAction::Notify | DoneAction::Nothing | DoneAction::QuitHaul => {}
        DoneAction::OpenFolder => {
            let p = paths.resolve_folder(folder);
            let _ = std::process::Command::new("open").arg(p).spawn();
        }
        DoneAction::SleepMac => {
            let _ = std::process::Command::new("pmset").arg("sleepnow").spawn();
        }
    }
}
