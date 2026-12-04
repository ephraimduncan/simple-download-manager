//! Engine coordinator running on a background Tokio runtime, exposing a non-blocking `EngineHandle`
//! so the Rune UI thread never performs network or file I/O.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use haul_core::model::{
    ChecksumStatus, DoneAction, Download, DownloadId, DownloadSource, MAIN_QUEUE_ID,
    OVERNIGHT_QUEUE_ID, PIECE_MAP_BUCKETS, PersistedState, QueueId, SpeedHistory, TorrentMeta,
};
use haul_core::protocol::{BrowserKind, ExtensionSettingsMsg};
use haul_core::rules::{filename_from_url, host_from_url, resolve_destination};
use haul_core::state::download::{self, DownloadEffect, DownloadEvent, DownloadState};
use haul_core::state::queue::QueueMode;
use reqwest::Client;
use rune_core::machine::Seq;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::checksum;
use crate::commands::{EngineCommand, EngineEvent, EngineHandle};
use crate::http::downloader::part_path_for;
use crate::http::probe::{RequestHeaders, probe_url};
use crate::internal::handle_internal_msg;
use crate::ipc::{IpcCommand, spawn_ipc_server};
use crate::limiter::SpeedLimiter;
use crate::storage::{AppPaths, load_state, query_disk_info, save_state, unique_dest_path};
use crate::tick::{poll_torrents, step_queue_schedulers};
use crate::torrent::TorrentEngine;
use crate::transfer::{
    ActiveHttp, InternalMsg, headers_for, spawn_download_transfer, start_or_queue_now,
};

/// Spawns the background Tokio engine thread and returns a non-blocking handle for the UI.
pub fn start_engine(paths: AppPaths, wake: Arc<dyn Fn() + Send + Sync>) -> EngineHandle {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let events = Arc::new(Mutex::new(Vec::new()));
    let handle = EngineHandle { cmd_tx, events: events.clone() };

    std::thread::Builder::new()
        .name("haul-engine".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(4)
                .thread_name("haul-worker")
                .build()
                .expect("build tokio runtime");
            rt.block_on(run_engine_loop(paths, cmd_rx, events, wake));
        })
        .expect("spawn haul-engine thread");

    handle
}

async fn run_engine_loop(
    paths: AppPaths,
    mut cmd_rx: mpsc::UnboundedReceiver<EngineCommand>,
    events: Arc<Mutex<Vec<EngineEvent>>>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    let push_event = |ev: EngineEvent| {
        if let Ok(mut g) = events.lock() {
            g.push(ev);
        }
        wake();
    };

    let persisted = load_state(paths.state_file.clone()).await.unwrap_or_default();
    let mut settings = persisted.settings;
    let mut downloads = persisted.downloads;
    let mut disk = query_disk_info(paths.default_downloads_dir()).await;
    let mut speed_history = SpeedHistory::new(60);
    let mut paused_all = false;
    let mut seq = Seq::default();

    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(20))
        .pool_max_idle_per_host(16)
        .build()
        .expect("build reqwest client");

    let global_limiter = Arc::new(SpeedLimiter::new(settings.global_download_limit_bps));
    let torrent_engine = Arc::new(TorrentEngine::new(
        paths.default_downloads_dir(),
        paths.torrent_dir.clone(),
    ));
    let mut active_http: HashMap<DownloadId, ActiveHttp> = HashMap::new();
    let mut queue_modes: HashMap<QueueId, QueueMode> = HashMap::new();
    let mut connected_browsers: HashMap<BrowserKind, String> = HashMap::new();

    let (int_tx, mut int_rx) = mpsc::unbounded_channel::<InternalMsg>();
    let (ipc_tx, mut ipc_rx) = mpsc::unbounded_channel::<IpcCommand>();
    let _ipc_task = spawn_ipc_server(paths.ipc_socket.clone(), ipc_tx);

    // Emit initial loaded state.
    push_event(EngineEvent::StateLoaded {
        downloads: downloads.clone(),
        settings: settings.clone(),
        disk: disk.clone(),
    });

    // Resume downloads that were active before restart.
    let to_resume: Vec<DownloadId> = downloads
        .iter()
        .filter(|d| matches!(d.state, DownloadState::Downloading { .. }))
        .map(|d| d.id)
        .collect();
    for id in to_resume {
        spawn_download_transfer(
            id,
            &mut downloads,
            &paths,
            &client,
            &global_limiter,
            &torrent_engine,
            &mut active_http,
            &int_tx,
        )
        .await;
    }

    let mut tick_1s = tokio::time::interval(Duration::from_secs(1));
    let mut tick_disk = tokio::time::interval(Duration::from_secs(30));
    let mut dirty_persist = false;
    let mut dirty_ui = false;

    loop {
        tokio::select! {
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    EngineCommand::Shutdown => {
                        for (_, act) in active_http.drain() {
                            act.cancel.store(true, Ordering::Relaxed);
                        }
                        let snap = PersistedState { version: 1, settings: settings.clone(), downloads: downloads.clone() };
                        let _ = save_state(paths.state_file.clone(), snap).await;
                        break;
                    }
                    EngineCommand::ProbeUrl { attempt, url } => {
                        let c = client.clone();
                        let evs = events.clone();
                        let w = wake.clone();
                        tokio::spawn(async move {
                            let res = probe_url(&c, &url, &RequestHeaders::default())
                                .await
                                .map_err(|e| e.to_string());
                            if let Ok(mut g) = evs.lock() {
                                g.push(EngineEvent::ProbeFinished { attempt, result: res });
                            }
                            w();
                        });
                    }
                    EngineCommand::InspectTorrent { attempt, uri } => {
                        let te = torrent_engine.clone();
                        let evs = events.clone();
                        let w = wake.clone();
                        tokio::spawn(async move {
                            let res = te.inspect(&uri).await.map_err(|e| e.to_string());
                            if let Ok(mut g) = evs.lock() {
                                g.push(EngineEvent::TorrentInspected { attempt, result: res });
                            }
                            w();
                        });
                    }
                    EngineCommand::AddHttp(req) => {
                        let id = Uuid::new_v4();
                        let name = req.filename.clone().unwrap_or_else(|| filename_from_url(&req.url));
                        let host = host_from_url(&req.url);
                        let folder_abs = paths.resolve_folder(&req.folder);
                        let dest = unique_dest_path(&folder_abs, &name);
                        let queue_start = settings
                            .queue_by_id(&req.queue_id)
                            .and_then(|q| q.start_time);

                        let state = if req.start_paused {
                            DownloadState::Paused
                        } else if queue_start.is_some() {
                            DownloadState::Queued { starts_at: queue_start }
                        } else {
                            DownloadState::Queued { starts_at: None }
                        };

                        let dl = Download {
                            id,
                            name,
                            host,
                            source: DownloadSource::Http {
                                url: req.url,
                                referrer: req.referrer,
                                cookies: req.cookies,
                                user_agent: req.user_agent,
                                etag: None,
                                last_modified: None,
                                supports_ranges: true,
                            },
                            state,
                            category: req.category,
                            save_dir: req.folder,
                            file_path: dest.to_string_lossy().into_owned(),
                            queue_id: req.queue_id,
                            done_action: DoneAction::Notify,
                            total_bytes: None,
                            downloaded_bytes: 0,
                            speed_bps: 0,
                            max_connections: req.max_connections.clamp(1, 16),
                            speed_limit_bps: None,
                            segments: Vec::new(),
                            torrent: None,
                            added_at: Utc::now(),
                            added_from: req.added_from,
                            finished_at: None,
                            duration_secs: None,
                            avg_speed_bps: None,
                            page_count: None,
                            expected_sha256: req.expected_sha256.filter(|s| !s.trim().is_empty()),
                            checksum: ChecksumStatus::Unchecked,
                        };
                        downloads.insert(0, dl);
                        dirty_persist = true;
                        dirty_ui = true;
                        if !req.start_paused && !paused_all && queue_start.is_none() {
                            start_or_queue_now(
                                id,
                                &mut seq,
                                &mut downloads,
                                &paths,
                                &client,
                                &global_limiter,
                                &torrent_engine,
                                &mut active_http,
                                &int_tx,
                            )
                            .await;
                        }
                    }
                    EngineCommand::AddTorrent(req) => {
                        let id = Uuid::new_v4();
                        let selected_total: u64 = req.files.iter().filter(|f| f.selected).map(|f| f.size_bytes).sum();
                        let folder_abs = paths.resolve_folder(&req.folder);
                        let only_files: Vec<usize> = req.files.iter().filter(|f| f.selected).map(|f| f.index).collect();
                        let dl = Download {
                            id,
                            name: req.name.clone(),
                            host: req.source_label.clone(),
                            source: DownloadSource::Torrent {
                                uri: req.uri.clone(),
                                torrent_file_path: req.torrent_file_path.clone(),
                            },
                            state: if req.start_paused {
                                DownloadState::Paused
                            } else {
                                DownloadState::Downloading { active_conns: 1 }
                            },
                            category: req.category,
                            save_dir: req.folder.clone(),
                            file_path: folder_abs.join(&req.name).to_string_lossy().into_owned(),
                            queue_id: req.queue_id,
                            done_action: DoneAction::Notify,
                            total_bytes: (selected_total > 0).then_some(selected_total),
                            downloaded_bytes: 0,
                            speed_bps: 0,
                            max_connections: 1,
                            speed_limit_bps: None,
                            segments: Vec::new(),
                            torrent: Some(TorrentMeta {
                                info_hash: String::new(),
                                source_label: req.source_label,
                                root_folder: req.root_folder,
                                files: req.files,
                                total_pieces: 0,
                                piece_buckets: vec![0; PIECE_MAP_BUCKETS],
                                peers_connected: 0,
                                peers_total: 0,
                                upload_speed_bps: 0,
                                uploaded_bytes: 0,
                                play_early: req.play_early,
                                seed_policy: req.seed_policy,
                            }),
                            added_at: Utc::now(),
                            added_from: "Torrent".into(),
                            finished_at: None,
                            duration_secs: None,
                            avg_speed_bps: None,
                            page_count: None,
                            expected_sha256: None,
                            checksum: ChecksumStatus::Unchecked,
                        };
                        downloads.insert(0, dl);
                        let uri_input = req.torrent_file_path.as_deref().unwrap_or(&req.uri);
                        let only_opt = (!only_files.is_empty()).then_some(only_files);
                        if let Ok(info_hash) = torrent_engine
                            .start_torrent(
                                id,
                                uri_input,
                                folder_abs,
                                only_opt,
                                req.start_paused,
                                req.play_early,
                                settings.global_download_limit_bps,
                                settings.global_upload_limit_bps,
                            )
                            .await
                            && let Some(d) = downloads.iter_mut().find(|d| d.id == id)
                            && let Some(ref mut tm) = d.torrent
                        {
                            tm.info_hash = info_hash;
                        }
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::Pause(id) => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            let is_t = d.source.is_torrent();
                            let effects = download::step(&mut seq, &mut d.state, DownloadEvent::Pause);
                            for eff in effects {
                                match eff {
                                    DownloadEffect::StopTransfer | DownloadEffect::StopSeeding => {
                                        if let Some(act) = active_http.remove(&id) {
                                            act.cancel.store(true, Ordering::Relaxed);
                                        }
                                        if is_t {
                                            let _ = torrent_engine.pause(id).await;
                                        }
                                    }
                                    DownloadEffect::Persist => dirty_persist = true,
                                    _ => {}
                                }
                            }
                            d.speed_bps = 0;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::Resume(id) => {
                        paused_all = false;
                        start_or_queue_now(
                            id,
                            &mut seq,
                            &mut downloads,
                            &paths,
                            &client,
                            &global_limiter,
                            &torrent_engine,
                            &mut active_http,
                            &int_tx,
                        )
                        .await;
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::Cancel(id) => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            let is_t = d.source.is_torrent();
                            let _ = download::step(&mut seq, &mut d.state, DownloadEvent::Cancel);
                            if let Some(act) = active_http.remove(&id) {
                                act.cancel.store(true, Ordering::Relaxed);
                            }
                            if is_t {
                                let _ = torrent_engine.remove(id, false).await;
                            }
                            d.speed_bps = 0;
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::Remove { id, delete_file } => {
                        if let Some(act) = active_http.remove(&id) {
                            act.cancel.store(true, Ordering::Relaxed);
                        }
                        if let Some(pos) = downloads.iter().position(|d| d.id == id) {
                            let removed = downloads.remove(pos);
                            if removed.source.is_torrent() {
                                let _ = torrent_engine.remove(id, delete_file).await;
                            } else if delete_file {
                                let p = PathBuf::from(&removed.file_path);
                                let part = part_path_for(&p);
                                let _ = tokio::fs::remove_file(p).await;
                                let _ = tokio::fs::remove_file(part).await;
                            }
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::RefreshLink { id, new_url } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            let previous_url = d.source.primary_uri().to_owned();
                            let effects = download::step(&mut seq, &mut d.state, DownloadEvent::BeginLinkRefresh {
                                new_url: new_url.clone(),
                                previous_url,
                            });
                            for eff in effects {
                                match eff {
                                    DownloadEffect::StopTransfer => {
                                        if let Some(act) = active_http.remove(&id) {
                                            act.cancel.store(true, Ordering::Relaxed);
                                        }
                                    }
                                    DownloadEffect::VerifyRefreshedLink { attempt, new_url } => {
                                        let c = client.clone();
                                        let itx = int_tx.clone();
                                        let headers = headers_for(&d.source);
                                        tokio::spawn(async move {
                                            let res = probe_url(&c, &new_url, &headers)
                                                .await
                                                .map_err(|e| e.to_string());
                                            let _ = itx.send(InternalMsg::RefreshProbed {
                                                id,
                                                attempt,
                                                new_url,
                                                result: res,
                                            });
                                        });
                                    }
                                    DownloadEffect::Persist => dirty_persist = true,
                                    _ => {}
                                }
                            }
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::VerifySha256 { id, expected } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            if let Some(exp) = expected {
                                d.expected_sha256 = Some(exp);
                            }
                            d.checksum = ChecksumStatus::Computing;
                            let path = PathBuf::from(&d.file_path);
                            let exp = d.expected_sha256.clone();
                            let attempt = seq.next();
                            let itx = int_tx.clone();
                            tokio::spawn(async move {
                                let status = checksum::verify_file(path, exp).await;
                                let _ = itx.send(InternalMsg::Sha256Done { id, attempt, status });
                            });
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::PauseAll => {
                        paused_all = true;
                        for d in &mut downloads {
                            if d.is_active() || matches!(d.state, DownloadState::Seeding { .. }) {
                                let _ = download::step(&mut seq, &mut d.state, DownloadEvent::Pause);
                                d.speed_bps = 0;
                                if let Some(act) = active_http.remove(&d.id) {
                                    act.cancel.store(true, Ordering::Relaxed);
                                }
                                if d.source.is_torrent() {
                                    let _ = torrent_engine.pause(d.id).await;
                                }
                            }
                        }
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::ResumeAll => {
                        paused_all = false;
                        let ids: Vec<DownloadId> = downloads
                            .iter()
                            .filter(|d| matches!(d.state, DownloadState::Paused))
                            .map(|d| d.id)
                            .collect();
                        for id in ids {
                            start_or_queue_now(
                                id,
                                &mut seq,
                                &mut downloads,
                                &paths,
                                &client,
                                &global_limiter,
                                &torrent_engine,
                                &mut active_http,
                                &int_tx,
                            )
                            .await;
                        }
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::UpdateDownloadCategory { id, category, folder } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            d.category = category;
                            d.save_dir = folder;
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::UpdateDownloadQueue { id, queue_id } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            d.queue_id = queue_id;
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::UpdateDownloadDoneAction { id, action } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            d.done_action = action;
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::UpdateDownloadSpeedLimit { id, limit_bps } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id) {
                            d.speed_limit_bps = limit_bps;
                            if let Some(act) = active_http.get(&id) {
                                act.local_limiter.set_limit(limit_bps);
                            }
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::ToggleTorrentFile { id, file_index } => {
                        let mut selected_set = None;
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id)
                            && let Some(ref mut tm) = d.torrent
                        {
                            if let Some(f) = tm.files.iter_mut().find(|f| f.index == file_index) {
                                f.selected = !f.selected;
                            }
                            let set: HashSet<usize> = tm.files.iter().filter(|f| f.selected).map(|f| f.index).collect();
                            d.total_bytes = Some(tm.selected_bytes());
                            selected_set = Some(set);
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                        if let Some(set) = selected_set {
                            let _ = torrent_engine.update_only_files(id, set).await;
                        }
                    }
                    EngineCommand::SetTorrentPlayEarly { id, enabled } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id)
                            && let Some(ref mut tm) = d.torrent
                        {
                            tm.play_early = enabled;
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                        torrent_engine.set_play_early(id, enabled).await;
                    }
                    EngineCommand::SetTorrentSeedPolicy { id, policy } => {
                        if let Some(d) = downloads.iter_mut().find(|d| d.id == id)
                            && let Some(ref mut tm) = d.torrent
                        {
                            tm.seed_policy = policy;
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                    EngineCommand::UpdateSettings(next) => {
                        global_limiter.set_limit(next.global_download_limit_bps);
                        torrent_engine
                            .set_global_limits(next.global_download_limit_bps, next.global_upload_limit_bps)
                            .await;
                        settings = next;
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::AddSiteRule(rule) => {
                        settings.site_rules.push(rule);
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::RemoveSiteRule(rule_id) => {
                        settings.site_rules.retain(|r| r.id != rule_id);
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::AddQueue(q) => {
                        settings.queues.push(q);
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    EngineCommand::RemoveQueue(qid) => {
                        if qid != MAIN_QUEUE_ID && qid != OVERNIGHT_QUEUE_ID {
                            settings.queues.retain(|q| q.id != qid);
                            dirty_persist = true;
                            dirty_ui = true;
                        }
                    }
                }
            }

            Some(msg) = int_rx.recv() => {
                let d = handle_internal_msg(
                    msg,
                    &mut seq,
                    &mut downloads,
                    &mut disk,
                    &paths,
                    &client,
                    &global_limiter,
                    &torrent_engine,
                    &mut active_http,
                    &int_tx,
                    &push_event,
                )
                .await;
                dirty_ui |= d.ui;
                dirty_persist |= d.persist;
            }

            Some(ipc) = ipc_rx.recv() => {
                match ipc {
                    IpcCommand::HandshakeConnected { browser, extension_version } => {
                        connected_browsers.insert(browser, extension_version);
                        dirty_ui = true;
                    }
                    IpcCommand::GetExtensionSettings { reply } => {
                        let _ = reply.send(ExtensionSettingsMsg {
                            catch_downloads: settings.catch_browser_downloads,
                            min_file_size_bytes: settings.browser_min_file_size_bytes,
                            show_video_button: settings.browser_show_video_button,
                            ignored_hosts: Vec::new(),
                        });
                    }
                    IpcCommand::AddDownloads { items, reply, .. } => {
                        let mut queued_ids = Vec::new();
                        for item in items {
                            let fname = item.filename.clone().unwrap_or_else(|| filename_from_url(&item.url));
                            let resolved = resolve_destination(&item.url, &fname, &settings);
                            let id = Uuid::new_v4();
                            queued_ids.push(id.to_string());
                            let folder_abs = paths.resolve_folder(&resolved.folder);
                            let dest = unique_dest_path(&folder_abs, &fname);
                            let dl = Download {
                                id,
                                name: fname,
                                host: host_from_url(&item.url),
                                source: DownloadSource::Http {
                                    url: item.url,
                                    referrer: item.referrer,
                                    cookies: item.cookies,
                                    user_agent: item.user_agent,
                                    etag: None,
                                    last_modified: None,
                                    supports_ranges: true,
                                },
                                state: DownloadState::Queued { starts_at: None },
                                category: resolved.category,
                                save_dir: resolved.folder,
                                file_path: dest.to_string_lossy().into_owned(),
                                queue_id: MAIN_QUEUE_ID.into(),
                                done_action: DoneAction::Notify,
                                total_bytes: item.size_bytes,
                                downloaded_bytes: 0,
                                speed_bps: 0,
                                max_connections: settings.default_connections,
                                speed_limit_bps: None,
                                segments: Vec::new(),
                                torrent: None,
                                added_at: Utc::now(),
                                added_from: item.source_browser.unwrap_or_else(|| "Browser".into()),
                                finished_at: None,
                                duration_secs: None,
                                avg_speed_bps: None,
                                page_count: None,
                                expected_sha256: None,
                                checksum: ChecksumStatus::Unchecked,
                            };
                            downloads.insert(0, dl);
                            if !paused_all {
                                start_or_queue_now(
                                    id,
                                    &mut seq,
                                    &mut downloads,
                                    &paths,
                                    &client,
                                    &global_limiter,
                                    &torrent_engine,
                                    &mut active_http,
                                    &int_tx,
                                )
                                .await;
                            }
                        }
                        let _ = reply.send(queued_ids);
                        dirty_persist = true;
                        dirty_ui = true;
                    }
                    IpcCommand::GetStatus { reply } => {
                        let active = downloads.iter().filter(|d| d.is_active()).count();
                        let speed: u64 = downloads.iter().map(|d| d.speed_bps).sum();
                        let _ = reply.send((active, speed, paused_all));
                    }
                    IpcCommand::OpenApp { open_settings } => {
                        push_event(EngineEvent::OpenAppRequested { open_settings });
                    }
                }
            }

            _ = tick_1s.tick() => {
                // 1. Poll active librqbit torrents for live progress, piece bitfield, and seed ratio enforcement.
                let t_dirty = poll_torrents(&mut seq, &mut downloads, &torrent_engine).await;
                dirty_ui |= t_dirty.ui;
                dirty_persist |= t_dirty.persist;

                // 2. Step each queue scheduler state machine.
                if !paused_all {
                    let q_dirty = step_queue_schedulers(
                        &mut seq,
                        &mut downloads,
                        &settings,
                        &mut queue_modes,
                        &paths,
                        &client,
                        &global_limiter,
                        &torrent_engine,
                        &mut active_http,
                        &int_tx,
                    )
                    .await;
                    dirty_ui |= q_dirty.ui;
                    dirty_persist |= q_dirty.persist;
                }

                // 3. Record live aggregate speed sample & emit UI snapshot if active or dirty.
                let total_speed_bps: u64 = downloads.iter().filter(|d| d.is_active()).map(|d| d.speed_bps).sum();
                let any_active = downloads.iter().any(|d| d.is_active());
                if any_active || total_speed_bps > 0 || dirty_ui {
                    speed_history.push(total_speed_bps);
                    push_event(EngineEvent::Snapshot {
                        downloads: downloads.clone(),
                        settings: settings.clone(),
                        speed_history: speed_history.samples().to_vec(),
                        total_speed_bps,
                        paused_all,
                        disk: disk.clone(),
                        connected_browsers: connected_browsers
                            .iter()
                            .map(|(&k, v)| (k, v.clone()))
                            .collect(),
                    });
                    dirty_ui = false;
                }

                if dirty_persist {
                    dirty_persist = false;
                    let snap = PersistedState {
                        version: 1,
                        settings: settings.clone(),
                        downloads: downloads.clone(),
                    };
                    let p = paths.state_file.clone();
                    tokio::spawn(async move {
                        let _ = save_state(p, snap).await;
                    });
                }
            }

            _ = tick_disk.tick() => {
                let p = paths.default_downloads_dir();
                let itx = int_tx.clone();
                tokio::spawn(async move {
                    let info = query_disk_info(p).await;
                    let _ = itx.send(InternalMsg::DiskUpdated(info));
                });
            }
        }

        if dirty_ui {
            let total_speed_bps: u64 = downloads.iter().filter(|d| d.is_active()).map(|d| d.speed_bps).sum();
            push_event(EngineEvent::Snapshot {
                downloads: downloads.clone(),
                settings: settings.clone(),
                speed_history: speed_history.samples().to_vec(),
                total_speed_bps,
                paused_all,
                disk: disk.clone(),
                connected_browsers: connected_browsers.iter().map(|(&k, v)| (k, v.clone())).collect(),
            });
            dirty_ui = false;
        }
    }
}
