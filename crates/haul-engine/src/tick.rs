//! Periodic 1-second torrent polling and queue scheduler stepping.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use chrono::{Local, Timelike, Utc};
use haul_core::model::{ClockTime, Download, DownloadId, QueueId, SeedRatioPolicy, Settings};
use haul_core::state::download::{self, DownloadEffect, DownloadEvent, DownloadState};
use haul_core::state::queue::{self, QueueEffect, QueueEvent, QueueMode};
use reqwest::Client;
use rune_core::machine::Seq;
use tokio::sync::mpsc;

use crate::limiter::SpeedLimiter;
use crate::storage::AppPaths;
use crate::torrent::TorrentEngine;
use crate::transfer::{ActiveHttp, InternalMsg, run_done_action, start_or_queue_now};

pub(crate) struct TickDirty {
    pub ui: bool,
    pub persist: bool,
}

pub(crate) async fn poll_torrents(
    seq: &mut Seq,
    downloads: &mut [Download],
    torrent_engine: &Arc<TorrentEngine>,
) -> TickDirty {
    let mut dirty = TickDirty { ui: false, persist: false };

    for (tid, t) in torrent_engine.poll_all().await {
        if let Some(d) = downloads.iter_mut().find(|d| d.id == tid) {
            if t.total_bytes > 0 {
                d.total_bytes = Some(t.total_bytes);
            }
            d.downloaded_bytes = t.downloaded_bytes;
            d.speed_bps = t.download_speed_bps;
            let mut seed_policy = SeedRatioPolicy::default();
            if let Some(ref mut tm) = d.torrent {
                tm.peers_connected = t.peers_connected;
                tm.peers_total = t.peers_total;
                tm.upload_speed_bps = t.upload_speed_bps;
                tm.uploaded_bytes = t.uploaded_bytes;
                tm.total_pieces = t.total_pieces;
                tm.piece_buckets = t.piece_buckets;
                for (i, &prog) in t.file_progress.iter().enumerate() {
                    if let Some(f) = tm.files.get_mut(i) {
                        f.downloaded_bytes = prog;
                    }
                }
                seed_policy = tm.seed_policy;
            }
            if let Some(err) = t.error {
                let pct = d.progress_pct();
                let _ = download::step(
                    seq,
                    &mut d.state,
                    DownloadEvent::Fail { reason: err, stopped_pct: pct, expired_link: false },
                );
                dirty.persist = true;
            } else if t.finished {
                if matches!(d.state, DownloadState::Downloading { .. }) {
                    d.finished_at = Some(Utc::now());
                    let _ = download::step(
                        seq,
                        &mut d.state,
                        DownloadEvent::TransferComplete {
                            needs_checksum: false,
                            is_torrent: true,
                            seed_policy,
                        },
                    );
                    dirty.persist = true;
                }
                if matches!(d.state, DownloadState::Seeding { .. }) {
                    let ratio = if t.downloaded_bytes > 0 {
                        t.uploaded_bytes as f32 / t.downloaded_bytes as f32
                    } else {
                        0.0
                    };
                    let effects = download::step(
                        seq,
                        &mut d.state,
                        DownloadEvent::SeedProgress {
                            ratio,
                            policy: seed_policy,
                            downloaded: t.downloaded_bytes,
                            uploaded: t.uploaded_bytes,
                        },
                    );
                    if effects.into_iter().any(|e| e == DownloadEffect::StopSeeding) {
                        let _ = torrent_engine.pause(tid).await;
                        dirty.persist = true;
                    }
                }
            }
            dirty.ui = true;
        }
    }

    dirty
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn step_queue_schedulers(
    seq: &mut Seq,
    downloads: &mut [Download],
    settings: &Settings,
    queue_modes: &mut HashMap<QueueId, QueueMode>,
    paths: &AppPaths,
    client: &Client,
    global_limiter: &Arc<SpeedLimiter>,
    torrent_engine: &Arc<TorrentEngine>,
    active_http: &mut HashMap<DownloadId, ActiveHttp>,
    int_tx: &mpsc::UnboundedSender<InternalMsg>,
) -> TickDirty {
    let mut dirty = TickDirty { ui: false, persist: false };

    let local_now = Local::now();
    let now_clock = ClockTime::new(local_now.hour() as u8, local_now.minute() as u8);
    let queues = settings.queues.clone();

    for qcfg in queues {
        let active_ids: Vec<DownloadId> = downloads
            .iter()
            .filter(|d| d.queue_id == qcfg.id && d.is_active())
            .map(|d| d.id)
            .collect();
        let pending_ids: Vec<DownloadId> = downloads
            .iter()
            .filter(|d| d.queue_id == qcfg.id && matches!(d.state, DownloadState::Queued { .. }))
            .map(|d| d.id)
            .collect();
        let mode = queue_modes.entry(qcfg.id.clone()).or_insert(QueueMode::Idle);
        let effects = queue::step(
            mode,
            QueueEvent::Tick { now: now_clock, active_ids, pending_ids, config: qcfg.clone() },
        );
        for eff in effects {
            match eff {
                QueueEffect::StartDownload(id) => {
                    start_or_queue_now(
                        id,
                        seq,
                        downloads,
                        paths,
                        client,
                        global_limiter,
                        torrent_engine,
                        active_http,
                        int_tx,
                    )
                    .await;
                    dirty.persist = true;
                    dirty.ui = true;
                }
                QueueEffect::PauseDownload(id) => {
                    if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                        let _ = download::step(
                            seq,
                            &mut d.state,
                            DownloadEvent::Queue { starts_at: qcfg.start_time },
                        );
                        if let Some(act) = active_http.remove(&id) {
                            act.cancel.store(true, Ordering::Relaxed);
                        }
                        d.speed_bps = 0;
                        dirty.persist = true;
                        dirty.ui = true;
                    }
                }
                QueueEffect::RunDoneAction(action) => {
                    run_done_action(action, &settings.default_folder, paths);
                }
            }
        }
    }

    dirty
}
