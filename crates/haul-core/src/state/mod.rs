//! Explicit state machines for every mode in Haul (downloads, connections, queues, handshakes,
//! clipboard monitoring, and modal dialogs).

pub mod clipboard;
pub mod connection;
pub mod download;
pub mod handshake;
pub mod modal;
pub mod queue;
