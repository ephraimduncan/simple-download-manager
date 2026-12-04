//! IDM-style multi-connection HTTP/HTTPS downloader with dynamic half-range work stealing.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use futures::StreamExt;
use haul_core::Segment;
use haul_core::state::connection::{
    self, ConnEffect, ConnEvent, ConnState, MIN_SPLIT_BYTES, initial_segments, steal_largest_range,
};
use reqwest::Client;
use reqwest::header::RANGE;
use rune_core::machine::Seq;
use tokio::sync::mpsc;

use crate::http::probe::{RequestHeaders, apply_headers};
use crate::limiter::SpeedLimiter;

#[derive(Clone, Debug)]
pub struct HttpJobConfig {
    pub url: String,
    pub dest_path: PathBuf,
    pub total_bytes: Option<u64>,
    pub supports_ranges: bool,
    pub max_connections: u8,
    pub min_split_bytes: u64,
    pub existing_segments: Vec<Segment>,
    pub headers: RequestHeaders,
}

#[derive(Clone, Debug)]
pub struct HttpProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub active_conns: u8,
    pub segments: Vec<Segment>,
}

#[derive(Clone, Debug)]
pub enum HttpOutcome {
    Finished { final_path: PathBuf, total_bytes: u64, segments: Vec<Segment> },
    Paused { downloaded_bytes: u64, segments: Vec<Segment> },
    Failed { reason: String, expired_link: bool, downloaded_bytes: u64, segments: Vec<Segment> },
}

struct LiveSegment {
    id: u8,
    start: u64,
    current: Arc<AtomicU64>,
    end: Arc<AtomicU64>,
    assigned: bool,
}

impl LiveSegment {
    fn from_segment(s: &Segment) -> Self {
        Self {
            id: s.id,
            start: s.start,
            current: Arc::new(AtomicU64::new(s.current)),
            end: Arc::new(AtomicU64::new(s.end)),
            assigned: false,
        }
    }

    fn snapshot(&self) -> Segment {
        Segment {
            id: self.id,
            start: self.start,
            current: self.current.load(Ordering::Acquire),
            end: self.end.load(Ordering::Acquire),
        }
    }
}

struct SegmentPool {
    items: Vec<LiveSegment>,
    min_split: u64,
    fatal_error: Option<(String, bool)>,
}

impl SegmentPool {
    fn snapshot(&self) -> Vec<Segment> {
        self.items.iter().map(LiveSegment::snapshot).collect()
    }

    fn downloaded_bytes(&self) -> u64 {
        self.items.iter().map(|s| s.snapshot().downloaded()).sum()
    }

    fn all_done(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|s| s.snapshot().is_done())
    }

    /// Claims an unassigned incomplete segment, or steals the upper half of the largest remaining
    /// active segment (IDM dynamic segmentation).
    fn claim_or_steal(&mut self) -> Option<(u8, Arc<AtomicU64>, Arc<AtomicU64>)> {
        if self.fatal_error.is_some() {
            return None;
        }
        // 1. First claim any unassigned incomplete segment.
        for item in &mut self.items {
            if !item.assigned && !item.snapshot().is_done() {
                item.assigned = true;
                return Some((item.id, item.current.clone(), item.end.clone()));
            }
        }

        // 2. Steal half of the largest remaining range from another segment.
        let mut snaps = self.snapshot();
        let (donor_idx, stolen) = steal_largest_range(&mut snaps, self.min_split)?;
        self.items[donor_idx].end.store(snaps[donor_idx].end, Ordering::Release);

        let mut live = LiveSegment::from_segment(&stolen);
        live.assigned = true;
        let ret = (live.id, live.current.clone(), live.end.clone());
        self.items.insert(donor_idx + 1, live);
        Some(ret)
    }

    fn release(&mut self, segment_id: u8) {
        if let Some(item) = self.items.iter_mut().find(|s| s.id == segment_id) {
            item.assigned = false;
        }
    }

    fn record_fatal(&mut self, reason: String, expired_link: bool) {
        if self.fatal_error.is_none() {
            self.fatal_error = Some((reason, expired_link));
        }
    }
}

pub fn part_path_for(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".haulpart");
    dest.with_file_name(name)
}

/// Runs a segmented (or single-stream fallback) HTTP download until completion, pause, or failure.
pub async fn run_http_download(
    client: Client,
    cfg: HttpJobConfig,
    cancel: Arc<AtomicBool>,
    global_limiter: Arc<SpeedLimiter>,
    local_limiter: Arc<SpeedLimiter>,
    progress_tx: mpsc::UnboundedSender<HttpProgress>,
) -> HttpOutcome {
    let part_path = part_path_for(&cfg.dest_path);
    if let Some(parent) = part_path.parent()
        && let Err(err) = tokio::fs::create_dir_all(parent).await
    {
        return HttpOutcome::Failed {
            reason: format!("Create folder failed: {err}"),
            expired_link: false,
            downloaded_bytes: 0,
            segments: cfg.existing_segments,
        };
    }

    if !cfg.supports_ranges || cfg.total_bytes.is_none_or(|n| n == 0) {
        return run_single_stream(
            client,
            cfg,
            part_path,
            cancel,
            global_limiter,
            local_limiter,
            progress_tx,
        )
        .await;
    }

    let total_bytes = cfg.total_bytes.unwrap_or(0);
    let min_split = cfg.min_split_bytes.max(1024);

    let file = match open_part_file_preallocated(part_path.clone(), total_bytes).await {
        Ok(f) => Arc::new(f),
        Err(err) => {
            return HttpOutcome::Failed {
                reason: format!("Open part file failed: {err}"),
                expired_link: false,
                downloaded_bytes: 0,
                segments: cfg.existing_segments,
            };
        }
    };

    let initial = if !cfg.existing_segments.is_empty()
        && cfg.existing_segments.last().is_some_and(|s| s.end == total_bytes)
    {
        cfg.existing_segments.clone()
    } else {
        initial_segments(total_bytes, cfg.max_connections.clamp(1, 16), min_split)
    };

    let pool = Arc::new(Mutex::new(SegmentPool {
        items: initial.iter().map(LiveSegment::from_segment).collect(),
        min_split,
        fatal_error: None,
    }));

    let worker_count = cfg.max_connections.clamp(1, 16) as usize;
    let live_workers = Arc::new(AtomicUsize::new(worker_count));
    let active_conns = Arc::new(AtomicUsize::new(0));
    let bytes_this_window = Arc::new(AtomicU64::new(0));

    // Periodic progress emitter (200ms cadence).
    let prog_cancel = Arc::new(AtomicBool::new(false));
    let prog_handle = {
        let pool = pool.clone();
        let active_conns = active_conns.clone();
        let bytes_window = bytes_this_window.clone();
        let stop = prog_cancel.clone();
        let tx = progress_tx.clone();
        tokio::spawn(async move {
            let mut last = Instant::now();
            let mut ema_bps: f64 = 0.0;
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let dt = last.elapsed().as_secs_f64().max(0.05);
                last = Instant::now();
                let delta = bytes_window.swap(0, Ordering::Relaxed);
                let inst_bps = delta as f64 / dt;
                ema_bps = if ema_bps == 0.0 { inst_bps } else { ema_bps * 0.65 + inst_bps * 0.35 };
                let (downloaded_bytes, segments) = {
                    let g = pool.lock().unwrap_or_else(|e| e.into_inner());
                    (g.downloaded_bytes(), g.snapshot())
                };
                let _ = tx.send(HttpProgress {
                    downloaded_bytes,
                    total_bytes: Some(total_bytes),
                    speed_bps: ema_bps.round() as u64,
                    active_conns: active_conns.load(Ordering::Relaxed) as u8,
                    segments,
                });
            }
        })
    };

    let mut handles = Vec::with_capacity(worker_count);
    for worker_idx in 0..worker_count {
        let client = client.clone();
        let url = cfg.url.clone();
        let headers = cfg.headers.clone();
        let file = file.clone();
        let pool = pool.clone();
        let cancel = cancel.clone();
        let global_limiter = global_limiter.clone();
        let local_limiter = local_limiter.clone();
        let active_conns = active_conns.clone();
        let live_workers = live_workers.clone();
        let bytes_window = bytes_this_window.clone();

        handles.push(tokio::spawn(async move {
            if worker_idx > 0 {
                tokio::time::sleep(Duration::from_millis(worker_idx as u64 * 40)).await;
            }
            run_range_worker(
                client,
                url,
                headers,
                file,
                pool,
                cancel,
                global_limiter,
                local_limiter,
                active_conns,
                live_workers,
                bytes_window,
            )
            .await;
        }));
    }

    for h in handles {
        let _ = h.await;
    }
    prog_cancel.store(true, Ordering::Relaxed);
    let _ = prog_handle.await;

    let (all_done, downloaded_bytes, segments, fatal) = {
        let g = pool.lock().unwrap_or_else(|e| e.into_inner());
        (g.all_done(), g.downloaded_bytes(), g.snapshot(), g.fatal_error.clone())
    };

    let _ = progress_tx.send(HttpProgress {
        downloaded_bytes,
        total_bytes: Some(total_bytes),
        speed_bps: 0,
        active_conns: 0,
        segments: segments.clone(),
    });

    if let Some((reason, expired_link)) = fatal {
        return HttpOutcome::Failed { reason, expired_link, downloaded_bytes, segments };
    }

    if cancel.load(Ordering::Relaxed) && !all_done {
        return HttpOutcome::Paused { downloaded_bytes, segments };
    }

    if !all_done {
        return HttpOutcome::Failed {
            reason: "Download stopped before all ranges completed".into(),
            expired_link: false,
            downloaded_bytes,
            segments,
        };
    }

    let final_path = cfg.dest_path.clone();
    let sync_res = tokio::task::spawn_blocking(move || -> Result<()> {
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part_path, &final_path)?;
        Ok(())
    })
    .await;

    match sync_res {
        Ok(Ok(())) => HttpOutcome::Finished {
            final_path: cfg.dest_path,
            total_bytes,
            segments,
        },
        Ok(Err(err)) => HttpOutcome::Failed {
            reason: format!("Finalize file failed: {err}"),
            expired_link: false,
            downloaded_bytes,
            segments,
        },
        Err(err) => HttpOutcome::Failed {
            reason: format!("Finalize task panicked: {err}"),
            expired_link: false,
            downloaded_bytes,
            segments,
        },
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_range_worker(
    client: Client,
    url: String,
    headers: RequestHeaders,
    file: Arc<File>,
    pool: Arc<Mutex<SegmentPool>>,
    cancel: Arc<AtomicBool>,
    global_limiter: Arc<SpeedLimiter>,
    local_limiter: Arc<SpeedLimiter>,
    active_conns: Arc<AtomicUsize>,
    live_workers: Arc<AtomicUsize>,
    bytes_window: Arc<AtomicU64>,
) {
    let mut seq = Seq::default();
    let mut conn_state = ConnState::Idle;
    let started = Instant::now();
    let mut counted_connected = false;
    let mut retired = false;

    'worker: loop {
        if cancel.load(Ordering::Relaxed) || retired {
            connection::step(&mut seq, &mut conn_state, ConnEvent::Abort);
            break;
        }

        let claimed = {
            let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
            g.claim_or_steal()
        };
        let Some((seg_id, cur_atom, end_atom)) = claimed else {
            break;
        };

        let start_pos = cur_atom.load(Ordering::Acquire);
        let initial_end = end_atom.load(Ordering::Acquire);
        let effects = connection::step(&mut seq, &mut conn_state, ConnEvent::Assign {
            segment_id: seg_id,
            start: start_pos,
            end: initial_end,
        });

        let mut pending: Vec<ConnEffect> = effects.into_iter().collect();
        while let Some(eff) = pending.pop() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            match eff {
                ConnEffect::OpenRange { attempt, start, end, .. } => {
                    if start >= end {
                        let next = connection::step(&mut seq, &mut conn_state, ConnEvent::Eof { attempt });
                        pending.extend(next);
                        continue;
                    }
                    let range_hdr = format!("bytes={start}-{}", end.saturating_sub(1));
                    let req = apply_headers(client.get(&url).header(RANGE, range_hdr), &headers);
                    let resp_res =
                        tokio::time::timeout(Duration::from_secs(15), req.send()).await;
                    match resp_res {
                        Ok(Ok(resp)) => {
                            let status = resp.status();
                            if !status.is_success() {
                                if counted_connected {
                                    active_conns.fetch_sub(1, Ordering::Relaxed);
                                    counted_connected = false;
                                }
                                let code = status.as_u16();
                                // Adaptively scale down concurrency on explicit server rate-limits
                                // when other workers are still alive.
                                if matches!(code, 429 | 503) && try_retire_worker(&live_workers) {
                                    retired = true;
                                    break;
                                }
                                let next = connection::step(
                                    &mut seq,
                                    &mut conn_state,
                                    ConnEvent::TransportError {
                                        attempt,
                                        now: started.elapsed().as_secs_f64(),
                                        reason: format!("HTTP {code}"),
                                        status_code: Some(code),
                                    },
                                );
                                pending.extend(next);
                                continue;
                            }

                            if !counted_connected {
                                active_conns.fetch_add(1, Ordering::Relaxed);
                                counted_connected = true;
                            }
                            connection::step(&mut seq, &mut conn_state, ConnEvent::Connected { attempt });
                            let mut stream = resp.bytes_stream();
                            let mut cursor = start;

                            loop {
                                let next_chunk = tokio::time::timeout(
                                    Duration::from_secs(15),
                                    stream.next(),
                                )
                                .await;
                                let item = match next_chunk {
                                    Ok(Some(item)) => item,
                                    Ok(None) => break,
                                    Err(_) => {
                                        if counted_connected {
                                            active_conns.fetch_sub(1, Ordering::Relaxed);
                                            counted_connected = false;
                                        }
                                        let next = connection::step(
                                            &mut seq,
                                            &mut conn_state,
                                            ConnEvent::TransportError {
                                                attempt,
                                                now: started.elapsed().as_secs_f64(),
                                                reason: "Connection stalled (read timeout)".into(),
                                                status_code: None,
                                            },
                                        );
                                        pending.extend(next);
                                        break;
                                    }
                                };
                                if cancel.load(Ordering::Relaxed) {
                                    break;
                                }
                                let live_end = end_atom.load(Ordering::Acquire);
                                if cursor >= live_end {
                                    let next = connection::step(
                                        &mut seq,
                                        &mut conn_state,
                                        ConnEvent::RangeTrimmed { new_end: live_end },
                                    );
                                    pending.extend(next);
                                    break;
                                }
                                match item {
                                    Ok(chunk) => {
                                        let max_take = (live_end - cursor) as usize;
                                        let slice_len = chunk.len().min(max_take);
                                        if slice_len == 0 {
                                            continue;
                                        }
                                        global_limiter.acquire(slice_len).await;
                                        local_limiter.acquire(slice_len).await;

                                        let write_buf = chunk.slice(..slice_len);
                                        let f = file.clone();
                                        let offset = cursor;
                                        let write_res = tokio::task::spawn_blocking(move || {
                                            write_all_at(&f, &write_buf, offset)
                                        })
                                        .await;

                                        match write_res {
                                            Ok(Ok(())) => {
                                                cursor += slice_len as u64;
                                                cur_atom.store(cursor, Ordering::Release);
                                                bytes_window.fetch_add(slice_len as u64, Ordering::Relaxed);
                                                let live_after = end_atom.load(Ordering::Acquire);
                                                if live_after < end {
                                                    connection::step(
                                                        &mut seq,
                                                        &mut conn_state,
                                                        ConnEvent::RangeTrimmed { new_end: live_after },
                                                    );
                                                }
                                                let next = connection::step(
                                                    &mut seq,
                                                    &mut conn_state,
                                                    ConnEvent::ChunkWritten {
                                                        attempt,
                                                        bytes: slice_len as u64,
                                                    },
                                                );
                                                pending.extend(next);
                                                if cursor >= live_after {
                                                    break;
                                                }
                                            }
                                            Ok(Err(io_err)) => {
                                                let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
                                                g.record_fatal(format!("Disk write error: {io_err}"), false);
                                                cancel.store(true, Ordering::Relaxed);
                                                break;
                                            }
                                            Err(join_err) => {
                                                let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
                                                g.record_fatal(format!("Write task error: {join_err}"), false);
                                                cancel.store(true, Ordering::Relaxed);
                                                break;
                                            }
                                        }
                                    }
                                    Err(err) => {
                                        if counted_connected {
                                            active_conns.fetch_sub(1, Ordering::Relaxed);
                                            counted_connected = false;
                                        }
                                        let next = connection::step(
                                            &mut seq,
                                            &mut conn_state,
                                            ConnEvent::TransportError {
                                                attempt,
                                                now: started.elapsed().as_secs_f64(),
                                                reason: err.to_string(),
                                                status_code: err.status().map(|s| s.as_u16()),
                                            },
                                        );
                                        pending.extend(next);
                                        break;
                                    }
                                }
                            }
                            if !cancel.load(Ordering::Relaxed)
                                && matches!(conn_state, ConnState::Streaming { .. })
                            {
                                let next = connection::step(&mut seq, &mut conn_state, ConnEvent::Eof { attempt });
                                pending.extend(next);
                            }
                        }
                        Ok(Err(err)) => {
                            if counted_connected {
                                active_conns.fetch_sub(1, Ordering::Relaxed);
                                counted_connected = false;
                            }
                            let next = connection::step(
                                &mut seq,
                                &mut conn_state,
                                ConnEvent::TransportError {
                                    attempt,
                                    now: started.elapsed().as_secs_f64(),
                                    reason: err.to_string(),
                                    status_code: err.status().map(|s| s.as_u16()),
                                },
                            );
                            pending.extend(next);
                        }
                        Err(_) => {
                            if counted_connected {
                                active_conns.fetch_sub(1, Ordering::Relaxed);
                                counted_connected = false;
                            }
                            let next = connection::step(
                                &mut seq,
                                &mut conn_state,
                                ConnEvent::TransportError {
                                    attempt,
                                    now: started.elapsed().as_secs_f64(),
                                    reason: "Connection timed out".into(),
                                    status_code: None,
                                },
                            );
                            pending.extend(next);
                        }
                    }
                }
                ConnEffect::WakeAt { attempt, due } => {
                    let now = started.elapsed().as_secs_f64();
                    if due > now {
                        tokio::time::sleep(Duration::from_secs_f64((due - now).min(8.0))).await;
                    }
                    let next = connection::step(
                        &mut seq,
                        &mut conn_state,
                        ConnEvent::RetryDue { attempt, now: started.elapsed().as_secs_f64() },
                    );
                    pending.extend(next);
                }
                ConnEffect::RequestWorkSteal => {
                    // Break inner loop to claim/steal another segment from the pool.
                    break;
                }
                ConnEffect::ReportFailure { reason, expired_link } => {
                    // Only abort the whole download if the link expired or this is the last worker.
                    // Otherwise release our segment and retire gracefully so surviving workers finish.
                    if !expired_link && try_retire_worker(&live_workers) {
                        retired = true;
                    } else {
                        let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
                        g.record_fatal(reason, expired_link);
                        cancel.store(true, Ordering::Relaxed);
                    }
                    break;
                }
            }
        }

        {
            let mut g = pool.lock().unwrap_or_else(|e| e.into_inner());
            g.release(seg_id);
        }
        if retired {
            break 'worker;
        }
    }

    if counted_connected {
        active_conns.fetch_sub(1, Ordering::Relaxed);
    }
    if !retired {
        live_workers.fetch_sub(1, Ordering::AcqRel);
    }
}

fn try_retire_worker(live_workers: &AtomicUsize) -> bool {
    live_workers
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| (n > 1).then_some(n - 1))
        .is_ok()
}

async fn run_single_stream(
    client: Client,
    cfg: HttpJobConfig,
    part_path: PathBuf,
    cancel: Arc<AtomicBool>,
    global_limiter: Arc<SpeedLimiter>,
    local_limiter: Arc<SpeedLimiter>,
    progress_tx: mpsc::UnboundedSender<HttpProgress>,
) -> HttpOutcome {
    let resp = match apply_headers(client.get(&cfg.url), &cfg.headers).send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            let code = r.status().as_u16();
            return HttpOutcome::Failed {
                reason: format!("HTTP {code}"),
                expired_link: matches!(code, 401 | 403 | 404 | 410),
                downloaded_bytes: 0,
                segments: Vec::new(),
            };
        }
        Err(err) => {
            return HttpOutcome::Failed {
                reason: err.to_string(),
                expired_link: false,
                downloaded_bytes: 0,
                segments: Vec::new(),
            };
        }
    };

    let total_bytes = cfg.total_bytes.or_else(|| resp.content_length());
    let file = match tokio::task::spawn_blocking({
        let p = part_path.clone();
        move || OpenOptions::new().create(true).truncate(true).write(true).open(&p)
    })
    .await
    {
        Ok(Ok(f)) => Arc::new(f),
        Ok(Err(e)) => {
            return HttpOutcome::Failed {
                reason: format!("Create file failed: {e}"),
                expired_link: false,
                downloaded_bytes: 0,
                segments: Vec::new(),
            };
        }
        Err(e) => {
            return HttpOutcome::Failed {
                reason: format!("Join error: {e}"),
                expired_link: false,
                downloaded_bytes: 0,
                segments: Vec::new(),
            };
        }
    };

    let mut stream = resp.bytes_stream();
    let mut written = 0u64;
    let mut last_emit = Instant::now();
    let mut window_bytes = 0u64;

    while let Some(item) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            return HttpOutcome::Paused {
                downloaded_bytes: written,
                segments: vec![Segment {
                    id: 0,
                    start: 0,
                    current: written,
                    end: total_bytes.unwrap_or(written),
                }],
            };
        }
        let chunk = match item {
            Ok(c) => c,
            Err(err) => {
                return HttpOutcome::Failed {
                    reason: err.to_string(),
                    expired_link: false,
                    downloaded_bytes: written,
                    segments: vec![Segment {
                        id: 0,
                        start: 0,
                        current: written,
                        end: total_bytes.unwrap_or(written),
                    }],
                };
            }
        };
        global_limiter.acquire(chunk.len()).await;
        local_limiter.acquire(chunk.len()).await;
        let offset = written;
        let f = file.clone();
        let len = chunk.len() as u64;
        if let Err(err) = tokio::task::spawn_blocking(move || write_all_at(&f, &chunk, offset))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
        {
            return HttpOutcome::Failed {
                reason: format!("Write error: {err}"),
                expired_link: false,
                downloaded_bytes: written,
                segments: Vec::new(),
            };
        }
        written += len;
        window_bytes += len;
        if last_emit.elapsed() >= Duration::from_millis(200) {
            let bps = (window_bytes as f64 / last_emit.elapsed().as_secs_f64().max(0.05)) as u64;
            window_bytes = 0;
            last_emit = Instant::now();
            let _ = progress_tx.send(HttpProgress {
                downloaded_bytes: written,
                total_bytes,
                speed_bps: bps,
                active_conns: 1,
                segments: vec![Segment {
                    id: 0,
                    start: 0,
                    current: written,
                    end: total_bytes.unwrap_or(written),
                }],
            });
        }
    }

    let final_path = cfg.dest_path.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<()> {
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part_path, &final_path)?;
        Ok(())
    })
    .await;

    match res {
        Ok(Ok(())) => HttpOutcome::Finished {
            final_path: cfg.dest_path,
            total_bytes: written,
            segments: vec![Segment { id: 0, start: 0, current: written, end: written }],
        },
        Ok(Err(e)) => HttpOutcome::Failed {
            reason: e.to_string(),
            expired_link: false,
            downloaded_bytes: written,
            segments: Vec::new(),
        },
        Err(e) => HttpOutcome::Failed {
            reason: e.to_string(),
            expired_link: false,
            downloaded_bytes: written,
            segments: Vec::new(),
        },
    }
}

async fn open_part_file_preallocated(path: PathBuf, total_bytes: u64) -> Result<File> {
    tokio::task::spawn_blocking(move || -> Result<File> {
        let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path)?;
        let meta = file.metadata()?;
        if meta.len() < total_bytes {
            file.set_len(total_bytes).context("preallocate part file")?;
        }
        Ok(file)
    })
    .await?
}

fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        let n = file.write_at(buf, offset)?;
        if n == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "short pwrite"));
        }
        buf = &buf[n..];
        offset += n as u64;
    }
    Ok(())
}

/// Convenience helper for callers using default MIN_SPLIT_BYTES.
pub const DEFAULT_MIN_SPLIT: u64 = MIN_SPLIT_BYTES;
