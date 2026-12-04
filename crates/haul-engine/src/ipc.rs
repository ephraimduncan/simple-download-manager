//! Unix domain socket IPC server for Chrome/Firefox/Safari native messaging hosts.
//! Runs the explicit `haul_core::state::handshake` state machine per client connection.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::Result;
use haul_core::protocol::{
    APP_VERSION, BrowserKind, ExtensionSettingsMsg, HostRequest, HostResponse, MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
};
use haul_core::state::handshake::{self, HandshakeEffect, HandshakeEvent, HandshakeState};
use rune_core::machine::Seq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};

#[derive(Debug)]
pub enum IpcCommand {
    HandshakeConnected {
        browser: BrowserKind,
        extension_version: String,
    },
    GetExtensionSettings {
        reply: oneshot::Sender<ExtensionSettingsMsg>,
    },
    AddDownloads {
        items: Vec<haul_core::protocol::AddDownloadItem>,
        show_dialog: bool,
        reply: oneshot::Sender<Vec<String>>,
    },
    GetStatus {
        reply: oneshot::Sender<(usize, u64, bool)>,
    },
    OpenApp {
        open_settings: bool,
    },
}

pub fn spawn_ipc_server(socket_path: PathBuf, tx: mpsc::UnboundedSender<IpcCommand>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Some(parent) = socket_path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let _ = tokio::fs::remove_file(&socket_path).await;
        let Ok(listener) = UnixListener::bind(&socket_path) else {
            tracing::warn!("failed to bind IPC socket at {}", socket_path.display());
            return;
        };

        while let Ok((stream, _)) = listener.accept().await {
            let tx = tx.clone();
            tokio::spawn(async move {
                let _ = handle_client(stream, tx).await;
            });
        }
    })
}

async fn handle_client(mut stream: UnixStream, tx: mpsc::UnboundedSender<IpcCommand>) -> Result<()> {
    let started = Instant::now();
    let mut seq = Seq::default();
    let mut state = HandshakeState::Disconnected;
    let _ = handshake::step(&mut seq, &mut state, HandshakeEvent::ClientAttached {
        now: started.elapsed().as_secs_f64(),
    });

    while let Some(payload) = read_async_frame(&mut stream).await? {
        let req: HostRequest = match serde_json::from_slice(&payload) {
            Ok(r) => r,
            Err(err) => {
                send_response(
                    &mut stream,
                    &HostResponse::Error {
                        code: "bad_request".into(),
                        message: err.to_string(),
                    },
                )
                .await?;
                continue;
            }
        };

        let now = started.elapsed().as_secs_f64();
        match req {
            HostRequest::Hello {
                protocol_version,
                browser,
                extension_version,
                attempt,
            } => {
                let effects = handshake::step(
                    &mut seq,
                    &mut state,
                    HandshakeEvent::HelloReceived {
                        protocol_version,
                        browser,
                        extension_version: extension_version.clone(),
                        client_attempt: attempt,
                        now,
                    },
                );
                let mut should_close = false;
                for eff in effects {
                    match eff {
                        HandshakeEffect::SendHelloAck { accepted, client_attempt } => {
                            let settings = if accepted {
                                let _ = tx.send(IpcCommand::HandshakeConnected {
                                    browser,
                                    extension_version: extension_version.clone(),
                                });
                                let (rtx, rrx) = oneshot::channel();
                                let _ = tx.send(IpcCommand::GetExtensionSettings { reply: rtx });
                                rrx.await.ok()
                            } else {
                                None
                            };
                            send_response(
                                &mut stream,
                                &HostResponse::HelloAck {
                                    protocol_version: PROTOCOL_VERSION,
                                    app_version: APP_VERSION.into(),
                                    attempt: client_attempt,
                                    accepted,
                                    settings,
                                },
                            )
                            .await?;
                        }
                        HandshakeEffect::CloseConnection => should_close = true,
                        HandshakeEffect::ScheduleTimeout { .. } => {}
                    }
                }
                if should_close {
                    break;
                }
            }
            HostRequest::Ping { ts } => {
                let _ = handshake::step(&mut seq, &mut state, HandshakeEvent::Heartbeat { now });
                send_response(&mut stream, &HostResponse::Pong { ts }).await?;
            }
            HostRequest::AddDownloads { items, show_dialog } => {
                let (rtx, rrx) = oneshot::channel();
                let _ = tx.send(IpcCommand::AddDownloads { items, show_dialog, reply: rtx });
                let ids = rrx.await.unwrap_or_default();
                send_response(&mut stream, &HostResponse::DownloadsQueued { ids }).await?;
            }
            HostRequest::GetStatus => {
                let (rtx, rrx) = oneshot::channel();
                let _ = tx.send(IpcCommand::GetStatus { reply: rtx });
                let (active_count, total_speed_bps, paused_all) = rrx.await.unwrap_or((0, 0, false));
                send_response(
                    &mut stream,
                    &HostResponse::Status { active_count, total_speed_bps, paused_all },
                )
                .await?;
            }
            HostRequest::OpenApp { open_settings } => {
                let _ = tx.send(IpcCommand::OpenApp { open_settings });
                send_response(&mut stream, &HostResponse::Pong { ts: 0 }).await?;
            }
        }
    }

    let _ = handshake::step(&mut seq, &mut state, HandshakeEvent::ClientDetached);
    Ok(())
}

async fn read_async_frame(stream: &mut UnixStream) -> Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match stream.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        anyhow::bail!("invalid IPC frame size: {len}");
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf).await?;
    Ok(Some(buf))
}

async fn send_response(stream: &mut UnixStream, resp: &HostResponse) -> Result<()> {
    let payload = serde_json::to_vec(resp)?;
    let len = (payload.len() as u32).to_le_bytes();
    stream.write_all(&len).await?;
    stream.write_all(&payload).await?;
    stream.flush().await?;
    Ok(())
}
