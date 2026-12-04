#![deny(unsafe_code)]

pub mod checksum;
pub mod commands;
pub mod http;
mod internal;
pub mod ipc;
pub mod limiter;
pub mod manager;
pub mod storage;
mod tick;
pub mod torrent;
mod transfer;

pub use commands::{AddHttpRequest, AddTorrentRequest, EngineCommand, EngineEvent, EngineHandle};
pub use manager::start_engine;
pub use storage::AppPaths;

#[cfg(test)]
mod tests;
