//! Applying the other devices' log entries (spec §9.3, §9.4-1; MOB-SYN-002, -009).
//!
//! Each field is written only when the entry's clock is newer than the last write to that field
//! (`sync_field_clock`), so entries may arrive in any order and twice. A deletion leaves a tombstone
//! that no edit, older or newer, brings back. A block travels as its signature and is looked up
//! here; an entry whose block (or referenced routine) is not on this device yet waits in
//! `sync_pending` and is tried again by `retry_pending`. Everything runs muted: applied changes are
//! not logged back.

use std::collections::HashSet;

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, ErrorCode, OptionalExtension};
use serde_json::Value;

use super::hlc::{Clock, Hlc};
use super::log::{record_clocks, Entry, DELETED_FIELD};
use super::outbox::{self, synced_columns, with_muted, Op};
use super::twins::own_signature;
use super::SyncError;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    /// Entries applied now (also those that changed nothing because newer values were here).
    pub applied: usize,
    /// Entries applied before (by event id).
    pub skipped_seen: usize,
    /// Entries left waiting for a block or a row that has not arrived.
    pub pending: usize,
    /// Entries for an unknown table, ignored.
    pub ignored: usize,
    /// Tasks whose reminder another device answered or removed (MOB-SYN-005): cancel their alarms.
    pub cancelled_reminders: Vec<String>,
}

enum Outcome {
    Applied,
    Wait { block: Option<(String, String)> },
    Ignored,
}

/// Applies `entries` (from `log::read_new`) and keeps the clock past every one of them.
pub fn apply(conn: &Connection, clock: &mut Clock, entries: &[Entry], now_ms: u64) -> Result<ApplyReport, SyncError> {
    let mut report = ApplyReport::default();
    let applied_at = time_text(now_ms);
    with_muted(conn, || -> Result<(), SyncError> {
        for e in entries {
            if seen(conn, &e.id)? {
                report.skipped_seen += 1;
                continue;
            }
            clock.observe(&e.hlc, now_ms);
            let outcome = crate::db::atomically(conn, "sync_entry", || apply_one(conn, e, &mut report.cancelled_reminders))?;
            match outcome {
                Outcome::Applied | Outcome::Ignored => {
                    conn.execute("INSERT OR IGNORE INTO sync_applied (event_id, applied_at) VALUES (?1, ?2)", params![e.id, applied_at])?;
                    conn.execute("DELETE FROM sync_pending WHERE event_id = ?1", [&e.id])?;
                    if matches!(outcome, Outcome::Applied) {
                        report.applied += 1;
                    } else {
                        report.ignored += 1;
                    }
                }
                Outcome::Wait { block } => {
                    let (note, hash) = block.unzip();
                    conn.execute(
                        "INSERT INTO sync_pending (event_id, line, block_note, block_hash, queued_at) VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT (event_id) DO UPDATE SET block_note = excluded.block_note, block_hash = excluded.block_hash",
                        params![e.id, e.to_line(), note, hash, applied_at],
                    )?;
                    report.pending += 1;
                }
            }
        }
        outbox::set_state(conn, "hlc", &clock.current().encode())?;
        Ok(())
    })?;
    report.cancelled_reminders.sort();
    report.cancelled_reminders.dedup();
    Ok(report)
}

/// Tries the waiting entries again, oldest clock first (after new notes were indexed, at every
/// sync round).
pub fn retry_pending(conn: &Connection, clock: &mut Clock, now_ms: u64) -> Result<ApplyReport, SyncError> {
    let lines: Vec<String> = conn.prepare("SELECT line FROM sync_pending")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut entries: Vec<Entry> = lines.iter().filter_map(|l| Entry::parse(l)).collect();
    entries.sort_by(|a, b| a.hlc.cmp(&b.hlc));
    apply(conn, clock, &entries, now_ms)
}

fn seen(conn: &Connection, event_id: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM sync_applied WHERE event_id = ?1)", [event_id], |r| r.get(0))
}

fn apply_one(conn: &Connection, e: &Entry, cancelled: &mut Vec<String>) -> Result<Outcome, SyncError> {
    if e.tbl == "claim" {
        let sig: Option<(String, String)> = serde_json::from_str(&e.row).ok();
        if let Some((note, hash)) = sig {
            super::claims::record(conn, &note, &hash, &e.dev, &e.at)?;
        }
        return Ok(Outcome::Applied);
    }
    let Some((key, columns)) = synced_columns(&e.tbl) else { return Ok(Outcome::Ignored) };
    let tombstone = field_clock(conn, &e.tbl, &e.row, DELETED_FIELD)?;
    let local = local_changes(conn, &e.tbl, &e.row)?;
    let exists: bool = conn.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {} WHERE {key} = ?1)", e.tbl), [&e.row], |r| r.get(0))?;
    match e.op {
        Op::Delete => {
            record_clocks(conn, e)?;
            if exists {
                match conn.execute(&format!("DELETE FROM {} WHERE {key} = ?1", e.tbl), [&e.row]) {
                    Ok(_) => {}
                    // Another row still points at it (a routine's days): wait until those go too.
                    Err(err) if is_foreign_key(&err) => return Ok(Outcome::Wait { block: None }),
                    Err(err) => return Err(err.into()),
                }
                if e.tbl == "task" {
                    cancelled.push(e.row.clone());
                }
            }
            Ok(Outcome::Applied)
        }
        Op::Upsert => {
            // A deletion is final, whichever came first (§9.4-6), and so is one made here and not yet logged.
            if tombstone.is_some() || local.deleted {
                return Ok(Outcome::Applied);
            }
            let hlc = e.hlc.encode();
            let mut winners: Vec<(&'static str, SqlValue)> = Vec::new();
            for col in columns.iter().copied() {
                let Some(value) = e.data.get(col).and_then(|v| v.as_array()).and_then(|a| a.first()) else { continue };
                // A change made here and not logged yet gets a later clock when it is: it wins.
                if exists && local.fields.contains(col) {
                    continue;
                }
                if exists && field_clock(conn, &e.tbl, &e.row, col)?.is_some_and(|c| c >= hlc) {
                    continue;
                }
                let sql = if col == "block" {
                    match block_value(conn, value)? {
                        BlockValue::Found(v) => v,
                        BlockValue::Missing(note, hash) => return Ok(Outcome::Wait { block: Some((note, hash)) }),
                    }
                } else {
                    sql_value(value)
                };
                winners.push((col, sql));
            }
            // An extracted item the user rejected on some device does not come back (§9.4-6, user wins).
            if !exists && e.tbl != "rejection" && is_rejected(conn, &winners)? {
                if e.tbl == "task" {
                    bury(conn, &e.row, &hlc)?;
                }
                return Ok(Outcome::Applied);
            }
            // Both devices measured the same thing offline (MOB-SYN-003): one record stays. Two copies
            // of a task are linked once the round is applied (`twins`).
            if !exists {
                match same_item_here(conn, &e.tbl, key, &e.row, &winners)? {
                    Some(Twin::KeepLocal) => return Ok(Outcome::Applied),
                    Some(Twin::TakeRemote(local)) => {
                        conn.execute(&format!("DELETE FROM {} WHERE {key} = ?1", e.tbl), [&local])?;
                    }
                    None => {}
                }
            }
            let written = if exists { update(conn, &e.tbl, key, &e.row, &winners) } else { insert(conn, &e.tbl, key, &e.row, &winners) };
            match written {
                Ok(()) => {}
                // A missing NOT NULL column (an edit of a row whose creation has not arrived) or a
                // routine not here yet: wait.
                Err(err) if is_foreign_key(&err) || is_not_null(&err) => return Ok(Outcome::Wait { block: None }),
                Err(err) => return Err(err.into()),
            }
            record_clocks(conn, e)?;
            // Both devices completed the task: the earliest completion stays (§9.4-6), decided from
            // the whole history, so the order the logs arrive in does not matter.
            if e.tbl == "task" && !local.fields.contains("status") && !local.fields.contains("completed_at") {
                settle_completion(conn, &e.row)?;
            }
            if e.tbl == "rejection" && !exists {
                cancelled.extend(remove_rejected(conn, &winners, &hlc, &e.dev)?);
            }
            if e.tbl == "task" {
                let status = winners.iter().find(|(c, _)| *c == "status").map(|(_, v)| v);
                if matches!(status, Some(SqlValue::Text(s)) if s != "open") {
                    cancelled.push(e.row.clone());
                }
            }
            Ok(Outcome::Applied)
        }
    }
}

/// Sets a done task's `completed_at` to the earliest completion recorded since its last reopening
/// (`sync_completion`, filled by `record_clocks` from this device's and the others' entries); an
/// open task has none. Every device holds the same history in the end, so all reach the same time.
pub(crate) fn settle_completion(conn: &Connection, task_id: &str) -> rusqlite::Result<()> {
    let status: Option<String> = conn.query_row("SELECT status FROM task WHERE task_id = ?1", [task_id], |r| r.get(0)).optional()?;
    match status.as_deref() {
        Some("open") => {
            conn.execute("UPDATE task SET completed_at = NULL WHERE task_id = ?1 AND completed_at IS NOT NULL", [task_id])?;
        }
        Some("done") => {
            let mut st = conn.prepare_cached(
                "SELECT completed_at FROM sync_completion WHERE task_id = ?1 AND completed_at IS NOT NULL
                 AND hlc > COALESCE((SELECT MAX(hlc) FROM sync_completion WHERE task_id = ?1 AND completed_at IS NULL), '')",
            )?;
            let times: Vec<String> = st.query_map([task_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
            let instant = |s: &String| chrono::DateTime::parse_from_rfc3339(s).ok();
            let earliest = times.iter().min_by(|a, b| match (instant(a), instant(b)) {
                (Some(x), Some(y)) => x.cmp(&y).then_with(|| a.cmp(b)),
                _ => a.cmp(b),
            });
            if let Some(t) = earliest {
                conn.execute("UPDATE task SET completed_at = ?1 WHERE task_id = ?2 AND completed_at IS NOT ?1", params![t, task_id])?;
            }
        }
        _ => {}
    }
    Ok(())
}

enum Twin {
    KeepLocal,
    /// The local copy (its id) gives way.
    TakeRemote(String),
}

/// An extracted measurement here with the incoming one's block, signature and date, under another id.
/// Every device keeps the copy with the smaller id, so all end with the same one.
fn same_item_here(conn: &Connection, tbl: &str, key: &str, row: &str, winners: &[(&str, SqlValue)]) -> rusqlite::Result<Option<Twin>> {
    if tbl != "metric_record" {
        return Ok(None);
    }
    let origin = winners.iter().find(|(c, _)| *c == "origin");
    if !matches!(origin, Some((_, SqlValue::Text(o))) if o == "extracted") {
        return Ok(None);
    }
    let Some((block, signature)) = block_and_signature(winners) else { return Ok(None) };
    let date = winners.iter().find(|(c, _)| *c == "date").map_or(SqlValue::Null, |(_, v)| v.clone());
    let local: Option<String> = conn
        .query_row(
            &format!(
                "SELECT {key} FROM {tbl} WHERE block_id = ?1 AND item_signature = ?2 AND origin = 'extracted' AND date IS ?3 AND {key} <> ?4 ORDER BY {key} LIMIT 1"
            ),
            params![block, signature, date, row],
            |r| r.get(0),
        )
        .optional()?;
    Ok(local.map(|local| if local.as_str() < row { Twin::KeepLocal } else { Twin::TakeRemote(local) }))
}

/// The block and item signature an incoming row would have.
fn block_and_signature<'a>(winners: &'a [(&str, SqlValue)]) -> Option<(&'a str, &'a str)> {
    let get = |name: &str| match winners.iter().find(|(c, _)| *c == name) {
        Some((_, SqlValue::Text(s))) => Some(s.as_str()),
        _ => None,
    };
    Some((get("block")?, get("item_signature")?))
}

fn is_rejected(conn: &Connection, winners: &[(&str, SqlValue)]) -> rusqlite::Result<bool> {
    let origin = winners.iter().find(|(c, _)| *c == "origin");
    if !matches!(origin, Some((_, SqlValue::Text(o))) if o == "extracted") {
        return Ok(false);
    }
    let Some((block, signature)) = block_and_signature(winners) else { return Ok(false) };
    let signature = own_signature(signature);
    conn.query_row("SELECT EXISTS (SELECT 1 FROM rejection WHERE block_id = ?1 AND item_signature = ?2)", [block, signature], |r| r.get(0))
}

/// A rejection arrived from `device`: extracted items of that block and signature made here go, as they
/// would have if the user had rejected them on this device. What `device` made itself it knew, and
/// deletes with an entry of its own; the same when one device gave two tasks this title ("İlaç al" at
/// 9 and at 21), where only that entry says which one is meant. Returns the tasks removed.
fn remove_rejected(conn: &Connection, winners: &[(&str, SqlValue)], hlc: &str, device: &str) -> rusqlite::Result<Vec<String>> {
    let Some((block, signature)) = block_and_signature(winners) else { return Ok(Vec::new()) };
    let mut tasks: Vec<(String, String, Option<String>)> = conn
        .prepare(
            "SELECT task_id, item_signature, (SELECT hlc FROM sync_field_clock WHERE tbl = 'task' AND row_id = task_id AND field = 'created_at')
             FROM task WHERE block_id = ?1 AND item_signature IS NOT NULL AND origin = 'extracted'",
        )?
        .query_map([block], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<String>>(2)?.and_then(|c| Hlc::decode(&c)).map(|c| c.device))))?
        .collect::<Result<_, _>>()?;
    tasks.retain(|(_, s, _)| own_signature(s) == signature);
    let meant = |maker: &Option<String>| maker.as_deref() != Some(device) && tasks.iter().filter(|(.., m)| m == maker).count() == 1;
    let gone: Vec<String> = tasks.iter().filter(|(.., maker)| meant(maker)).map(|(id, ..)| id.clone()).collect();
    for id in &gone {
        conn.execute("DELETE FROM task WHERE task_id = ?1", [id])?;
        bury(conn, id, hlc)?;
    }
    conn.execute("DELETE FROM metric_record WHERE block_id = ?1 AND item_signature = ?2 AND origin = 'extracted'", [block, signature])?;
    Ok(gone)
}

/// Leaves a tombstone for a task a rejection keeps out: a later change of it, made by a device that
/// had not read the rejection, finds nothing to do instead of waiting for the task for ever, and a
/// copy linked to it is not left hidden (`twins`).
fn bury(conn: &Connection, task_id: &str, hlc: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT OR IGNORE INTO sync_field_clock (tbl, row_id, field, hlc) VALUES ('task', ?1, ?2, ?3)", [task_id, DELETED_FIELD, hlc])?;
    Ok(())
}

fn update(conn: &Connection, tbl: &str, key: &str, row: &str, winners: &[(&str, SqlValue)]) -> rusqlite::Result<()> {
    if winners.is_empty() {
        return Ok(());
    }
    let sets: Vec<String> = winners.iter().enumerate().map(|(i, (c, _))| format!("{} = ?{}", column(c), i + 2)).collect();
    let sql = format!("UPDATE {tbl} SET {} WHERE {key} = ?1", sets.join(", "));
    let values = std::iter::once(SqlValue::Text(row.to_owned())).chain(winners.iter().map(|(_, v)| v.clone()));
    conn.execute(&sql, params_from_iter(values))?;
    Ok(())
}

fn insert(conn: &Connection, tbl: &str, key: &str, row: &str, winners: &[(&str, SqlValue)]) -> rusqlite::Result<()> {
    let names: Vec<&str> = std::iter::once(key).chain(winners.iter().map(|(c, _)| column(c))).collect();
    let marks: Vec<String> = (1..=names.len()).map(|i| format!("?{i}")).collect();
    // Two devices rejecting the same item make two rejections of one block and signature: one is enough.
    let or_ignore = if tbl == "rejection" { " OR IGNORE" } else { "" };
    let sql = format!("INSERT{or_ignore} INTO {tbl} ({}) VALUES ({})", names.join(", "), marks.join(", "));
    let values = std::iter::once(SqlValue::Text(row.to_owned())).chain(winners.iter().map(|(_, v)| v.clone()));
    conn.execute(&sql, params_from_iter(values))?;
    Ok(())
}

fn column(field: &str) -> &str {
    if field == "block" {
        "block_id"
    } else {
        field
    }
}

fn field_clock(conn: &Connection, tbl: &str, row: &str, field: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT hlc FROM sync_field_clock WHERE tbl = ?1 AND row_id = ?2 AND field = ?3", params![tbl, row, field], |r| r.get(0)).optional()
}

/// What this device changed in a row and has not written to its log yet.
#[derive(Default)]
struct LocalChanges {
    fields: HashSet<String>,
    deleted: bool,
}

fn local_changes(conn: &Connection, tbl: &str, row: &str) -> rusqlite::Result<LocalChanges> {
    let mut out = LocalChanges::default();
    let mut st = conn.prepare_cached("SELECT op, fields_json FROM sync_outbox WHERE tbl = ?1 AND row_id = ?2")?;
    let rows = st.query_map(params![tbl, row], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for r in rows {
        let (op, fields) = r?;
        if op == "delete" {
            out.deleted = true;
        }
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&fields) {
            out.fields.extend(map.into_iter().map(|(k, _)| k));
        }
    }
    Ok(out)
}

enum BlockValue {
    Found(SqlValue),
    Missing(String, String),
}

/// The local block with the signature `[note_path, text_hash]` (a present one first), or `null`.
fn block_value(conn: &Connection, value: &Value) -> rusqlite::Result<BlockValue> {
    let Some([note, hash]) = value.as_array().map(Vec::as_slice) else { return Ok(BlockValue::Found(SqlValue::Null)) };
    let (Some(note), Some(hash)) = (note.as_str(), hash.as_str()) else { return Ok(BlockValue::Found(SqlValue::Null)) };
    let local: Option<String> = conn
        .query_row("SELECT block_id FROM block WHERE note_path = ?1 AND text_hash = ?2 ORDER BY missing, last_seen_at DESC LIMIT 1", params![note, hash], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(match local {
        Some(id) => BlockValue::Found(SqlValue::Text(id)),
        None => BlockValue::Missing(note.to_owned(), hash.to_owned()),
    })
}

fn sql_value(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        Value::Number(n) => n.as_i64().map(SqlValue::Integer).or_else(|| n.as_f64().map(SqlValue::Real)).unwrap_or(SqlValue::Null),
        Value::String(s) => SqlValue::Text(s.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

fn is_foreign_key(err: &rusqlite::Error) -> bool {
    matches!(err, rusqlite::Error::SqliteFailure(e, _) if e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY)
}

fn is_not_null(err: &rusqlite::Error) -> bool {
    matches!(err, rusqlite::Error::SqliteFailure(e, _) if e.code == ErrorCode::ConstraintViolation && e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_NOTNULL)
}

pub(super) fn time_text(now_ms: u64) -> String {
    chrono::DateTime::from_timestamp_millis(now_ms as i64).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::sync::log::{advance_cursors, flush, load_clock, read_new};
    use crate::sync::outbox::{pending, set_enabled};
    use crate::tasks::{add_task, delete_task, edit_task, set_done, TaskInput};
    use chrono::{DateTime, FixedOffset, TimeDelta};
    use std::path::Path;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const T0: u64 = 1_766_300_000_000;

    struct Dev {
        _data: tempfile::TempDir,
        id: &'static str,
        conn: Connection,
    }

    fn device(id: &'static str) -> Dev {
        let data = tempfile::tempdir().unwrap();
        let conn = open_databases(data.path()).unwrap().pla;
        set_enabled(&conn, true).unwrap();
        Dev { _data: data, id, conn }
    }

    fn at(minutes: i64) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-12-21T10:00:00+03:00").unwrap() + TimeDelta::minutes(minutes)
    }

    /// `from` writes its log; `to` reads and applies everything new.
    fn send(vault: &Path, from: &Dev, to: &Dev, now_ms: u64) -> ApplyReport {
        flush(&from.conn, vault, from.id, now_ms).unwrap();
        sync_in(vault, to, now_ms)
    }

    fn sync_in(vault: &Path, to: &Dev, now_ms: u64) -> ApplyReport {
        let batch = read_new(&to.conn, vault, to.id).unwrap();
        let mut clock = load_clock(&to.conn, to.id).unwrap();
        let report = apply(&to.conn, &mut clock, &batch.entries, now_ms).unwrap();
        advance_cursors(&to.conn, &batch.cursors).unwrap();
        report
    }

    fn input(title: &str) -> TaskInput {
        TaskInput { title: title.into(), date: Some("2026-12-22".into()), time: Some("09:30".into()), remind: Some(true), ..Default::default() }
    }

    fn task(conn: &Connection, id: &str) -> Option<(String, Option<String>, String)> {
        conn.query_row("SELECT title, details, status FROM task WHERE task_id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().unwrap()
    }

    fn add_block(conn: &Connection, id: &str, note: &str, hash: &str) {
        conn.execute(
            "INSERT INTO block (block_id, note_path, position, text_hash, first_seen_at, last_seen_at) VALUES (?1, ?2, 0, ?3, 'x', 'x')",
            params![id, note, hash],
        )
        .unwrap();
    }

    #[test]
    fn remote_task_appears_locally() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &TaskInput { details: Some("akşam".into()), ..input("Annemi ara") }, at(0)).unwrap();
        let report = send(vault.path(), &a, &b, T0);
        assert_eq!(report.applied, 1);
        assert_eq!(task(&b.conn, &id), Some(("Annemi ara".into(), Some("akşam".into()), "open".into())));
        let notify: Option<String> = b.conn.query_row("SELECT notify_at FROM task WHERE task_id = ?1", [&id], |r| r.get(0)).unwrap();
        assert!(notify.is_some(), "the reminder came along");
    }

    #[test]
    fn applying_remote_entry_does_not_echo() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        assert!(pending(&b.conn, 10).unwrap().is_empty());
        assert_eq!(outbox::state(&b.conn, "muted").unwrap(), None);
    }

    #[test]
    fn applied_event_is_skipped() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        flush(&a.conn, vault.path(), A, T0).unwrap();
        let entries = read_new(&b.conn, vault.path(), B).unwrap().entries;
        let mut clock = load_clock(&b.conn, B).unwrap();
        apply(&b.conn, &mut clock, &entries, T0).unwrap();
        b.conn.execute("UPDATE task SET title = 'yerel' WHERE task_id = ?1", [&id]).unwrap();
        let again = apply(&b.conn, &mut clock, &entries, T0).unwrap();
        assert_eq!((again.applied, again.skipped_seen), (0, 1));
        assert_eq!(task(&b.conn, &id).unwrap().0, "yerel");
    }

    #[test]
    fn newer_field_wins_older_is_ignored() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        // B renames first (older clock), A renames later; both logs meet.
        b.conn.execute("UPDATE task SET title = 'B adı' WHERE task_id = ?1", [&id]).unwrap();
        flush(&b.conn, vault.path(), B, T0 + 1_000).unwrap();
        a.conn.execute("UPDATE task SET title = 'A adı' WHERE task_id = ?1", [&id]).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 2_000).unwrap();
        sync_in(vault.path(), &a, T0 + 3_000);
        sync_in(vault.path(), &b, T0 + 3_000);
        assert_eq!(task(&a.conn, &id).unwrap().0, "A adı");
        assert_eq!(task(&b.conn, &id).unwrap().0, "A adı");
    }

    #[test]
    fn different_fields_merge() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        a.conn.execute("UPDATE task SET title = 'Yeni ad' WHERE task_id = ?1", [&id]).unwrap();
        b.conn.execute("UPDATE task SET details = 'not' WHERE task_id = ?1", [&id]).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        flush(&b.conn, vault.path(), B, T0 + 1_000).unwrap();
        sync_in(vault.path(), &a, T0 + 2_000);
        sync_in(vault.path(), &b, T0 + 2_000);
        let want = Some(("Yeni ad".to_owned(), Some("not".to_owned()), "open".to_owned()));
        assert_eq!(task(&a.conn, &id), want);
        assert_eq!(task(&b.conn, &id), want);
    }

    #[test]
    fn local_unflushed_edit_wins_over_an_older_remote_one() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        a.conn.execute("UPDATE task SET title = 'A adı' WHERE task_id = ?1", [&id]).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        // B edits before it has read A's entry, and applies before writing its own log.
        b.conn.execute("UPDATE task SET title = 'B adı' WHERE task_id = ?1", [&id]).unwrap();
        sync_in(vault.path(), &b, T0 + 2_000);
        assert_eq!(task(&b.conn, &id).unwrap().0, "B adı");
        flush(&b.conn, vault.path(), B, T0 + 2_000).unwrap();
        sync_in(vault.path(), &a, T0 + 3_000);
        assert_eq!(task(&a.conn, &id).unwrap().0, "B adı", "both end on the same value");
    }

    #[test]
    fn delete_beats_older_and_newer_edit() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        delete_task(&a.conn, &id, at(1)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        edit_task(&b.conn, &id, &input("Düzenlendi"), at(2)).unwrap();
        flush(&b.conn, vault.path(), B, T0 + 5_000).unwrap();
        let report = sync_in(vault.path(), &b, T0 + 6_000);
        assert_eq!(report.cancelled_reminders, vec![id.clone()]);
        sync_in(vault.path(), &a, T0 + 6_000);
        assert_eq!(task(&a.conn, &id), None);
        assert_eq!(task(&b.conn, &id), None);
    }

    #[test]
    fn remote_completion_lists_the_reminder_to_cancel() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        set_done(&a.conn, &id, true, at(5)).unwrap();
        let report = send(vault.path(), &a, &b, T0 + 1_000);
        assert_eq!(report.cancelled_reminders, vec![id.clone()]);
        assert_eq!(task(&b.conn, &id).unwrap().2, "done");
    }

    #[test]
    fn entry_for_unknown_block_waits_in_pending() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        add_block(&a.conn, "ba", "daily/2026-12-21.md", "h1");
        a.conn
            .execute(
                "INSERT INTO metric_record (metric_id, type, value_json, date, origin, block_id, created_at) VALUES ('m1', 'water', '{\"liters\":2}', '2026-12-21', 'extracted', 'ba', 'x')",
                [],
            )
            .unwrap();
        let report = send(vault.path(), &a, &b, T0);
        assert_eq!((report.applied, report.pending), (0, 1));
        let waiting: (String, String) = b.conn.query_row("SELECT block_note, block_hash FROM sync_pending", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(waiting, ("daily/2026-12-21.md".into(), "h1".into()));
        // The note arrives and is indexed under B's own block id.
        add_block(&b.conn, "bb", "daily/2026-12-21.md", "h1");
        let mut clock = load_clock(&b.conn, B).unwrap();
        let retried = retry_pending(&b.conn, &mut clock, T0 + 1_000).unwrap();
        assert_eq!((retried.applied, retried.pending), (1, 0));
        let block: String = b.conn.query_row("SELECT block_id FROM metric_record WHERE metric_id = 'm1'", [], |r| r.get(0)).unwrap();
        assert_eq!(block, "bb");
        let left: i64 = b.conn.query_row("SELECT count(*) FROM sync_pending", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn an_edit_of_a_row_not_here_yet_waits() {
        let (a, b) = (device(A), device(B));
        let vault = tempfile::tempdir().unwrap();
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        flush(&a.conn, vault.path(), A, T0).unwrap();
        a.conn.execute("UPDATE task SET title = 'Yeni' WHERE task_id = ?1", [&id]).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        // B sees only the edit first (e.g. the creation is in an entry it must wait for).
        let entries = read_new(&b.conn, vault.path(), B).unwrap().entries;
        let mut clock = load_clock(&b.conn, B).unwrap();
        let r = apply(&b.conn, &mut clock, &entries[1..], T0 + 2_000).unwrap();
        assert_eq!(r.pending, 1);
        apply(&b.conn, &mut clock, &entries[..1], T0 + 2_000).unwrap();
        retry_pending(&b.conn, &mut clock, T0 + 2_000).unwrap();
        assert_eq!(task(&b.conn, &id).unwrap().0, "Yeni");
    }

    #[test]
    fn same_rejection_on_both_devices_stays_one() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        for d in [&a, &b] {
            add_block(&d.conn, "blk", "n.md", "h");
            d.conn.execute("INSERT INTO rejection (rejection_id, block_id, item_signature, rejected_at) VALUES (?1, 'blk', 'sig', 'x')", [d.id]).unwrap();
        }
        let report = send(vault.path(), &a, &b, T0);
        assert_eq!(report.applied, 1);
        let n: i64 = b.conn.query_row("SELECT count(*) FROM rejection", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn complete_beats_snooze() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        set_done(&a.conn, &id, true, at(1)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        // B snoozes later, before A's completion reaches it.
        crate::reminders::snooze(&b.conn, &id, at(2)).unwrap();
        flush(&b.conn, vault.path(), B, T0 + 5_000).unwrap();
        let at_b = sync_in(vault.path(), &b, T0 + 6_000);
        sync_in(vault.path(), &a, T0 + 6_000);
        assert_eq!(at_b.cancelled_reminders, vec![id.clone()]);
        assert_eq!(task(&a.conn, &id).unwrap().2, "done");
        assert_eq!(task(&b.conn, &id).unwrap().2, "done");
    }

    #[test]
    fn double_complete_keeps_earliest_completed_at() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        // B completed first but logs first with the older clock; A completed later with a later clock.
        set_done(&b.conn, &id, true, at(5)).unwrap();
        flush(&b.conn, vault.path(), B, T0 + 1_000).unwrap();
        set_done(&a.conn, &id, true, at(10)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 5_000).unwrap();
        sync_in(vault.path(), &a, T0 + 6_000);
        sync_in(vault.path(), &b, T0 + 6_000);
        let completed = |c: &Connection| -> String { c.query_row("SELECT completed_at FROM task WHERE task_id = ?1", [&id], |r| r.get(0)).unwrap() };
        assert_eq!(completed(&a.conn), at(5).to_rfc3339());
        assert_eq!(completed(&b.conn), at(5).to_rfc3339());
    }

    #[test]
    fn a_completion_of_a_done_task_beats_a_reopening_made_before_it() {
        // Found on the owner's devices: A reopened the task, and B, where it was still done, was told
        // "Done" once more by an old notification. The later word is "done".
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        set_done(&a.conn, &id, true, at(1)).unwrap();
        send(vault.path(), &a, &b, T0 + 1_000);
        set_done(&a.conn, &id, false, at(2)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 2_000).unwrap();
        set_done(&b.conn, &id, true, at(3)).unwrap();
        flush(&b.conn, vault.path(), B, T0 + 3_000).unwrap();
        sync_in(vault.path(), &a, T0 + 4_000);
        sync_in(vault.path(), &b, T0 + 4_000);
        for conn in [&a.conn, &b.conn] {
            let row: (String, Option<String>) =
                conn.query_row("SELECT status, completed_at FROM task WHERE task_id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            assert_eq!(row, ("done".to_owned(), Some(at(3).to_rfc3339())));
        }
    }

    #[test]
    fn earliest_completion_does_not_depend_on_arrival_order() {
        // found by tests/sync_properties.rs: a reopening between completions, logs arriving in another order
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        set_done(&a.conn, &id, true, at(1)).unwrap();
        set_done(&a.conn, &id, false, at(2)).unwrap();
        set_done(&a.conn, &id, true, at(8)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        set_done(&b.conn, &id, true, at(5)).unwrap(); // B never saw the reopening
        flush(&b.conn, vault.path(), B, T0 + 2_000).unwrap();
        sync_in(vault.path(), &a, T0 + 3_000);
        sync_in(vault.path(), &b, T0 + 3_000);
        let completed = |c: &Connection| -> String { c.query_row("SELECT completed_at FROM task WHERE task_id = ?1", [&id], |r| r.get(0)).unwrap() };
        assert_eq!(completed(&a.conn), at(5).to_rfc3339(), "the completion at 1 was undone");
        assert_eq!(completed(&b.conn), at(5).to_rfc3339());
    }

    #[test]
    fn a_completion_flushed_in_an_earlier_batch_still_settles() {
        // found by tests/sync_properties.rs: more than one flush batch while offline
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        let id = add_task(&a.conn, &input("Ara"), at(0)).unwrap();
        send(vault.path(), &a, &b, T0);
        set_done(&a.conn, &id, true, at(1)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        set_done(&a.conn, &id, true, at(9)).unwrap();
        for i in 0..600 {
            add_task(&a.conn, &input(&format!("dolgu {i}")), at(9)).unwrap();
        }
        edit_task(&a.conn, &id, &input("Ara (yeni)"), at(9)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 2_000).unwrap();
        let completed: String = a.conn.query_row("SELECT completed_at FROM task WHERE task_id = ?1", [&id], |r| r.get(0)).unwrap();
        assert_eq!(completed, at(1).to_rfc3339(), "the earlier completion still stands");
    }

    #[test]
    fn rejection_beats_reextraction() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        // Both devices extracted the same item offline, each under its own id.
        for (d, task_id) in [(&a, "ta"), (&b, "tb")] {
            add_block(&d.conn, "blk", "n.md", "h");
            d.conn
                .execute(
                    "INSERT INTO task (task_id, title, status, origin, block_id, item_signature, created_at, updated_at) VALUES (?1, 'Ara', 'open', 'extracted', 'blk', 'sig', 'x', 'x')",
                    [task_id],
                )
                .unwrap();
        }
        // The user rejects it on A.
        crate::pipeline::items::reject_item(&a.conn, &crate::pipeline::items::ItemRef::Task("ta".into()), at(1)).unwrap();
        flush(&a.conn, vault.path(), A, T0 + 1_000).unwrap();
        flush(&b.conn, vault.path(), B, T0 + 1_000).unwrap();
        let at_b = sync_in(vault.path(), &b, T0 + 2_000);
        sync_in(vault.path(), &a, T0 + 2_000);
        let count = |c: &Connection, t: &str| -> i64 { c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0)).unwrap() };
        assert_eq!((count(&a.conn, "task"), count(&b.conn, "task")), (0, 0), "B's own copy went, and A did not take it");
        assert_eq!((count(&a.conn, "rejection"), count(&b.conn, "rejection")), (1, 1));
        assert!(at_b.cancelled_reminders.contains(&"tb".to_owned()));
    }

    #[test]
    fn rejecting_one_of_two_tasks_with_one_title_keeps_the_other() {
        // "İlaç al" at 9 and at 21, both from A's extraction; the user deletes the later one.
        for on_b in [false, true] {
            let vault = tempfile::tempdir().unwrap();
            let (a, b) = (device(A), device(B));
            for d in [&a, &b] {
                add_block(&d.conn, "blk", "n.md", "h");
            }
            for (id, time) in [("t1", "09:00"), ("t2", "21:00")] {
                a.conn
                    .execute(
                        "INSERT INTO task (task_id, title, date, time, status, origin, block_id, item_signature, created_at, updated_at)
                         VALUES (?1, 'İlaç al', '2026-12-22', ?2, 'open', 'extracted', 'blk', 'action:ilaç al', 'x', 'x')",
                        [id, time],
                    )
                    .unwrap();
            }
            send(vault.path(), &a, &b, T0);
            let (here, there) = if on_b { (&b, &a) } else { (&a, &b) };
            delete_task(&here.conn, "t2", at(1)).unwrap();
            send(vault.path(), here, there, T0 + 1_000);
            for d in [&a, &b] {
                assert!(task(&d.conn, "t1").is_some() && task(&d.conn, "t2").is_none(), "deleted on B: {on_b}");
            }
        }
    }

    #[test]
    fn a_claim_from_another_device_is_kept() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(A), device(B));
        add_block(&a.conn, "ba", "n.md", "h1");
        crate::pipeline::blocks::mark_extracted(&a.conn, "ba").unwrap();
        let report = send(vault.path(), &a, &b, T0);
        assert_eq!(report.applied, 1);
        let claim: (String, String, String) =
            b.conn.query_row("SELECT note_path, text_hash, device_id FROM sync_claim", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!(claim, ("n.md".into(), "h1".into(), A.into()));
    }

    #[test]
    fn unknown_tables_and_columns_never_reach_sql() {
        let (_a, b) = (device(A), device(B));
        let mut clock = load_clock(&b.conn, B).unwrap();
        let line = |tbl: &str, data: &str| {
            Entry::parse(&format!(
                r#"{{"v":1,"id":"{A}:{tbl}","dev":"{A}","hlc":"{:016}-00000000-{A}","at":"2026-12-21T07:00:00.000Z","tbl":"{tbl}","row":"x","op":"upsert","data":{data}}}"#,
                T0
            ))
            .unwrap()
        };
        let entries = [line("sqlite_master", r#"{"name":["x"]}"#), line("task", r#"{"title":["T"],"status = 'done' --":["x"]}"#)];
        let r = apply(&b.conn, &mut clock, &entries, T0).unwrap();
        assert_eq!(r.ignored, 1);
        // The task entry has a title only: missing NOT NULL columns make it wait, the odd key is dropped.
        assert_eq!(r.pending, 1);
    }
}
