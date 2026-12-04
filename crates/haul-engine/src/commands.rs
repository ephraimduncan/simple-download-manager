//! Public engine command, event, request, and non-blocking handle types.

use std::sync::{Arc, Mutex};

use haul_core::model::{
    CategoryId, DiskInfo, DoneAction, Download, DownloadId, QueueConfig, QueueId, SeedRatioPolicy,
    Settings, SiteRule, TorrentFileItem,
};
use haul_core::protocol::BrowserKind;
use rune_core::machine::Attempt;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::http::probe::ProbeResult;
use crate::torrent::InspectedTorrent;

#[derive(Clone, Debug)]
pub struct AddHttpRequest {
    pub url: String,
    pub filename: Option<String>,
    pub category: CategoryId,
    pub folder: String,
    pub queue_id: QueueId,
    pub start_paused: bool,
    pub max_connections: u8,
    pub expected_sha256: Option<String>,
    pub added_from: String,
    pub referrer: Option<String>,
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AddTorrentRequest {
    pub uri: String,
    pub torrent_file_path: Option<String>,
    pub name: String,
    pub source_label: String,
    pub root_folder: Option<String>,
    pub files: Vec<TorrentFileItem>,
    pub play_early: bool,
    pub seed_policy: SeedRatioPolicy,
    pub category: CategoryId,
    pub folder: String,
    pub queue_id: QueueId,
    pub start_paused: bool,
}

#[derive(Clone, Debug)]
pub enum EngineCommand {
    AddHttp(AddHttpRequest),
    AddTorrent(AddTorrentRequest),
    ProbeUrl { attempt: Attempt, url: String },
    InspectTorrent { attempt: Attempt, uri: String },
    Pause(DownloadId),
    Resume(DownloadId),
    Cancel(DownloadId),
    Remove { id: DownloadId, delete_file: bool },
    RefreshLink { id: DownloadId, new_url: String },
    VerifySha256 { id: DownloadId, expected: Option<String> },
    PauseAll,
    ResumeAll,
    UpdateDownloadCategory { id: DownloadId, category: CategoryId, folder: String },
    UpdateDownloadQueue { id: DownloadId, queue_id: QueueId },
    UpdateDownloadDoneAction { id: DownloadId, action: DoneAction },
    UpdateDownloadSpeedLimit { id: DownloadId, limit_bps: Option<u64> },
    ToggleTorrentFile { id: DownloadId, file_index: usize },
    SetTorrentPlayEarly { id: DownloadId, enabled: bool },
    SetTorrentSeedPolicy { id: DownloadId, policy: SeedRatioPolicy },
    UpdateSettings(Settings),
    AddSiteRule(SiteRule),
    RemoveSiteRule(Uuid),
    AddQueue(QueueConfig),
    RemoveQueue(QueueId),
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum EngineEvent {
    StateLoaded {
        downloads: Vec<Download>,
        settings: Settings,
        disk: DiskInfo,
    },
    Snapshot {
        downloads: Vec<Download>,
        settings: Settings,
        speed_history: Vec<f32>,
        total_speed_bps: u64,
        paused_all: bool,
        disk: DiskInfo,
        connected_browsers: Vec<(BrowserKind, String)>,
    },
    ProbeFinished {
        attempt: Attempt,
        result: Result<ProbeResult, String>,
    },
    TorrentInspected {
        attempt: Attempt,
        result: Result<InspectedTorrent, String>,
    },
    DownloadCompleted {
        id: DownloadId,
        name: String,
        file_path: String,
        done_action: DoneAction,
    },
    OpenAppRequested {
        open_settings: bool,
    },
}

#[derive(Clone)]
pub struct EngineHandle {
    pub(crate) cmd_tx: mpsc::UnboundedSender<EngineCommand>,
    pub(crate) events: Arc<Mutex<Vec<EngineEvent>>>,
}

impl EngineHandle {
    pub fn send(&self, cmd: EngineCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn drain_events(&self) -> Vec<EngineEvent> {
        let mut g = self.events.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *g)
    }
}
