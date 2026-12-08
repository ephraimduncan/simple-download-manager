//! Explicit state machine for modal dialogs (Add download, Add torrent, Refresh link, Site rule, Queue).

use rune_core::machine::{Attempt, Effects, Seq};

use crate::model::{CategoryId, DownloadId, SeedRatioPolicy, TorrentFileItem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartTiming {
    Now,
    Tonight,
    Paused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeStatus {
    Idle,
    Probing { attempt: Attempt },
    Ready { filename: String, size_bytes: Option<u64>, supports_ranges: bool },
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddDownloadDialog {
    pub url: String,
    pub from_clipboard: bool,
    pub category: CategoryId,
    pub folder: String,
    pub start: StartTiming,
    pub connections: u8,
    pub expected_sha256: String,
    pub probe: ProbeStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddTorrentDialog {
    pub uri: String,
    pub torrent_file_path: Option<String>,
    pub name: String,
    pub source_label: String,
    pub peers_found: u32,
    pub root_folder: Option<String>,
    pub files: Vec<TorrentFileItem>,
    pub play_early: bool,
    pub seed_policy: SeedRatioPolicy,
    pub category: CategoryId,
    pub folder: String,
    pub loading_attempt: Option<Attempt>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshLinkDialog {
    pub download_id: DownloadId,
    pub filename: String,
    pub old_url: String,
    pub new_url: String,
    pub already_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
}

/// Asked before removing an unfinished download whose partial data would be lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmRemoveDialog {
    pub download_id: DownloadId,
    pub name: String,
    pub downloaded_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddSiteRuleDialog {
    pub host: String,
    pub path_prefix: String,
    pub category: Option<CategoryId>,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddQueueDialog {
    pub name: String,
    pub max_concurrent: usize,
    pub start_hour: u8,
    pub start_minute: u8,
    pub stop_hour: u8,
    pub stop_minute: u8,
    pub scheduled: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ModalState {
    #[default]
    Closed,
    AddDownload(AddDownloadDialog),
    AddTorrent(AddTorrentDialog),
    RefreshLink(RefreshLinkDialog),
    AddSiteRule(AddSiteRuleDialog),
    AddQueue(AddQueueDialog),
    ConfirmRemove(ConfirmRemoveDialog),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModalEvent {
    OpenAddDownload(AddDownloadDialog),
    OpenAddTorrent(AddTorrentDialog),
    OpenRefreshLink(RefreshLinkDialog),
    OpenAddSiteRule(AddSiteRuleDialog),
    OpenAddQueue(AddQueueDialog),
    OpenConfirmRemove(ConfirmRemoveDialog),
    UrlEdited(String),
    ProbeDone {
        attempt: Attempt,
        filename: String,
        size_bytes: Option<u64>,
        supports_ranges: bool,
    },
    ProbeFailed {
        attempt: Attempt,
        message: String,
    },
    TorrentInspected {
        attempt: Attempt,
        name: String,
        peers: u32,
        files: Vec<TorrentFileItem>,
    },
    TorrentInspectFailed {
        attempt: Attempt,
        message: String,
    },
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModalEffect {
    ProbeUrl { attempt: Attempt, url: String },
    InspectTorrent { attempt: Attempt, uri: String },
}

pub fn step(seq: &mut Seq, state: &mut ModalState, event: ModalEvent) -> Effects<ModalEffect> {
    match event {
        ModalEvent::OpenAddDownload(mut dlg) => {
            if dlg.url.starts_with("http://") || dlg.url.starts_with("https://") {
                let attempt = seq.next();
                let url = dlg.url.clone();
                dlg.probe = ProbeStatus::Probing { attempt };
                *state = ModalState::AddDownload(dlg);
                Effects::one(ModalEffect::ProbeUrl { attempt, url })
            } else {
                *state = ModalState::AddDownload(dlg);
                Effects::none()
            }
        }
        ModalEvent::OpenAddTorrent(mut dlg) => {
            let needs_inspect = dlg.files.is_empty() && !dlg.uri.is_empty();
            if needs_inspect {
                let attempt = seq.next();
                let uri = dlg.uri.clone();
                dlg.loading_attempt = Some(attempt);
                *state = ModalState::AddTorrent(dlg);
                Effects::one(ModalEffect::InspectTorrent { attempt, uri })
            } else {
                *state = ModalState::AddTorrent(dlg);
                Effects::none()
            }
        }
        ModalEvent::OpenRefreshLink(dlg) => {
            *state = ModalState::RefreshLink(dlg);
            Effects::none()
        }
        ModalEvent::OpenAddSiteRule(dlg) => {
            *state = ModalState::AddSiteRule(dlg);
            Effects::none()
        }
        ModalEvent::OpenAddQueue(dlg) => {
            *state = ModalState::AddQueue(dlg);
            Effects::none()
        }
        ModalEvent::OpenConfirmRemove(dlg) => {
            *state = ModalState::ConfirmRemove(dlg);
            Effects::none()
        }
        ModalEvent::UrlEdited(url) => {
            if let ModalState::AddDownload(dlg) = state {
                dlg.url = url.clone();
                if url.starts_with("http://") || url.starts_with("https://") {
                    let attempt = seq.next();
                    dlg.probe = ProbeStatus::Probing { attempt };
                    return Effects::one(ModalEffect::ProbeUrl { attempt, url });
                }
                dlg.probe = ProbeStatus::Idle;
            }
            Effects::none()
        }
        ModalEvent::ProbeDone { attempt, filename, size_bytes, supports_ranges } => {
            if let ModalState::AddDownload(dlg) = state
                && dlg.probe == (ProbeStatus::Probing { attempt })
            {
                dlg.probe = ProbeStatus::Ready { filename, size_bytes, supports_ranges };
            }
            Effects::none()
        }
        ModalEvent::ProbeFailed { attempt, message } => {
            if let ModalState::AddDownload(dlg) = state
                && dlg.probe == (ProbeStatus::Probing { attempt })
            {
                dlg.probe = ProbeStatus::Error(message);
            }
            Effects::none()
        }
        ModalEvent::TorrentInspected { attempt, name, peers, files } => {
            if let ModalState::AddTorrent(dlg) = state
                && dlg.loading_attempt == Some(attempt)
            {
                dlg.name = name;
                dlg.peers_found = peers;
                dlg.files = files;
                dlg.loading_attempt = None;
                dlg.error = None;
            }
            Effects::none()
        }
        ModalEvent::TorrentInspectFailed { attempt, message } => {
            if let ModalState::AddTorrent(dlg) = state
                && dlg.loading_attempt == Some(attempt)
            {
                dlg.loading_attempt = None;
                dlg.error = Some(message);
            }
            Effects::none()
        }
        ModalEvent::Close => {
            *state = ModalState::Closed;
            Effects::none()
        }
    }
}
