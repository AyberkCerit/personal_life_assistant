//! Extraction claims (spec §9.3 "talep kaydı", MOB-SYN-003). Extracting a block writes a claim to
//! this device's log (migration 013's trigger); a claim read from another device's log is kept in
//! `sync_claim`. When a block arrives through the sync tool, the pipeline looks here first: a
//! claimed block is not extracted again, its items come from the log. An outside change with no
//! claim yet waits `CLAIM_WAIT_MINUTES` for one; an edit made on this device never waits.

use rusqlite::{params, Connection};

/// How long an outside change waits for another device's claim (spec §9.3: 10 minutes).
pub const CLAIM_WAIT_MINUTES: i64 = 10;

/// Keeps another device's claim of the block `[note_path, text_hash]`.
pub fn record(conn: &Connection, note_path: &str, text_hash: &str, device_id: &str, at: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO sync_claim (note_path, text_hash, device_id, claimed_at) VALUES (?1, ?2, ?3, ?4)",
        params![note_path, text_hash, device_id, at],
    )?;
    Ok(())
}

/// Whether another device extracted this block's current text.
pub fn claimed_elsewhere(conn: &Connection, block_id: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM block b JOIN sync_claim c ON c.note_path = b.note_path AND c.text_hash = b.text_hash WHERE b.block_id = ?1)",
        [block_id],
        |r| r.get(0),
    )
}

/// Whether this device has seen any other device in the vault (a log read or a claim kept).
/// Alone, a device has nobody to wait for.
pub fn other_devices_known(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM sync_cursor) OR EXISTS (SELECT 1 FROM sync_claim)", [], |r| r.get(0))
}
