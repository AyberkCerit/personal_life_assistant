//! Sync between devices that share a vault (Android spec §9, M5).
//!
//! Each device collects its `pla.db` changes in `sync_outbox` (SQLite triggers, `outbox`), appends
//! them to its own log under `<vault>/.pla/sync/<device_id>/` (`log`), and applies the other
//! devices' logs field by field, ordered by a hybrid logical clock (`hlc`). No file has two writers,
//! so any file sync tool can carry the logs.

pub mod apply;
pub mod claims;
pub mod compact;
pub mod cycle;
pub mod daily;
pub mod hlc;
pub mod join;
pub mod log;
pub mod outbox;
pub(crate) mod twins;
pub mod writer;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
