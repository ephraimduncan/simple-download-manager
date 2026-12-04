//! Central UI application state, filter/sort/group projection, and engine event draining.

use std::sync::{Arc, Mutex};

use chrono::Utc;
use haul_core::format::day_group_label;
use haul_core::model::{
    CategoryId, DiskInfo, DoneAction, Download, DownloadId, QueueId, Settings,
    SpeedHistory,
};
use haul_core::protocol::BrowserKind;
use haul_core::rules::resolve_destination;
use haul_core::state::clipboard::ClipboardState;
use haul_core::state::download::DownloadState;
use haul_core::state::modal::{self, ModalEvent, ModalState};
use haul_engine::{EngineCommand, EngineEvent, EngineHandle};
use rune::machine::Seq;
use rune::{AppHandle, ColorScheme, TextEdit, Tray, Tx, WindowHandle};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarFilter {
    All,
    Downloading,
    Queued,
    Finished,
    Failed,
    Category(CategoryId),
    Queue(QueueId),
}

impl SidebarFilter {
    pub fn title<'a>(&self, settings: &'a Settings) -> &'a str {
        match self {
            Self::All => "All downloads",
            Self::Downloading => "Downloading",
            Self::Queued => "Queued",
            Self::Finished => "Finished",
            Self::Failed => "Failed",
            Self::Category(c) => c.label(),
            Self::Queue(id) => settings
                .queue_by_id(id)
                .map(|q| q.name.as_str())
                .unwrap_or("Queue"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Size,
    Progress,
    Speed,
    Added,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Categories,
    Browsers,
    Torrents,
    Queues,
}

impl SettingsTab {
    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Categories => "Categories",
            Self::Browsers => "Browsers",
            Self::Torrents => "Torrents",
            Self::Queues => "Queues",
        }
    }
}

pub struct TableGroup {
    pub title: String,
    pub count: usize,
    pub rows: Vec<DownloadId>,
}

pub struct HaulState {
    pub appearance: ColorScheme,
    pub sidebar_open: bool,
    pub drawer_open: bool,
    /// Widths the user dragged the sidebar and the details panel to.
    pub sidebar_w: f32,
    pub drawer_w: f32,
    pub filter: SidebarFilter,
    pub sort_col: SortColumn,
    pub sort_desc: bool,
    pub search_edit: TextEdit,
    pub selected_id: Option<DownloadId>,

    pub downloads: Vec<Download>,
    pub settings: Settings,
    pub disk: DiskInfo,
    pub speed_history: SpeedHistory,
    pub total_speed_bps: u64,
    pub paused_all: bool,
    pub connected_browsers: Vec<(BrowserKind, String)>,

    pub seq: Seq,
    pub modal: ModalState,
    pub clipboard: ClipboardState,
    pub last_clipboard_poll: f64,

    // Text editors owned by dialogs (kept outside `ModalState` because `TextEdit` isn't PartialEq).
    pub url_edit: TextEdit,
    pub sha_edit: TextEdit,
    pub refresh_url_edit: TextEdit,
    pub rule_host_edit: TextEdit,
    pub rule_path_edit: TextEdit,
    pub rule_folder_edit: TextEdit,
    pub queue_name_edit: TextEdit,

    // Settings window state.
    pub settings_tab: SettingsTab,
    pub settings_host_status: Option<String>,
    pub menubar_open: bool,

    // A fixed "now" for snapshot scenes, so day groups don't depend on the clock (None in live mode).
    pub scene_now: Option<chrono::DateTime<Utc>>,

    // Runtime handles (None in headless snapshot / unit test mode).
    pub engine: Option<EngineHandle>,
    pub settings_window: Option<WindowHandle>,
    pub menubar_window: Option<WindowHandle>,
    pub main_window: Option<AppHandle<HaulState>>,
    pub tray: Arc<Mutex<Option<Tray>>>,
    pub last_tray_title: String,
    pub drop_hover: bool,
    /// The download whose link was just copied, and when, for the inspector's check mark.
    pub link_copied: Option<(DownloadId, f64)>,
}

impl Default for HaulState {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl HaulState {
    pub fn new_empty() -> Self {
        Self {
            appearance: ColorScheme::System,
            sidebar_open: true,
            drawer_open: true,
            sidebar_w: crate::ui::SIDEBAR_W.default,
            drawer_w: crate::ui::DRAWER_W.default,
            filter: SidebarFilter::All,
            sort_col: SortColumn::Added,
            sort_desc: true,
            search_edit: TextEdit::new(""),
            selected_id: None,
            downloads: Vec::new(),
            settings: Settings::default(),
            disk: DiskInfo::default(),
            speed_history: SpeedHistory::new(60),
            total_speed_bps: 0,
            paused_all: false,
            connected_browsers: Vec::new(),
            seq: Seq::default(),
            modal: ModalState::Closed,
            clipboard: ClipboardState::Watching { last_seen: None },
            last_clipboard_poll: 0.0,
            url_edit: TextEdit::new(""),
            sha_edit: TextEdit::new(""),
            refresh_url_edit: TextEdit::new(""),
            rule_host_edit: TextEdit::new(""),
            rule_path_edit: TextEdit::new(""),
            rule_folder_edit: TextEdit::new("~/Downloads"),
            queue_name_edit: TextEdit::new(""),
            settings_tab: SettingsTab::Categories,
            settings_host_status: None,
            menubar_open: false,
            scene_now: None,
            engine: None,
            settings_window: None,
            menubar_window: None,
            main_window: None,
            tray: Arc::new(Mutex::new(None)),
            last_tray_title: String::new(),
            drop_hover: false,
            link_copied: None,
        }
    }

    pub fn is_dark(&self, system_dark: bool) -> bool {
        match self.appearance {
            ColorScheme::Light => false,
            ColorScheme::Dark => true,
            ColorScheme::System => system_dark,
        }
    }

    pub fn selected_download(&self) -> Option<&Download> {
        let id = self.selected_id?;
        self.downloads.iter().find(|d| d.id == id)
    }

    /// Downloads the menu bar panel lists. While everything is paused it keeps the paused ones,
    /// so the panel doesn't empty and shrink under the pointer.
    pub fn active_downloads(&self) -> Vec<&Download> {
        self.downloads
            .iter()
            .filter(|d| d.is_active() || (self.paused_all && matches!(d.state, DownloadState::Paused)))
            .collect()
    }

    pub fn count_all(&self) -> usize {
        self.downloads.len()
    }

    pub fn count_downloading(&self) -> usize {
        self.downloads.iter().filter(|d| d.is_active()).count()
    }

    pub fn count_queued(&self) -> usize {
        self.downloads
            .iter()
            .filter(|d| matches!(d.state, DownloadState::Queued { .. }))
            .count()
    }

    pub fn count_finished(&self) -> usize {
        self.downloads
            .iter()
            .filter(|d| matches!(d.state, DownloadState::Finished | DownloadState::Seeding { .. }))
            .count()
    }

    pub fn count_failed(&self) -> usize {
        self.downloads
            .iter()
            .filter(|d| matches!(d.state, DownloadState::Failed { .. }))
            .count()
    }

    pub fn count_category(&self, cat: CategoryId) -> usize {
        self.downloads.iter().filter(|d| d.category == cat).count()
    }

    pub fn count_queue(&self, qid: &str) -> usize {
        self.downloads
            .iter()
            .filter(|d| {
                d.queue_id == qid
                    && matches!(
                        d.state,
                        DownloadState::Queued { .. }
                            | DownloadState::Downloading { .. }
                            | DownloadState::Probing { .. }
                    )
            })
            .count()
    }

    pub fn aggregate_eta_secs(&self) -> Option<u64> {
        self.active_downloads()
            .into_iter()
            .filter_map(|d| d.eta_seconds())
            .max()
    }

    /// Computes the filtered, sorted table sections:
    /// `Downloading`, `Queued`, then finished/failed grouped by day (`Today`, `Yesterday`, `<Weekday>`).
    pub fn grouped_rows(&self) -> Vec<TableGroup> {
        let query = self.search_edit.text.trim().to_lowercase();
        let mut items: Vec<&Download> = self
            .downloads
            .iter()
            .filter(|d| match &self.filter {
                SidebarFilter::All => true,
                SidebarFilter::Downloading => d.is_active() || matches!(d.state, DownloadState::Seeding { .. }),
                SidebarFilter::Queued => matches!(d.state, DownloadState::Queued { .. }),
                SidebarFilter::Finished => matches!(d.state, DownloadState::Finished | DownloadState::Seeding { .. }),
                SidebarFilter::Failed => matches!(d.state, DownloadState::Failed { .. }),
                SidebarFilter::Category(c) => d.category == *c,
                SidebarFilter::Queue(qid) => d.queue_id == *qid,
            })
            .filter(|d| {
                if query.is_empty() {
                    true
                } else {
                    d.name.to_lowercase().contains(&query) || d.host.to_lowercase().contains(&query)
                }
            })
            .collect();

        items.sort_by(|a, b| {
            let ord = match self.sort_col {
                SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortColumn::Size => a.total_bytes.unwrap_or(0).cmp(&b.total_bytes.unwrap_or(0)),
                SortColumn::Progress => a
                    .progress_fraction()
                    .partial_cmp(&b.progress_fraction())
                    .unwrap_or(std::cmp::Ordering::Equal),
                SortColumn::Speed => a.speed_bps.cmp(&b.speed_bps),
                SortColumn::Added => a.added_at.cmp(&b.added_at),
            };
            if self.sort_desc { ord.reverse() } else { ord }
        });

        let mut downloading = Vec::new();
        let mut queued = Vec::new();
        let mut day_groups: Vec<(String, Vec<DownloadId>)> = Vec::new();
        let now = self.scene_now.unwrap_or_else(Utc::now);

        for d in items {
            if d.is_active() {
                downloading.push(d.id);
            } else if matches!(d.state, DownloadState::Queued { .. }) {
                queued.push(d.id);
            } else {
                let label = day_group_label(d.added_at, now);
                if let Some((_, list)) = day_groups.iter_mut().find(|(l, _)| *l == label) {
                    list.push(d.id);
                } else {
                    day_groups.push((label, vec![d.id]));
                }
            }
        }

        let mut out = Vec::new();
        if !downloading.is_empty() {
            out.push(TableGroup {
                title: "Downloading".into(),
                count: downloading.len(),
                rows: downloading,
            });
        }
        if !queued.is_empty() {
            out.push(TableGroup { title: "Queued".into(), count: queued.len(), rows: queued });
        }
        for (title, rows) in day_groups {
            let count = rows.len();
            out.push(TableGroup { title, count, rows });
        }
        out
    }

    pub fn send_engine(&self, cmd: EngineCommand) {
        if let Some(ref eng) = self.engine {
            eng.send(cmd);
        }
    }

    pub fn drain_engine_events(&mut self, tx: &mut Tx) -> bool {
        let Some(eng) = self.engine.clone() else {
            return false;
        };
        let evs = eng.drain_events();
        if evs.is_empty() {
            return false;
        }
        for ev in evs {
            match ev {
                EngineEvent::StateLoaded { downloads, settings, disk } => {
                    self.downloads = downloads;
                    self.settings = settings;
                    self.disk = disk;
                    if self.selected_id.is_none() {
                        self.selected_id = self.downloads.first().map(|d| d.id);
                    }
                    tx.instant();
                }
                EngineEvent::Snapshot {
                    downloads,
                    settings,
                    speed_history,
                    total_speed_bps,
                    paused_all,
                    disk,
                    connected_browsers,
                } => {
                    self.downloads = downloads;
                    self.settings = settings;
                    self.speed_history = SpeedHistory::from_samples(speed_history);
                    self.total_speed_bps = total_speed_bps;
                    self.paused_all = paused_all;
                    self.disk = disk;
                    self.connected_browsers = connected_browsers;
                    if let Some(sel) = self.selected_id
                        && !self.downloads.iter().any(|d| d.id == sel)
                    {
                        self.selected_id = self.downloads.first().map(|d| d.id);
                    }
                    self.sync_tray_title();
                }
                EngineEvent::ProbeFinished { attempt, result } => {
                    let event = match result {
                        Ok(p) => {
                            let dest = resolve_destination(&p.final_url, &p.filename, &self.settings);
                            if let ModalState::AddDownload(ref mut dlg) = self.modal {
                                dlg.category = dest.category;
                                dlg.folder = dest.folder;
                            }
                            ModalEvent::ProbeDone {
                                attempt,
                                filename: p.filename,
                                size_bytes: p.total_bytes,
                                supports_ranges: p.supports_ranges,
                            }
                        }
                        Err(message) => ModalEvent::ProbeFailed { attempt, message },
                    };
                    let _ = modal::step(&mut self.seq, &mut self.modal, event);
                }
                EngineEvent::TorrentInspected { attempt, result } => match result {
                    Ok(info) => {
                        let dest = resolve_destination(&info.name, &info.name, &self.settings);
                        if let ModalState::AddTorrent(ref mut dlg) = self.modal {
                            dlg.category = dest.category;
                            dlg.folder = dest.folder;
                            dlg.root_folder = info.root_folder;
                        }
                        let event = ModalEvent::TorrentInspected {
                            attempt,
                            name: info.name,
                            peers: info.peers_found,
                            files: info.files,
                        };
                        let _ = modal::step(&mut self.seq, &mut self.modal, event);
                    }
                    Err(message) => {
                        let event = ModalEvent::TorrentInspectFailed { attempt, message };
                        let _ = modal::step(&mut self.seq, &mut self.modal, event);
                    }
                },
                EngineEvent::DownloadCompleted { id, name, done_action, .. } => {
                    if done_action == DoneAction::Notify && rune_notify::available() {
                        let n = rune_notify::Notification::new(id.to_string(), "Download finished")
                            .body(name)
                            .action("reveal", "Show in Finder")
                            .sound(true);
                        rune_notify::post(&n);
                    } else if done_action == DoneAction::QuitHaul {
                        tx.quit();
                    }
                }
                EngineEvent::OpenAppRequested { open_settings } => {
                    if open_settings {
                        if let Some(ref sw) = self.settings_window {
                            sw.open();
                            sw.focus();
                        }
                    } else if let Some(ref mw) = self.main_window {
                        mw.open();
                        mw.focus();
                    }
                }
            }
        }
        true
    }

    pub fn sync_tray_title(&mut self) {
        let next = if self.total_speed_bps > 0 && !self.paused_all {
            format!(" {}", haul_core::format::format_speed(self.total_speed_bps))
        } else {
            String::new()
        };
        if next != self.last_tray_title {
            self.last_tray_title = next.clone();
            if let Ok(guard) = self.tray.lock()
                && let Some(ref tray) = *guard
            {
                tray.set_title(next);
            }
        }
    }
}
