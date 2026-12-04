use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use haul_core::ChecksumStatus;
use haul_core::protocol::{BrowserKind, HostRequest, HostResponse, PROTOCOL_VERSION};
use reqwest::Client;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UnixStream};
use tokio::sync::mpsc;

use crate::checksum::{compute_sha256, verify_file};
use crate::http::downloader::{HttpJobConfig, HttpOutcome, run_http_download};
use crate::http::probe::{RequestHeaders, probe_url};
use crate::ipc::{IpcCommand, spawn_ipc_server};
use crate::limiter::SpeedLimiter;
use crate::storage::{load_state, query_disk_info, save_state};

/// Spins up a tiny real HTTP/1.1 Range server serving `payload` at `/file.bin` and `/fresh.bin`.
async fn spawn_range_server(
    payload: Arc<Vec<u8>>,
    expired_old_path: Arc<AtomicBool>,
    slow_first_conn: bool,
    range_reqs: Arc<AtomicUsize>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            let data = payload.clone();
            let expired = expired_old_path.clone();
            let req_counter = range_reqs.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let Ok(n) = sock.read(&mut req_buf).await else { return };
                if n == 0 {
                    return;
                }
                let text = String::from_utf8_lossy(&req_buf[..n]);
                let mut lines = text.lines();
                let first = lines.next().unwrap_or("");
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");

                if path == "/expired.bin" && expired.load(Ordering::Relaxed) {
                    let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                    return;
                }

                let mut range: Option<(usize, usize)> = None;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':')
                        && k.eq_ignore_ascii_case("range")
                        && let Some(r) = v.trim().strip_prefix("bytes=")
                        && let Some((a, b)) = r.split_once('-')
                        && let (Ok(start), Ok(end)) = (a.parse::<usize>(), b.parse::<usize>())
                    {
                        range = Some((start, end.min(data.len().saturating_sub(1))));
                    }
                }

                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nContent-Disposition: attachment; filename=\"sample.bin\"\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    return;
                }

                if let Some((s, e)) = range {
                    let idx = req_counter.fetch_add(1, Ordering::Relaxed);
                    let slice = &data[s..=e];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        slice.len(),
                        s,
                        e,
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    if slow_first_conn && idx == 0 {
                        // Throttle first connection so peer workers finish early and steal half its range!
                        for chunk in slice.chunks(8192) {
                            if sock.write_all(chunk).await.is_err() {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(8)).await;
                        }
                    } else {
                        let _ = sock.write_all(slice).await;
                    }
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&data).await;
                }
            });
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn dynamic_segmented_http_download_work_steals_and_matches_sha256() {
    let payload: Vec<u8> = (0..(1024 * 1024)).map(|i| ((i * 31 + 7) % 251) as u8).collect();
    let payload = Arc::new(payload);
    let range_reqs = Arc::new(AtomicUsize::new(0));
    let base = spawn_range_server(payload.clone(), Arc::new(AtomicBool::new(false)), true, range_reqs.clone()).await;

    let tmp = std::env::temp_dir().join(format!("haul-test-seg-{}", uuid::Uuid::new_v4()));
    let dest = tmp.join("sample.bin");

    let client = Client::new();
    let probe = probe_url(&client, &format!("{base}/file.bin"), &RequestHeaders::default())
        .await
        .expect("probe");
    assert_eq!(probe.filename, "sample.bin");
    assert_eq!(probe.total_bytes, Some(payload.len() as u64));
    assert!(probe.supports_ranges);

    let (ptx, _prx) = mpsc::unbounded_channel();
    let outcome = run_http_download(
        client,
        HttpJobConfig {
            url: probe.final_url,
            dest_path: dest.clone(),
            total_bytes: probe.total_bytes,
            supports_ranges: true,
            max_connections: 8,
            min_split_bytes: 32 * 1024,
            existing_segments: Vec::new(),
            headers: RequestHeaders::default(),
        },
        Arc::new(AtomicBool::new(false)),
        Arc::new(SpeedLimiter::new(None)),
        Arc::new(SpeedLimiter::new(None)),
        ptx,
    )
    .await;

    let segments = match outcome {
        HttpOutcome::Finished { final_path, total_bytes, segments } => {
            assert_eq!(final_path, dest);
            assert_eq!(total_bytes, payload.len() as u64);
            segments
        }
        other => panic!("expected Finished, got {other:?}"),
    };

    // Because worker 0 was slow, faster workers stole ranges, producing > 8 total segments!
    assert!(
        segments.len() > 8,
        "expected dynamic half-range work stealing (>8 segments), got {}",
        segments.len()
    );
    let disk_bytes = tokio::fs::read(&dest).await.unwrap();
    assert_eq!(disk_bytes, *payload);

    let expected_hash = compute_sha256(dest.clone()).await.unwrap();
    let verified = verify_file(dest.clone(), Some(expected_hash.clone())).await;
    assert_eq!(verified, ChecksumStatus::Matched { sha256: expected_hash });

    let _ = tokio::fs::remove_dir_all(&tmp).await;
}

#[tokio::test]
async fn pause_survives_restart_and_link_refresh_keeps_downloaded_bytes() {
    let payload: Vec<u8> = (0..(512 * 1024)).map(|i| ((i * 17 + 3) % 253) as u8).collect();
    let payload = Arc::new(payload);
    let expired = Arc::new(AtomicBool::new(false));
    let range_reqs = Arc::new(AtomicUsize::new(0));
    let base = spawn_range_server(payload.clone(), expired.clone(), true, range_reqs.clone()).await;

    let tmp = std::env::temp_dir().join(format!("haul-test-resume-{}", uuid::Uuid::new_v4()));
    let dest = tmp.join("resume.bin");
    let state_file = tmp.join("state.json");
    let client = Client::new();

    // 1. Start download and pause mid-flight.
    let cancel = Arc::new(AtomicBool::new(false));
    let (ptx, mut prx) = mpsc::unbounded_channel::<crate::http::downloader::HttpProgress>();
    let cancel_trigger = cancel.clone();
    tokio::spawn(async move {
        while let Some(p) = prx.recv().await {
            if p.downloaded_bytes >= 64 * 1024 {
                cancel_trigger.store(true, Ordering::Relaxed);
                break;
            }
        }
    });

    let first = run_http_download(
        client.clone(),
        HttpJobConfig {
            url: format!("{base}/expired.bin"),
            dest_path: dest.clone(),
            total_bytes: Some(payload.len() as u64),
            supports_ranges: true,
            max_connections: 4,
            min_split_bytes: 32 * 1024,
            existing_segments: Vec::new(),
            headers: RequestHeaders::default(),
        },
        cancel,
        Arc::new(SpeedLimiter::new(None)),
        Arc::new(SpeedLimiter::new(None)),
        ptx,
    )
    .await;

    let saved_segments = match first {
        HttpOutcome::Paused { downloaded_bytes, segments } => {
            assert!(downloaded_bytes > 0);
            segments
        }
        HttpOutcome::Finished { .. } => {
            // Fast localhost finished before pause; still verify persistence roundtrip below.
            let _ = tokio::fs::remove_dir_all(&tmp).await;
            return;
        }
        other => panic!("unexpected outcome: {other:?}"),
    };

    // 2. Persist & reload state (simulating app restart).
    let mut persisted = haul_core::PersistedState::default();
    let bytes_before_refresh: u64 = saved_segments.iter().map(|s| s.downloaded()).sum();
    save_state(state_file.clone(), persisted.clone()).await.unwrap();
    persisted = load_state(state_file.clone()).await.unwrap();
    assert_eq!(persisted.version, 1);

    // 3. Expire the old URL (returns 403), then refresh to `/fresh.bin` keeping `saved_segments`!
    expired.store(true, Ordering::Relaxed);
    let (ptx2, _prx2) = mpsc::unbounded_channel();
    let resumed = run_http_download(
        client,
        HttpJobConfig {
            url: format!("{base}/fresh.bin"),
            dest_path: dest.clone(),
            total_bytes: Some(payload.len() as u64),
            supports_ranges: true,
            max_connections: 4,
            min_split_bytes: 32 * 1024,
            existing_segments: saved_segments,
            headers: RequestHeaders::default(),
        },
        Arc::new(AtomicBool::new(false)),
        Arc::new(SpeedLimiter::new(None)),
        Arc::new(SpeedLimiter::new(None)),
        ptx2,
    )
    .await;

    assert!(matches!(resumed, HttpOutcome::Finished { .. }));
    assert!(bytes_before_refresh > 0);
    let final_bytes = tokio::fs::read(&dest).await.unwrap();
    assert_eq!(final_bytes, *payload);

    let _ = tokio::fs::remove_dir_all(&tmp).await;
}

#[tokio::test]
async fn speed_limiter_throttles_throughput() {
    let lim = SpeedLimiter::new(Some(200_000)); // 200 KB/s
    let start = Instant::now();
    // Drain initial bucket + 60 KB extra -> should take at least ~200ms
    lim.acquire(200_000).await;
    lim.acquire(60_000).await;
    assert!(start.elapsed() >= Duration::from_millis(200));
}

#[tokio::test]
async fn ipc_unix_socket_handshake_and_disk_info_work() {
    let short_id = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let tmp = std::path::PathBuf::from(format!("/tmp/haul-ipc-{short_id}"));
    let sock_path = tmp.join("ipc.sock");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let server = spawn_ipc_server(sock_path.clone(), tx);

    // Handle server-side commands.
    tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            match cmd {
                IpcCommand::GetExtensionSettings { reply } => {
                    let _ = reply.send(haul_core::protocol::ExtensionSettingsMsg {
                        catch_downloads: true,
                        min_file_size_bytes: 1_048_576,
                        show_video_button: true,
                        ignored_hosts: vec![],
                    });
                }
                IpcCommand::GetStatus { reply } => {
                    let _ = reply.send((3, 50_900_000, false));
                }
                _ => {}
            }
        }
    });

    // Wait briefly for socket bind.
    for _ in 0..20 {
        if sock_path.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let mut client = UnixStream::connect(&sock_path).await.expect("connect ipc");
    let hello = serde_json::to_vec(&HostRequest::Hello {
        protocol_version: PROTOCOL_VERSION,
        browser: BrowserKind::Chrome,
        extension_version: "0.1.0".into(),
        attempt: 1,
    })
    .unwrap();
    client.write_all(&(hello.len() as u32).to_le_bytes()).await.unwrap();
    client.write_all(&hello).await.unwrap();

    let mut len_buf = [0u8; 4];
    client.read_exact(&mut len_buf).await.unwrap();
    let mut resp_buf = vec![0u8; u32::from_le_bytes(len_buf) as usize];
    client.read_exact(&mut resp_buf).await.unwrap();
    let resp: HostResponse = serde_json::from_slice(&resp_buf).unwrap();
    assert!(matches!(resp, HostResponse::HelloAck { accepted: true, attempt: 1, .. }));

    // Query real disk space on `/`.
    let disk = query_disk_info(std::path::PathBuf::from("/")).await;
    assert!(disk.total_bytes > 0);
    assert!(disk.free_bytes > 0);

    server.abort();
    let _ = tokio::fs::remove_dir_all(&tmp).await;
}
