//! Modal dialog, clipboard, drag-and-drop, and playback action handlers on `HaulState`.

use std::path::Path;

use haul_core::model::{
    CategoryId, ClockTime, DoneAction, DownloadId, MAIN_QUEUE_ID, OVERNIGHT_QUEUE_ID, QueueConfig,
    SiteRule,
};
use haul_core::rules::{filename_from_url, resolve_destination};
use haul_core::state::clipboard::{self, ClipboardEffect, ClipboardEvent};
use haul_core::state::download::DownloadState;
use haul_core::state::modal::{
    self, AddDownloadDialog, AddQueueDialog, AddSiteRuleDialog, AddTorrentDialog,
    ConfirmRemoveDialog, ModalEffect, ModalEvent, ModalState, ProbeStatus, RefreshLinkDialog,
    StartTiming,
};
use haul_engine::{AddHttpRequest, AddTorrentRequest, EngineCommand};
use rune::{TextEdit, Tx};
use uuid::Uuid;

use crate::app_state::HaulState;

impl HaulState {
    pub fn open_add_download_modal(&mut self, prefill_url: Option<String>, from_clipboard: bool, tx: &mut Tx) {
        let url = prefill_url.unwrap_or_default();
        if url.starts_with("magnet:?") {
            self.open_add_torrent_modal(url, None, "Magnet link from clipboard".into(), tx);
            return;
        }
        self.url_edit = TextEdit::new(&url);
        self.sha_edit = TextEdit::new("");
        let fname = filename_from_url(&url);
        let dest = if url.is_empty() {
            resolve_destination("", "video.mov", &self.settings)
        } else {
            resolve_destination(&url, &fname, &self.settings)
        };
        let dlg = AddDownloadDialog {
            url,
            from_clipboard,
            category: dest.category,
            folder: dest.folder,
            start: StartTiming::Now,
            connections: self.settings.default_connections,
            expected_sha256: String::new(),
            probe: ProbeStatus::Idle,
        };
        let effects = modal::step(&mut self.seq, &mut self.modal, ModalEvent::OpenAddDownload(dlg));
        self.run_modal_effects(effects);
        tx.animated();
        tx.focus("add-url-input", false);
    }

    pub fn open_add_torrent_modal(
        &mut self,
        uri: String,
        torrent_file_path: Option<String>,
        source_label: String,
        tx: &mut Tx,
    ) {
        let name = torrent_file_path
            .as_deref()
            .and_then(|p| Path::new(p).file_stem().and_then(|s| s.to_str()))
            .map(str::to_owned)
            .unwrap_or_else(|| filename_from_url(&uri));
        let dlg = AddTorrentDialog {
            uri: torrent_file_path.clone().unwrap_or(uri),
            torrent_file_path,
            name,
            source_label,
            peers_found: 0,
            root_folder: None,
            files: Vec::new(),
            play_early: self.settings.default_play_early,
            seed_policy: self.settings.default_seed_policy,
            category: CategoryId::Video,
            folder: self.settings.category_folder(CategoryId::Video).to_owned(),
            loading_attempt: None,
            error: None,
        };
        let effects = modal::step(&mut self.seq, &mut self.modal, ModalEvent::OpenAddTorrent(dlg));
        self.run_modal_effects(effects);
        tx.animated();
    }

    pub fn open_refresh_link_modal(&mut self, id: DownloadId, tx: &mut Tx) {
        let Some(dl) = self.downloads.iter().find(|d| d.id == id).cloned() else {
            return;
        };
        let old_url = dl.source.primary_uri().to_owned();
        self.refresh_url_edit = TextEdit::new("");
        let dlg = RefreshLinkDialog {
            download_id: id,
            filename: dl.name,
            old_url: old_url.clone(),
            new_url: old_url,
            already_downloaded: dl.downloaded_bytes,
            total_bytes: dl.total_bytes,
            error: None,
        };
        let _ = modal::step(&mut self.seq, &mut self.modal, ModalEvent::OpenRefreshLink(dlg));
        tx.focus("refresh-url-input", false);
    }

    pub fn open_add_site_rule_modal(&mut self, tx: &mut Tx) {
        self.rule_host_edit = TextEdit::new("");
        self.rule_path_edit = TextEdit::new("");
        self.rule_folder_edit = TextEdit::new("~/Downloads");
        let dlg = AddSiteRuleDialog {
            host: String::new(),
            path_prefix: String::new(),
            category: None,
            folder: "~/Downloads".into(),
        };
        let _ = modal::step(&mut self.seq, &mut self.modal, ModalEvent::OpenAddSiteRule(dlg));
        tx.focus("rule-host-input", false);
    }

    pub fn open_add_queue_modal(&mut self, tx: &mut Tx) {
        self.queue_name_edit = TextEdit::new("");
        let dlg = AddQueueDialog {
            name: String::new(),
            max_concurrent: 2,
            start_hour: 2,
            start_minute: 0,
            stop_hour: 6,
            stop_minute: 0,
            scheduled: true,
        };
        let _ = modal::step(&mut self.seq, &mut self.modal, ModalEvent::OpenAddQueue(dlg));
        tx.focus("queue-name-input", false);
    }

    /// Shows or hides the details inspector, moving the table on the inspector's own spring.
    pub fn toggle_drawer(&mut self, tx: &mut Tx) {
        self.drawer_open = !self.drawer_open;
        tx.motion(if self.drawer_open { rune::tok::motion::GLIDE } else { rune::tok::motion::GLIDE_EXIT });
        if self.drawer_open && self.selected_id.is_none() {
            self.selected_id = self.grouped_rows().first().and_then(|g| g.rows.first().copied());
        }
    }

    pub fn close_modal(&mut self) {
        let _ = modal::step(&mut self.seq, &mut self.modal, ModalEvent::Close);
    }

    pub fn on_url_input_changed(&mut self) {
        let url = self.url_edit.text.trim().to_owned();
        if url.starts_with("magnet:?") {
            let dlg = AddTorrentDialog {
                uri: url.clone(),
                torrent_file_path: None,
                name: filename_from_url(&url),
                source_label: "Magnet link".into(),
                peers_found: 0,
                root_folder: None,
                files: Vec::new(),
                play_early: self.settings.default_play_early,
                seed_policy: self.settings.default_seed_policy,
                category: CategoryId::Video,
                folder: self.settings.category_folder(CategoryId::Video).to_owned(),
                loading_attempt: None,
                error: None,
            };
            let effects = modal::step(&mut self.seq, &mut self.modal, ModalEvent::OpenAddTorrent(dlg));
            self.run_modal_effects(effects);
            return;
        }
        let effects = modal::step(&mut self.seq, &mut self.modal, ModalEvent::UrlEdited(url));
        self.run_modal_effects(effects);
    }

    pub fn submit_add_download(&mut self, tx: &mut Tx) {
        let ModalState::AddDownload(dlg) = self.modal.clone() else {
            return;
        };
        let url = self.url_edit.text.trim().to_owned();
        let problem = if url.is_empty() {
            Some("Paste a link to download.")
        } else if !(url.starts_with("http://") || url.starts_with("https://")) {
            Some("Links start with http://, https:// or magnet:?")
        } else {
            None
        };
        if let Some(msg) = problem {
            if let ModalState::AddDownload(ref mut d) = self.modal {
                d.probe = ProbeStatus::Error(msg.into());
            }
            tx.announce(msg, rune::LiveRegion::Polite);
            tx.focus("add-url-input", true);
            return;
        }
        let filename = match &dlg.probe {
            ProbeStatus::Ready { filename, .. } => Some(filename.clone()),
            _ => None,
        };
        let queue_id = match dlg.start {
            StartTiming::Tonight => OVERNIGHT_QUEUE_ID.into(),
            StartTiming::Now | StartTiming::Paused => MAIN_QUEUE_ID.into(),
        };
        let req = AddHttpRequest {
            url,
            filename,
            category: dlg.category,
            folder: dlg.folder,
            queue_id,
            start_paused: dlg.start == StartTiming::Paused,
            max_connections: dlg.connections,
            expected_sha256: (!self.sha_edit.text.trim().is_empty())
                .then(|| self.sha_edit.text.trim().to_owned()),
            added_from: if dlg.from_clipboard { "Clipboard".into() } else { "Manual".into() },
            referrer: None,
            cookies: None,
            user_agent: None,
        };
        self.send_engine(EngineCommand::AddHttp(req));
        self.close_modal();
    }

    pub fn submit_add_torrent(&mut self) {
        let ModalState::AddTorrent(dlg) = self.modal.clone() else {
            return;
        };
        let req = AddTorrentRequest {
            uri: dlg.uri,
            torrent_file_path: dlg.torrent_file_path,
            name: dlg.name,
            source_label: dlg.source_label,
            root_folder: dlg.root_folder,
            files: dlg.files,
            play_early: dlg.play_early,
            seed_policy: dlg.seed_policy,
            category: dlg.category,
            folder: dlg.folder,
            queue_id: MAIN_QUEUE_ID.into(),
            start_paused: false,
        };
        self.send_engine(EngineCommand::AddTorrent(req));
        self.close_modal();
    }

    pub fn submit_refresh_link(&mut self) {
        let ModalState::RefreshLink(dlg) = self.modal.clone() else {
            return;
        };
        let new_url = self.refresh_url_edit.text.trim().to_owned();
        if new_url.is_empty() {
            return;
        }
        self.send_engine(EngineCommand::RefreshLink { id: dlg.download_id, new_url });
        self.close_modal();
    }

    pub fn submit_add_site_rule(&mut self) {
        let ModalState::AddSiteRule(dlg) = self.modal.clone() else {
            return;
        };
        let host = self.rule_host_edit.text.trim().to_owned();
        let folder = self.rule_folder_edit.text.trim().to_owned();
        if host.is_empty() || folder.is_empty() {
            return;
        }
        let path_prefix = self.rule_path_edit.text.trim();
        let prefix_opt = (!path_prefix.is_empty()).then(|| path_prefix.to_owned());
        let summary = match (prefix_opt.as_deref(), dlg.category) {
            (Some(p), Some(c)) => format!("{p} go to {}, in {folder}", c.label()),
            (None, Some(c)) => format!("Everything goes to {}, in {folder}", c.label()),
            (Some(p), None) => format!("{p} go to {folder}"),
            (None, None) => format!("Everything goes to {folder}"),
        };
        let rule = SiteRule {
            id: Uuid::new_v4(),
            host,
            path_prefix: prefix_opt,
            category: dlg.category,
            folder,
            summary,
        };
        self.settings.site_rules.push(rule.clone());
        self.send_engine(EngineCommand::AddSiteRule(rule));
        self.close_modal();
    }

    pub fn submit_add_queue(&mut self) {
        let ModalState::AddQueue(dlg) = self.modal.clone() else {
            return;
        };
        let name = self.queue_name_edit.text.trim().to_owned();
        if name.is_empty() {
            return;
        }
        let q = QueueConfig {
            id: Uuid::new_v4().simple().to_string(),
            name,
            max_concurrent: dlg.max_concurrent.max(1),
            start_time: dlg.scheduled.then(|| ClockTime::new(dlg.start_hour, dlg.start_minute)),
            stop_time: dlg.scheduled.then(|| ClockTime::new(dlg.stop_hour, dlg.stop_minute)),
            speed_limit_bps: None,
            done_action: DoneAction::Notify,
            overnight_icon: dlg.scheduled,
        };
        self.settings.queues.push(q.clone());
        self.send_engine(EngineCommand::AddQueue(q));
        self.close_modal();
    }

    /// Removes a download, first asking when that would throw away partial data.
    pub fn request_remove(&mut self, id: DownloadId) {
        let Some(dl) = self.downloads.iter().find(|d| d.id == id) else {
            return;
        };
        let keeps_file = matches!(dl.state, DownloadState::Finished | DownloadState::Seeding { .. });
        if keeps_file || dl.downloaded_bytes == 0 {
            self.remove_download(id);
            return;
        }
        let dlg = ConfirmRemoveDialog {
            download_id: id,
            name: dl.name.clone(),
            downloaded_bytes: dl.downloaded_bytes,
        };
        let _ = modal::step(&mut self.seq, &mut self.modal, ModalEvent::OpenConfirmRemove(dlg));
    }

    pub fn remove_download(&mut self, id: DownloadId) {
        let flat: Vec<DownloadId> = self.grouped_rows().into_iter().flat_map(|g| g.rows).collect();
        let neighbor = flat.iter().position(|&x| x == id).and_then(|i| {
            flat.get(i + 1).or_else(|| i.checked_sub(1).and_then(|j| flat.get(j))).copied()
        });
        self.downloads.retain(|d| d.id != id);
        self.send_engine(EngineCommand::Remove { id, delete_file: false });
        if self.selected_id == Some(id) {
            self.selected_id = neighbor;
        }
    }

    pub fn confirm_remove(&mut self) {
        let ModalState::ConfirmRemove(dlg) = self.modal.clone() else {
            return;
        };
        self.close_modal();
        self.remove_download(dlg.download_id);
    }

    /// Retries a failed download, or asks for a fresh link when the old one expired.
    pub fn retry_download(&mut self, id: DownloadId, tx: &mut Tx) {
        let Some(dl) = self.downloads.iter().find(|d| d.id == id) else {
            return;
        };
        if matches!(dl.state, DownloadState::Failed { expired_link: true, .. }) {
            self.open_refresh_link_modal(id, tx);
            return;
        }
        self.send_engine(EngineCommand::Resume(id));
    }

    pub fn toggle_pause_selected(&mut self) {
        let Some(dl) = self.selected_download().cloned() else {
            return;
        };
        if dl.is_active() || matches!(dl.state, DownloadState::Seeding { .. }) {
            self.send_engine(EngineCommand::Pause(dl.id));
            if let Some(d) = self.downloads.iter_mut().find(|x| x.id == dl.id) {
                d.state = DownloadState::Paused;
                d.speed_bps = 0;
            }
        } else {
            self.send_engine(EngineCommand::Resume(dl.id));
            if let Some(d) = self.downloads.iter_mut().find(|x| x.id == dl.id) {
                d.state = DownloadState::Downloading { active_conns: 1 };
            }
        }
    }

    pub fn toggle_pause_all(&mut self) {
        if self.paused_all {
            self.paused_all = false;
            self.send_engine(EngineCommand::ResumeAll);
        } else {
            self.paused_all = true;
            self.send_engine(EngineCommand::PauseAll);
        }
    }

    pub fn handle_clipboard_text(&mut self, text: String, tx: &mut Tx) {
        let effects = clipboard::step(&mut self.seq, &mut self.clipboard, ClipboardEvent::ClipboardText(text));
        for eff in effects {
            let ClipboardEffect::OfferUrl { attempt, url, is_magnet } = eff;
            if matches!(self.modal, ModalState::Closed) {
                let _ = clipboard::step(&mut self.seq, &mut self.clipboard, ClipboardEvent::Accepted { attempt });
                if is_magnet {
                    self.open_add_torrent_modal(url, None, "Magnet link from clipboard".into(), tx);
                } else {
                    self.open_add_download_modal(Some(url), true, tx);
                }
            }
        }
    }

    pub fn import_dropped_files(&mut self, paths: &[std::path::PathBuf], tx: &mut Tx) {
        for p in paths {
            if p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("torrent")) {
                let s = p.to_string_lossy().into_owned();
                self.open_add_torrent_modal(s.clone(), Some(s), "Local .torrent file".into(), tx);
                return;
            }
        }
    }

    fn run_modal_effects(&self, effects: rune::machine::Effects<ModalEffect>) {
        for eff in effects {
            match eff {
                ModalEffect::ProbeUrl { attempt, url } => {
                    self.send_engine(EngineCommand::ProbeUrl { attempt, url });
                }
                ModalEffect::InspectTorrent { attempt, uri } => {
                    self.send_engine(EngineCommand::InspectTorrent { attempt, uri });
                }
            }
        }
    }

    pub fn next_row(&mut self, delta: isize, tx: &mut Tx) {
        let flat: Vec<DownloadId> = self.grouped_rows().into_iter().flat_map(|g| g.rows).collect();
        if flat.is_empty() {
            return;
        }
        let idx = self
            .selected_id
            .and_then(|id| flat.iter().position(|&x| x == id))
            .map(|i| (i as isize + delta).clamp(0, flat.len() as isize - 1) as usize)
            .unwrap_or(0);
        self.selected_id = Some(flat[idx]);
        tx.scroll_into_view(format!("row/{}", flat[idx]));
    }
}
