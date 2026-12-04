//! Handles asynchronous internal engine completion messages (HTTP progress/finish, link refresh
//! verification, SHA-256 verification, and background disk-space refreshes).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use haul_core::model::{ChecksumStatus, DiskInfo, Download, DownloadId, DownloadSource, SeedRatioPolicy};
use haul_core::rules::host_from_url;
use haul_core::state::download::{self, DownloadEffect, DownloadEvent, DownloadState};
use reqwest::Client;
use rune_core::machine::Seq;
use tokio::sync::mpsc;

use crate::checksum;
use crate::commands::EngineEvent;
use crate::http::downloader::HttpOutcome;
use crate::limiter::SpeedLimiter;
use crate::storage::AppPaths;
use crate::tick::TickDirty;
use crate::torrent::TorrentEngine;
use crate::transfer::{ActiveHttp, InternalMsg, run_done_action, spawn_download_transfer};

#[allow(clippy::too_many_arguments)]
pub(crate) async fn handle_internal_msg(
    msg: InternalMsg,
    seq: &mut Seq,
    downloads: &mut [Download],
    disk: &mut DiskInfo,
    paths: &AppPaths,
    client: &Client,
    global_limiter: &Arc<SpeedLimiter>,
    torrent_engine: &Arc<TorrentEngine>,
    active_http: &mut HashMap<DownloadId, ActiveHttp>,
    int_tx: &mpsc::UnboundedSender<InternalMsg>,
    push_event: &impl Fn(EngineEvent),
) -> TickDirty {
    let mut dirty = TickDirty { ui: false, persist: false };

    match msg {
        InternalMsg::HttpProgress { id, progress } => {
            if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                d.downloaded_bytes = progress.downloaded_bytes;
                if progress.total_bytes.is_some() {
                    d.total_bytes = progress.total_bytes;
                }
                d.speed_bps = progress.speed_bps;
                d.segments = progress.segments;
                let _ = download::step(
                    seq,
                    &mut d.state,
                    DownloadEvent::ConnectionsChanged { active_conns: progress.active_conns },
                );
                dirty.ui = true;
            }
        }
        InternalMsg::HttpFinished { id, outcome } => {
            let elapsed_secs = active_http
                .remove(&id)
                .map(|a| a.started_at.elapsed().as_secs().max(1))
                .unwrap_or(1);
            if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                d.speed_bps = 0;
                match outcome {
                    HttpOutcome::Finished { final_path, total_bytes, segments } => {
                        d.file_path = final_path.to_string_lossy().into_owned();
                        d.total_bytes = Some(total_bytes);
                        d.downloaded_bytes = total_bytes;
                        d.segments = segments;
                        d.finished_at = Some(Utc::now());
                        d.duration_secs = Some(elapsed_secs);
                        d.avg_speed_bps = Some(total_bytes / elapsed_secs.max(1));
                        let needs_checksum = d.expected_sha256.is_some();
                        let effects = download::step(
                            seq,
                            &mut d.state,
                            DownloadEvent::TransferComplete {
                                needs_checksum,
                                is_torrent: false,
                                seed_policy: SeedRatioPolicy::Immediate,
                            },
                        );
                        for eff in effects {
                            match eff {
                                DownloadEffect::RunSha256 { attempt } => {
                                    d.checksum = ChecksumStatus::Computing;
                                    let p = PathBuf::from(&d.file_path);
                                    let exp = d.expected_sha256.clone();
                                    let itx = int_tx.clone();
                                    tokio::spawn(async move {
                                        let status = checksum::verify_file(p, exp).await;
                                        let _ = itx.send(InternalMsg::Sha256Done { id, attempt, status });
                                    });
                                }
                                DownloadEffect::NotifyCompleted => {
                                    push_event(EngineEvent::DownloadCompleted {
                                        id: d.id,
                                        name: d.name.clone(),
                                        file_path: d.file_path.clone(),
                                        done_action: d.done_action,
                                    });
                                }
                                DownloadEffect::RunDoneAction => {
                                    run_done_action(d.done_action, &d.save_dir, paths);
                                }
                                DownloadEffect::Persist => dirty.persist = true,
                                _ => {}
                            }
                        }
                    }
                    HttpOutcome::Paused { downloaded_bytes, segments } => {
                        d.downloaded_bytes = downloaded_bytes;
                        d.segments = segments;
                        if !matches!(d.state, DownloadState::Paused | DownloadState::Cancelled) {
                            let _ = download::step(seq, &mut d.state, DownloadEvent::Pause);
                        }
                        dirty.persist = true;
                    }
                    HttpOutcome::Failed { reason, expired_link, downloaded_bytes, segments } => {
                        d.downloaded_bytes = downloaded_bytes;
                        d.segments = segments;
                        let stopped_pct = d.progress_pct();
                        let _ = download::step(
                            seq,
                            &mut d.state,
                            DownloadEvent::Fail { reason, stopped_pct, expired_link },
                        );
                        dirty.persist = true;
                    }
                }
                dirty.ui = true;
            }
        }
        InternalMsg::RefreshProbed { id, attempt, new_url, result } => {
            let mut should_start = false;
            if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                match result {
                    Ok(probe) => {
                        // Verify size matches if both known; preserve all existing segments and `.haulpart` bytes.
                        let size_ok = match (d.total_bytes, probe.total_bytes) {
                            (Some(old), Some(new)) if old > 0 && new > 0 => old == new,
                            _ => true,
                        };
                        if size_ok {
                            if let DownloadSource::Http {
                                ref mut url,
                                ref mut supports_ranges,
                                ref mut etag,
                                ref mut last_modified,
                                ..
                            } = d.source
                            {
                                *url = probe.final_url.clone();
                                *supports_ranges = probe.supports_ranges;
                                *etag = probe.etag;
                                *last_modified = probe.last_modified;
                            }
                            d.host = host_from_url(&new_url);
                            if d.total_bytes.is_none() {
                                d.total_bytes = probe.total_bytes;
                            }
                            let effects = download::step(
                                seq,
                                &mut d.state,
                                DownloadEvent::LinkRefreshFinished {
                                    attempt,
                                    ok: true,
                                    reason: None,
                                },
                            );
                            should_start = effects.into_iter().any(|e| e == DownloadEffect::StartTransfer);
                        } else {
                            let _ = download::step(
                                seq,
                                &mut d.state,
                                DownloadEvent::LinkRefreshFinished {
                                    attempt,
                                    ok: false,
                                    reason: Some(
                                        "New link file size does not match existing partial download".into(),
                                    ),
                                },
                            );
                        }
                    }
                    Err(err) => {
                        let _ = download::step(
                            seq,
                            &mut d.state,
                            DownloadEvent::LinkRefreshFinished {
                                attempt,
                                ok: false,
                                reason: Some(err),
                            },
                        );
                    }
                }
                dirty.persist = true;
                dirty.ui = true;
            }
            if should_start {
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
        }
        InternalMsg::Sha256Done { id, attempt, status } => {
            if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                let matched = !matches!(status, ChecksumStatus::Mismatch { .. } | ChecksumStatus::Error { .. });
                let err_msg = match &status {
                    ChecksumStatus::Mismatch { .. } => Some("SHA-256 mismatch".into()),
                    ChecksumStatus::Error { message } => Some(message.clone()),
                    _ => None,
                };
                d.checksum = status;
                if matches!(d.state, DownloadState::Verifying { .. }) {
                    let effects = download::step(
                        seq,
                        &mut d.state,
                        DownloadEvent::ChecksumFinished { attempt, matched, reason: err_msg },
                    );
                    for eff in effects {
                        if eff == DownloadEffect::NotifyCompleted {
                            push_event(EngineEvent::DownloadCompleted {
                                id: d.id,
                                name: d.name.clone(),
                                file_path: d.file_path.clone(),
                                done_action: d.done_action,
                            });
                        } else if eff == DownloadEffect::RunDoneAction {
                            run_done_action(d.done_action, &d.save_dir, paths);
                        }
                    }
                }
                dirty.persist = true;
                dirty.ui = true;
            }
        }
        InternalMsg::DiskUpdated(info) => {
            *disk = info;
            dirty.ui = true;
        }
    }

    dirty
}
