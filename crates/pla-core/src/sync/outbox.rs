//! The outbox: SQLite triggers (migrations 012 and 016) record every change to a synced column of
//! `task`, `metric_record`, `routine`, `rejection` and `memory_inbox` while sync is on, so no module has to remember to log
//! its writes (spec §9.4-5). Applying another device's entries runs muted, so it is not logged back.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};

/// The tables whose rows travel between devices.
pub const SYNCED_TABLES: [&str; 5] = ["task", "metric_record", "routine", "rejection", "memory_inbox"];

/// A synced table's key column and the columns that travel (as migration 012's triggers record
/// them; `block` stands for `block_id` and carries the block's signature). Columns read from a log
/// are checked against this list before they reach SQL.
pub fn synced_columns(tbl: &str) -> Option<(&'static str, &'static [&'static str])> {
    match tbl {
        "task" => Some((
            "task_id",
            &[
                "title",
                "details",
                "date",
                "time",
                "notify_at",
                "status",
                "origin",
                "block",
                "item_signature",
                "user_modified",
                "completed_at",
                "created_at",
                "updated_at",
                "routine_id",
                "routine_date",
                "superseded_by",
            ],
        )),
        "metric_record" => Some(("metric_id", &["type", "value_json", "unit", "date", "origin", "block", "item_signature", "user_modified", "created_at"])),
        "routine" => Some(("routine_id", &["title", "days_json", "paused", "origin", "block", "item_signature", "user_modified", "created_at", "updated_at"])),
        "rejection" => Some(("rejection_id", &["block", "item_signature", "rejected_at"])),
        "memory_inbox" => Some(("proposal_id", &["changes_json", "created_at"])),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Upsert,
    Delete,
}

impl Op {
    pub fn as_str(self) -> &'static str {
        match self {
            Op::Upsert => "upsert",
            Op::Delete => "delete",
        }
    }

    pub fn parse(s: &str) -> Option<Op> {
        match s {
            "upsert" => Some(Op::Upsert),
            "delete" => Some(Op::Delete),
            _ => None,
        }
    }
}

/// One recorded change: `fields` maps a column to a one-element array with its new value.
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxRow {
    pub seq: i64,
    pub tbl: String,
    pub row_id: String,
    pub op: Op,
    pub fields: Map<String, Value>,
    /// When the change was made (UTC, RFC 3339 with milliseconds).
    pub at: String,
}

pub fn set_enabled(conn: &Connection, on: bool) -> rusqlite::Result<()> {
    if on {
        conn.execute("INSERT OR IGNORE INTO sync_state (key, value) VALUES ('enabled', '1')", [])?;
    } else {
        conn.execute("DELETE FROM sync_state WHERE key = 'enabled'", [])?;
    }
    Ok(())
}

pub fn is_enabled(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM sync_state WHERE key = 'enabled')", [], |r| r.get(0))
}

/// Runs `f` with the triggers silenced, as one step: the `muted` row exists only inside this
/// savepoint, so other connections never see it and an error leaves nothing behind.
/// Whether this device has a change of `row` in the outbox, not yet in its log.
pub(crate) fn has_pending_row(conn: &Connection, tbl: &str, row: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM sync_outbox WHERE tbl = ?1 AND row_id = ?2)", [tbl, row], |r| r.get(0))
}

pub fn with_muted<T, E: From<rusqlite::Error>>(conn: &Connection, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    crate::db::atomically(conn, "sync_muted", || {
        conn.execute("INSERT OR REPLACE INTO sync_state (key, value) VALUES ('muted', '1')", [])?;
        let out = f()?;
        conn.execute("DELETE FROM sync_state WHERE key = 'muted'", [])?;
        Ok(out)
    })
}

/// Records `column`'s value once more though it did not change (the triggers record changes only),
/// so it gets a new clock and beats what another device set before this.
pub(crate) fn say_again(conn: &Connection, tbl: &str, row: &str, column: &str, value: &str) -> rusqlite::Result<()> {
    if !is_enabled(conn)? {
        return Ok(());
    }
    let fields = serde_json::json!({ column: [value] }).to_string();
    conn.execute(
        "INSERT INTO sync_outbox (tbl, row_id, op, fields_json, at) VALUES (?1, ?2, 'upsert', ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![tbl, row, fields],
    )?;
    Ok(())
}

/// The oldest `limit` changes not yet written to the log, in order.
pub fn pending(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<OutboxRow>> {
    let mut st = conn.prepare("SELECT seq, tbl, row_id, op, fields_json, at FROM sync_outbox ORDER BY seq LIMIT ?1")?;
    let rows = st.query_map([limit as i64], |r| {
        let op: String = r.get(3)?;
        let fields: String = r.get(4)?;
        Ok(OutboxRow {
            seq: r.get(0)?,
            tbl: r.get(1)?,
            row_id: r.get(2)?,
            op: Op::parse(&op).unwrap_or(Op::Upsert),
            fields: serde_json::from_str(&fields).unwrap_or_default(),
            at: r.get(5)?,
        })
    })?;
    rows.collect()
}

/// Removes the changes up to and including `seq` (they are in the log now).
pub fn remove_through(conn: &Connection, seq: i64) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM sync_outbox WHERE seq <= ?1", params![seq])?;
    Ok(())
}

pub fn state(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM sync_state WHERE key = ?1", [key], |r| r.get(0)).optional()
}

pub fn set_state(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT OR REPLACE INTO sync_state (key, value) VALUES (?1, ?2)", params![key, value])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::reminders::mark_notified;
    use crate::tasks::{add_task, delete_task, edit_task, set_done, TaskInput};
    use chrono::{DateTime, FixedOffset};
    use serde_json::json;

    fn now() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-12-21T10:00:00+03:00").unwrap()
    }

    fn setup(on: bool) -> (tempfile::TempDir, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(tmp.path()).unwrap().pla;
        set_enabled(&conn, on).unwrap();
        (tmp, conn)
    }

    fn input(title: &str) -> TaskInput {
        TaskInput { title: title.into(), date: Some("2026-12-22".into()), time: Some("09:30".into()), remind: Some(true), ..Default::default() }
    }

    fn drain(conn: &Connection) -> Vec<OutboxRow> {
        let rows = pending(conn, 1000).unwrap();
        if let Some(last) = rows.last() {
            remove_through(conn, last.seq).unwrap();
        }
        rows
    }

    #[test]
    fn disabled_sync_writes_nothing() {
        let (_tmp, conn) = setup(false);
        let id = add_task(&conn, &input("Ara"), now()).unwrap();
        set_done(&conn, &id, true, now()).unwrap();
        assert!(pending(&conn, 10).unwrap().is_empty());
        assert!(!is_enabled(&conn).unwrap());
    }

    #[test]
    fn insert_logs_all_synced_fields() {
        let (_tmp, conn) = setup(true);
        let id = add_task(&conn, &input("Ara"), now()).unwrap();
        let rows = drain(&conn);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!((row.tbl.as_str(), row.row_id.as_str(), row.op), ("task", id.as_str(), Op::Upsert));
        assert_eq!(row.fields["title"], json!(["Ara"]));
        assert_eq!(row.fields["status"], json!(["open"]));
        assert_eq!(row.fields["block"], json!([null]));
        let logged: Vec<&str> = row.fields.keys().map(String::as_str).collect();
        assert_eq!(logged, synced_columns("task").unwrap().1, "the triggers and synced_columns agree");
        assert!(!row.fields.contains_key("notified_at") && !row.fields.contains_key("source_missing"));
    }

    #[test]
    fn update_logs_only_changed_fields() {
        let (_tmp, conn) = setup(true);
        let id = add_task(&conn, &input("Ara"), now()).unwrap();
        drain(&conn);
        conn.execute("UPDATE task SET title = 'Annemi ara' WHERE task_id = ?1", [&id]).unwrap();
        let rows = drain(&conn);
        assert_eq!(rows.len(), 1);
        assert_eq!(Value::Object(rows[0].fields.clone()), json!({"title": ["Annemi ara"]}));
    }

    #[test]
    fn user_actions_log_their_fields() {
        let (_tmp, conn) = setup(true);
        let id = add_task(&conn, &input("Ara"), now()).unwrap();
        drain(&conn);
        let later = now() + chrono::TimeDelta::hours(1);
        set_done(&conn, &id, true, later).unwrap();
        let fields = &drain(&conn)[0].fields;
        assert_eq!(fields["status"], json!(["done"]));
        assert!(fields.contains_key("completed_at") && fields.contains_key("updated_at"));
        edit_task(&conn, &id, &TaskInput { details: Some("akşam".into()), ..input("Ara") }, now()).unwrap();
        assert_eq!(drain(&conn)[0].fields["details"], json!(["akşam"]));
    }

    #[test]
    fn field_set_to_null_is_kept() {
        let (_tmp, conn) = setup(true);
        let id = add_task(&conn, &TaskInput { details: Some("x".into()), ..input("Ara") }, now()).unwrap();
        drain(&conn);
        conn.execute("UPDATE task SET details = NULL WHERE task_id = ?1", [&id]).unwrap();
        assert_eq!(Value::Object(drain(&conn)[0].fields.clone()), json!({"details": [null]}));
    }

    #[test]
    fn local_only_columns_are_not_logged() {
        let (_tmp, conn) = setup(true);
        let id = add_task(&conn, &input("Ara"), now()).unwrap();
        drain(&conn);
        let shown: String = conn.query_row("SELECT notify_at FROM task WHERE task_id = ?1", [&id], |r| r.get(0)).unwrap();
        mark_notified(&conn, &id, &shown, now()).unwrap();
        conn.execute("UPDATE task SET source_missing = 1, reminder_seen_at = 'x' WHERE task_id = ?1", [&id]).unwrap();
        let notified: Option<String> = conn.query_row("SELECT notified_at FROM task WHERE task_id = ?1", [&id], |r| r.get(0)).unwrap();
        assert!(notified.is_some(), "the reminder was marked shown");
        assert!(pending(&conn, 10).unwrap().is_empty());
    }

    #[test]
    fn block_is_logged_by_signature() {
        let (_tmp, conn) = setup(true);
        conn.execute(
            "INSERT INTO block (block_id, note_path, position, text_hash, first_seen_at, last_seen_at) VALUES ('b1', 'daily/2026-12-21.md', 0, 'h1', 'x', 'x')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO metric_record (metric_id, type, value_json, date, origin, block_id, created_at) VALUES ('m1', 'water', '{\"liters\":2}', '2026-12-21', 'extracted', 'b1', 'x')",
            [],
        )
        .unwrap();
        let rows = drain(&conn);
        assert_eq!(rows[0].tbl, "metric_record");
        assert_eq!(rows[0].fields["block"], json!([["daily/2026-12-21.md", "h1"]]));
        assert_eq!(rows[0].fields["value_json"], json!(["{\"liters\":2}"]), "stored JSON text travels as text");
    }

    #[test]
    fn delete_is_logged() {
        let (_tmp, conn) = setup(true);
        let id = add_task(&conn, &input("Ara"), now()).unwrap();
        drain(&conn);
        delete_task(&conn, &id, now()).unwrap();
        let rows = drain(&conn);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].op, rows[0].row_id.as_str()), (Op::Delete, id.as_str()));
        assert!(rows[0].fields.is_empty());
    }

    #[test]
    fn muted_connection_writes_no_outbox() {
        let (_tmp, conn) = setup(true);
        let id = with_muted(&conn, || add_task(&conn, &input("Ara"), now())).unwrap();
        assert!(pending(&conn, 10).unwrap().is_empty());
        assert_eq!(state(&conn, "muted").unwrap(), None, "unmuted after");
        set_done(&conn, &id, true, now()).unwrap();
        assert_eq!(pending(&conn, 10).unwrap().len(), 1, "later local changes are logged again");
    }

    #[test]
    fn muted_flag_is_cleared_after_error() {
        let (_tmp, conn) = setup(true);
        let out: rusqlite::Result<()> = with_muted(&conn, || Err(rusqlite::Error::QueryReturnedNoRows));
        assert!(out.is_err());
        assert_eq!(state(&conn, "muted").unwrap(), None);
        add_task(&conn, &input("Ara"), now()).unwrap();
        assert_eq!(pending(&conn, 10).unwrap().len(), 1);
    }

    #[test]
    fn every_synced_table_has_three_triggers() {
        let (_tmp, conn) = setup(true);
        for t in SYNCED_TABLES {
            let n: i64 = conn
                .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND tbl_name = ?1 AND name LIKE 'sync_%'", [t], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 3, "{t}");
        }
    }
}
