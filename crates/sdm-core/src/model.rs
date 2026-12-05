//! Core domain types for Simple Download Manager: downloads, segments, torrents, categories, queues, and settings.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::state::download::DownloadState;

pub type DownloadId = Uuid;
pub type QueueId = String;

pub const MAIN_QUEUE_ID: &str = "main";
pub const OVERNIGHT_QUEUE_ID: &str = "overnight";
pub const PIECE_MAP_BUCKETS: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryId {
    Video,
    Music,
    Documents,
    Compressed,
    Programs,
    Images,
    Other,
}

impl CategoryId {
    pub const BUILTIN: [CategoryId; 6] = [
        CategoryId::Video,
        CategoryId::Music,
        CategoryId::Documents,
        CategoryId::Compressed,
        CategoryId::Programs,
        CategoryId::Images,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Music => "Music",
            Self::Documents => "Documents",
            Self::Compressed => "Archives",
            Self::Programs => "Apps",
            Self::Images => "Images",
            Self::Other => "Other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryConfig {
    pub id: CategoryId,
    pub extensions: Vec<String>,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteRule {
    pub id: Uuid,
    pub host: String,
    pub path_prefix: Option<String>,
    pub category: Option<CategoryId>,
    pub folder: String,
    pub summary: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OtherFilesPolicy {
    #[default]
    AskEachTime,
    DefaultFolder,
}

impl OtherFilesPolicy {
    pub const fn label(self) -> &'static str {
        match self {
            Self::AskEachTime => "Ask each time",
            Self::DefaultFolder => "Save to Downloads",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClockTime {
    pub hour: u8,
    pub minute: u8,
}

impl ClockTime {
    pub const fn new(hour: u8, minute: u8) -> Self {
        Self { hour: hour % 24, minute: minute % 60 }
    }

    pub const fn minutes(self) -> u16 {
        self.hour as u16 * 60 + self.minute as u16
    }

    /// Formats as `1:00` or `13:30`.
    pub fn format_short(self) -> String {
        format!("{}:{:02}", self.hour, self.minute)
    }

    /// True when `now` falls inside `[start, stop)` (supports overnight wrap such as 23:00..06:00).
    pub fn in_window(now: ClockTime, start: ClockTime, stop: Option<ClockTime>) -> bool {
        let n = now.minutes();
        let s = start.minutes();
        match stop {
            None => n >= s,
            Some(end) => {
                let e = end.minutes();
                if s <= e { n >= s && n < e } else { n >= s || n < e }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoneAction {
    #[default]
    Notify,
    Nothing,
    OpenFolder,
    SleepMac,
    QuitApp,
}

impl DoneAction {
    pub const ALL: [DoneAction; 5] = [
        DoneAction::Notify,
        DoneAction::Nothing,
        DoneAction::OpenFolder,
        DoneAction::SleepMac,
        DoneAction::QuitApp,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Notify => "Notify me",
            Self::Nothing => "Do nothing",
            Self::OpenFolder => "Open folder",
            Self::SleepMac => "Sleep Mac",
            Self::QuitApp => "Quit the app",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueConfig {
    pub id: QueueId,
    pub name: String,
    pub max_concurrent: usize,
    pub start_time: Option<ClockTime>,
    pub stop_time: Option<ClockTime>,
    pub speed_limit_bps: Option<u64>,
    pub done_action: DoneAction,
    pub overnight_icon: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedRatioPolicy {
    Immediate,
    Ratio(f32),
    Unlimited,
}

impl Default for SeedRatioPolicy {
    fn default() -> Self {
        Self::Ratio(2.0)
    }
}

impl SeedRatioPolicy {
    pub fn label(self) -> String {
        match self {
            Self::Immediate => "Immediately".into(),
            Self::Ratio(r) => format!("At ratio {r:.1}"),
            Self::Unlimited => "Never".into(),
        }
    }

    pub fn reached(self, downloaded: u64, uploaded: u64) -> bool {
        match self {
            Self::Immediate => true,
            Self::Unlimited => false,
            Self::Ratio(target) => {
                if downloaded == 0 {
                    return false;
                }
                (uploaded as f64 / downloaded as f64) >= target as f64
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub id: u8,
    pub start: u64,
    pub current: u64,
    pub end: u64,
}

impl Segment {
    pub const fn len(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub const fn downloaded(&self) -> u64 {
        self.current.saturating_sub(self.start)
    }

    pub const fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.current)
    }

    pub const fn is_done(&self) -> bool {
        self.current >= self.end
    }

    pub fn fraction(&self) -> f32 {
        let total = self.len();
        if total == 0 { 1.0 } else { (self.downloaded() as f32 / total as f32).clamp(0.0, 1.0) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentFileItem {
    pub index: usize,
    pub path: String,
    pub size_bytes: u64,
    pub selected: bool,
    pub downloaded_bytes: u64,
    pub is_dir_summary: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TorrentMeta {
    pub info_hash: String,
    pub source_label: String,
    pub root_folder: Option<String>,
    pub files: Vec<TorrentFileItem>,
    pub total_pieces: usize,
    /// 40 visual buckets, each 0..=100 percent filled.
    pub piece_buckets: Vec<u8>,
    pub peers_connected: u32,
    pub peers_total: u32,
    pub upload_speed_bps: u64,
    pub uploaded_bytes: u64,
    pub play_early: bool,
    pub seed_policy: SeedRatioPolicy,
}

impl TorrentMeta {
    pub fn selected_file_count(&self) -> (usize, usize) {
        let total = self.files.len();
        let selected = self.files.iter().filter(|f| f.selected).count();
        (selected, total)
    }

    pub fn selected_bytes(&self) -> u64 {
        self.files.iter().filter(|f| f.selected).map(|f| f.size_bytes).sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumStatus {
    #[default]
    Unchecked,
    Computing,
    Computed { sha256: String },
    Matched { sha256: String },
    Mismatch { expected: String, actual: String },
    Error { message: String },
}

impl ChecksumStatus {
    pub fn summary(&self) -> String {
        match self {
            Self::Unchecked => "Not checked".into(),
            Self::Computing => "Checking…".into(),
            Self::Computed { sha256 } => {
                let short = &sha256[..sha256.len().min(16)];
                format!("SHA-256 {short}…")
            }
            Self::Matched { .. } => "Verified".into(),
            Self::Mismatch { .. } => "Doesn't match".into(),
            Self::Error { message } => format!("Couldn't check: {message}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DownloadSource {
    Http {
        url: String,
        referrer: Option<String>,
        cookies: Option<String>,
        user_agent: Option<String>,
        etag: Option<String>,
        last_modified: Option<String>,
        supports_ranges: bool,
    },
    Torrent {
        uri: String,
        #[serde(default)]
        torrent_file_path: Option<String>,
    },
}

impl DownloadSource {
    pub fn primary_uri(&self) -> &str {
        match self {
            Self::Http { url, .. } => url,
            Self::Torrent { uri, .. } => uri,
        }
    }

    pub fn supports_resume(&self) -> bool {
        match self {
            Self::Http { supports_ranges, .. } => *supports_ranges,
            Self::Torrent { .. } => true,
        }
    }

    pub fn is_torrent(&self) -> bool {
        matches!(self, Self::Torrent { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub id: DownloadId,
    pub name: String,
    pub host: String,
    pub source: DownloadSource,
    pub state: DownloadState,
    pub category: CategoryId,
    pub save_dir: String,
    pub file_path: String,
    pub queue_id: QueueId,
    pub done_action: DoneAction,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub max_connections: u8,
    pub speed_limit_bps: Option<u64>,
    pub segments: Vec<Segment>,
    pub torrent: Option<TorrentMeta>,
    pub added_at: DateTime<Utc>,
    pub added_from: String,
    pub finished_at: Option<DateTime<Utc>>,
    pub duration_secs: Option<u64>,
    pub avg_speed_bps: Option<u64>,
    pub page_count: Option<u32>,
    pub expected_sha256: Option<String>,
    pub checksum: ChecksumStatus,
}

impl Download {
    pub fn progress_fraction(&self) -> f32 {
        match self.state {
            DownloadState::Finished | DownloadState::Seeding { .. } => 1.0,
            DownloadState::Failed { stopped_pct, .. } => (stopped_pct as f32 / 100.0).clamp(0.0, 1.0),
            _ => match self.total_bytes {
                Some(total) if total > 0 => (self.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0),
                _ => 0.0,
            },
        }
    }

    pub fn progress_pct(&self) -> u8 {
        (self.progress_fraction() * 100.0).round() as u8
    }

    pub fn eta_seconds(&self) -> Option<u64> {
        if self.speed_bps == 0 {
            return None;
        }
        let total = self.total_bytes?;
        let rem = total.saturating_sub(self.downloaded_bytes);
        Some(rem / self.speed_bps)
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            DownloadState::Downloading { .. }
                | DownloadState::Probing { .. }
                | DownloadState::Verifying { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub categories: Vec<CategoryConfig>,
    pub site_rules: Vec<SiteRule>,
    pub other_files: OtherFilesPolicy,
    pub default_folder: String,
    pub default_connections: u8,
    pub global_download_limit_bps: Option<u64>,
    pub global_upload_limit_bps: Option<u64>,
    pub clipboard_watch: bool,
    pub launch_at_login: bool,
    pub show_menu_bar: bool,
    pub catch_browser_downloads: bool,
    pub browser_min_file_size_bytes: u64,
    pub browser_show_video_button: bool,
    pub default_play_early: bool,
    pub default_seed_policy: SeedRatioPolicy,
    pub queues: Vec<QueueConfig>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            categories: default_categories(),
            site_rules: default_site_rules(),
            other_files: OtherFilesPolicy::AskEachTime,
            default_folder: "~/Downloads".into(),
            default_connections: 16,
            global_download_limit_bps: None,
            global_upload_limit_bps: None,
            clipboard_watch: true,
            launch_at_login: false,
            show_menu_bar: true,
            catch_browser_downloads: true,
            browser_min_file_size_bytes: 1_048_576,
            browser_show_video_button: true,
            default_play_early: true,
            default_seed_policy: SeedRatioPolicy::Ratio(2.0),
            queues: default_queues(),
        }
    }
}

impl Settings {
    pub fn category_folder(&self, id: CategoryId) -> &str {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.folder.as_str())
            .unwrap_or(&self.default_folder)
    }

    pub fn queue_by_id(&self, id: &str) -> Option<&QueueConfig> {
        self.queues.iter().find(|q| q.id == id)
    }
}

pub fn default_categories() -> Vec<CategoryConfig> {
    vec![
        CategoryConfig {
            id: CategoryId::Video,
            extensions: vec![
                "mp4", "mov", "mkv", "webm", "avi", "m4v", "ts", "m3u8", "flv", "wmv", "ogv", "mpg",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            folder: "~/Downloads/Video".into(),
        },
        CategoryConfig {
            id: CategoryId::Music,
            extensions: vec!["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "aiff", "alac", "wma"]
                .into_iter()
                .map(String::from)
                .collect(),
            folder: "~/Downloads/Music".into(),
        },
        CategoryConfig {
            id: CategoryId::Documents,
            extensions: vec![
                "pdf", "epub", "docx", "xlsx", "pptx", "txt", "doc", "xls", "ppt", "md", "rtf",
                "csv", "pages", "numbers", "key",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            folder: "~/Downloads/Documents".into(),
        },
        CategoryConfig {
            id: CategoryId::Compressed,
            extensions: vec![
                "zip", "rar", "7z", "tar.gz", "xip", "tgz", "tar.xz", "tar.bz2", "gz", "bz2",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            folder: "~/Downloads/Archives".into(),
        },
        CategoryConfig {
            id: CategoryId::Programs,
            extensions: vec!["dmg", "pkg", "iso", "exe", "msi", "appimage"]
                .into_iter()
                .map(String::from)
                .collect(),
            folder: "~/Downloads/Apps".into(),
        },
        CategoryConfig {
            id: CategoryId::Images,
            extensions: vec!["jpg", "png", "heic", "webp", "gif", "svg", "raw"]
                .into_iter()
                .map(String::from)
                .collect(),
            folder: "~/Downloads/Images".into(),
        },
    ]
}

pub fn default_site_rules() -> Vec<SiteRule> {
    vec![
        SiteRule {
            id: Uuid::from_u128(0x1111_0000_0000_0000_0000_0000_0000_0001),
            host: "github.com".into(),
            path_prefix: Some("/releases/".into()),
            category: Some(CategoryId::Programs),
            folder: "~/Code/Releases".into(),
            summary: "Links with /releases/ save to ~/Code/Releases".into(),
        },
        SiteRule {
            id: Uuid::from_u128(0x1111_0000_0000_0000_0000_0000_0000_0002),
            host: "huggingface.co".into(),
            path_prefix: None,
            category: None,
            folder: "~/Datasets".into(),
            summary: "Everything saves to ~/Datasets".into(),
        },
    ]
}

pub fn default_queues() -> Vec<QueueConfig> {
    vec![
        QueueConfig {
            id: MAIN_QUEUE_ID.into(),
            name: "Main queue".into(),
            max_concurrent: 3,
            start_time: None,
            stop_time: None,
            speed_limit_bps: None,
            done_action: DoneAction::Notify,
            overnight_icon: false,
        },
        QueueConfig {
            id: OVERNIGHT_QUEUE_ID.into(),
            name: "Overnight".into(),
            max_concurrent: 2,
            start_time: Some(ClockTime::new(1, 0)),
            stop_time: Some(ClockTime::new(7, 0)),
            speed_limit_bps: None,
            done_action: DoneAction::SleepMac,
            overnight_icon: true,
        },
    ]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersistedState {
    pub version: u32,
    pub settings: Settings,
    pub downloads: Vec<Download>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self { version: 1, settings: Settings::default(), downloads: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskInfo {
    pub volume_name: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl DiskInfo {
    pub fn used_fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        let used = self.total_bytes.saturating_sub(self.free_bytes);
        (used as f32 / self.total_bytes as f32).clamp(0.0, 1.0)
    }
}

impl Default for DiskInfo {
    fn default() -> Self {
        Self {
            volume_name: "Macintosh HD".into(),
            total_bytes: 500_000_000_000,
            free_bytes: 212_000_000_000,
        }
    }
}

/// 60-second ring buffer of aggregate download speeds (bytes/sec) for the sidebar sparkline.
#[derive(Clone, Debug)]
pub struct SpeedHistory {
    samples: Vec<f32>,
    cap: usize,
}

impl SpeedHistory {
    pub fn new(cap: usize) -> Self {
        Self { samples: vec![0.0; cap], cap }
    }

    pub fn from_samples(samples: Vec<f32>) -> Self {
        let cap = samples.len().max(2);
        Self { samples, cap }
    }

    pub fn push(&mut self, bps: u64) {
        if self.samples.len() >= self.cap {
            self.samples.remove(0);
        }
        self.samples.push(bps as f32);
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }
}

impl Default for SpeedHistory {
    fn default() -> Self {
        Self::new(60)
    }
}
