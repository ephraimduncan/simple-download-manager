//! Native messaging & Unix socket IPC JSON protocol shared by the app, sdm-native-host, and extensions.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

pub const NATIVE_HOST_NAME: &str = "com.ephraimduncan.simpledownloadmanager";
pub const PROTOCOL_VERSION: u32 = 1;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserKind {
    Chrome,
    Firefox,
    Safari,
}

impl BrowserKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Firefox => "Firefox",
            Self::Safari => "Safari",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionSettingsMsg {
    pub catch_downloads: bool,
    pub min_file_size_bytes: u64,
    pub show_video_button: bool,
    pub ignored_hosts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddDownloadItem {
    pub url: String,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub referrer: Option<String>,
    #[serde(default)]
    pub cookies: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    #[serde(default)]
    pub source_browser: Option<String>,
    #[serde(default)]
    pub page_title: Option<String>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostRequest {
    Hello {
        protocol_version: u32,
        browser: BrowserKind,
        extension_version: String,
        attempt: u32,
    },
    Ping {
        ts: u64,
    },
    AddDownloads {
        items: Vec<AddDownloadItem>,
        #[serde(default)]
        show_dialog: bool,
    },
    GetStatus,
    OpenApp {
        #[serde(default)]
        open_settings: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostResponse {
    HelloAck {
        protocol_version: u32,
        app_version: String,
        attempt: u32,
        accepted: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        settings: Option<ExtensionSettingsMsg>,
    },
    Pong {
        ts: u64,
    },
    DownloadsQueued {
        ids: Vec<String>,
    },
    Status {
        active_count: usize,
        total_speed_bps: u64,
        paused_all: bool,
    },
    Error {
        code: String,
        message: String,
    },
}

/// Reads one 4-byte little-endian length-prefixed JSON frame. Returns `Ok(None)` on clean EOF.
pub fn read_frame<R: Read>(mut reader: R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid native-messaging frame length: {len}"),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

/// Writes one 4-byte little-endian length-prefixed JSON frame and flushes.
pub fn write_frame<W: Write>(mut writer: W, payload: &[u8]) -> io::Result<()> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame exceeds 4 MiB limit"));
    }
    let len = (payload.len() as u32).to_le_bytes();
    writer.write_all(&len)?;
    writer.write_all(payload)?;
    writer.flush()
}
