#![forbid(unsafe_code)]

pub mod format;
pub mod model;
pub mod protocol;
pub mod rules;
pub mod state;

pub use model::CategoryConfig;
pub use model::CategoryId;
pub use model::ChecksumStatus;
pub use model::ClockTime;
pub use model::DiskInfo;
pub use model::DoneAction;
pub use model::Download;
pub use model::DownloadId;
pub use model::DownloadSource;
pub use model::MAIN_QUEUE_ID;
pub use model::OVERNIGHT_QUEUE_ID;
pub use model::OtherFilesPolicy;
pub use model::PIECE_MAP_BUCKETS;
pub use model::PersistedState;
pub use model::QueueConfig;
pub use model::QueueId;
pub use model::SeedRatioPolicy;
pub use model::Segment;
pub use model::Settings;
pub use model::SiteRule;
pub use model::SpeedHistory;
pub use model::TorrentFileItem;
pub use model::TorrentMeta;

#[cfg(test)]
mod tests;
