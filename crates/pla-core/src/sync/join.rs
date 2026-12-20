//! Turning sync on, and the order a joining device keeps (spec §9.4-3/4, MOB-SYN-008).
//!
//! The triggers only see changes made after sync is on, so turning it on also puts every row this
//! device already has into the outbox (and a claim for every block it already extracted): the other
//! devices learn its history from its first log. Until this device has read and applied the other
//! devices' logs once ("bootstrapped"), the pipeline extracts nothing, so it never runs the model
//! on notes another device already did.

use rusqlite::Connection;

use super::outbox::{self, synced_columns, SYNCED_TABLES};

const BOOTSTRAPPED: &str = "bootstrapped";

/// Turns sync on and queues this device's existing rows for its log. Returns how many were queued
/// (0 when sync was already on).
pub fn enable(conn: &Connection) -> rusqlite::Result<usize> {
    crate::db::atomically(conn, "sync_enable", || {
        if outbox::is_enabled(conn)? {
            return Ok(0);
        }
        conn.execute("DELETE FROM sync_state WHERE key = ?1", [BOOTSTRAPPED])?;
        let mut queued = 0;
        for tbl in SYNCED_TABLES {
            let (key, columns) = synced_columns(tbl).expect("synced table");
            let fields: Vec<String> = columns
                .iter()
                .map(|c| match *c {
                    "block" => "'block', json_array(json((SELECT json_array(b.note_path, b.text_hash) FROM block b WHERE b.block_id = t.block_id)))".to_owned(),
                    c => format!("'{c}', json_array(t.{c})"),
                })
                .collect();
            queued += conn.execute(
                &format!(
                    "INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
                     SELECT '{tbl}', t.{key}, 'upsert', json_object({}), strftime('%Y-%m-%dT%H:%M:%fZ', 'now') FROM {tbl} t ORDER BY t.rowid",
                    fields.join(", ")
                ),
                [],
            )?;
        }
        queued += conn.execute(
            "INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at)
             SELECT 'claim', json_array(note_path, extracted_hash), 'upsert', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             FROM block WHERE extracted_hash IS NOT NULL AND extracted_hash = text_hash AND missing = 0",
            [],
        )?;
        outbox::set_enabled(conn, true)?;
        Ok(queued)
    })
}

/// Turns sync off. The logs stay in the vault; turning it on again sends this device's rows once more
/// (the other devices skip what they already have).
pub fn disable(conn: &Connection) -> rusqlite::Result<()> {
    outbox::set_enabled(conn, false)
}

/// Whether this device has applied the other devices' logs at least once since sync was turned on.
pub fn is_bootstrapped(conn: &Connection) -> rusqlite::Result<bool> {
    Ok(outbox::state(conn, BOOTSTRAPPED)?.is_some())
}

pub(crate) fn mark_bootstrapped(conn: &Connection) -> rusqlite::Result<()> {
    outbox::set_state(conn, BOOTSTRAPPED, "1")
}

/// Whether extraction must wait for the first sync round (sync on, not bootstrapped yet).
pub fn extraction_waits(conn: &Connection) -> rusqlite::Result<bool> {
    Ok(outbox::is_enabled(conn)? && !is_bootstrapped(conn)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::sync::log::{flush, read_new};
    use crate::tasks::{add_task, TaskInput};
    use chrono::DateTime;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn db() -> (tempfile::TempDir, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(tmp.path()).unwrap().pla;
        (tmp, conn)
    }

    #[test]
    fn enabling_publishes_existing_rows_once() {
        let vault = tempfile::tempdir().unwrap();
        let (_t, a) = db();
        let now = DateTime::parse_from_rfc3339("2026-12-21T10:00:00+03:00").unwrap();
        let id = add_task(&a, &TaskInput { title: "Eski iş".into(), ..Default::default() }, now).unwrap();
        a.execute(
            "INSERT INTO block (block_id, note_path, position, text_hash, first_seen_at, last_seen_at, extracted_hash) VALUES ('b1', 'n.md', 0, 'h', 'x', 'x', 'h')",
            [],
        )
        .unwrap();
        a.execute("INSERT INTO metric_record (metric_id, type, value_json, date, origin, block_id, created_at) VALUES ('m1', 'water', '{}', '2026-12-21', 'extracted', 'b1', 'x')", [])
            .unwrap();
        assert_eq!(enable(&a).unwrap(), 3, "a task, a metric and a claim");
        assert_eq!(enable(&a).unwrap(), 0, "not twice");
        flush(&a, vault.path(), A, 1_766_300_000_000).unwrap();
        let (_u, b) = db();
        let entries = read_new(&b, vault.path(), B).unwrap().entries;
        let tables: Vec<&str> = entries.iter().map(|e| e.tbl.as_str()).collect();
        assert_eq!(tables, ["task", "metric_record", "claim"]);
        assert_eq!(entries[0].row, id);
        assert_eq!(entries[0].data.len(), synced_columns("task").unwrap().1.len());
        assert_eq!(entries[1].data["block"], serde_json::json!([["n.md", "h"]]));
    }

    #[test]
    fn extraction_waits_until_the_first_round() {
        let (_t, a) = db();
        assert!(!extraction_waits(&a).unwrap(), "sync off: no wait");
        enable(&a).unwrap();
        assert!(extraction_waits(&a).unwrap());
        mark_bootstrapped(&a).unwrap();
        assert!(!extraction_waits(&a).unwrap());
        disable(&a).unwrap();
        enable(&a).unwrap();
        assert!(extraction_waits(&a).unwrap(), "turning sync on again reads the others first again");
    }
}
