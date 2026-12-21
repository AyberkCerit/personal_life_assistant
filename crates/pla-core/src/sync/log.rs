//! Device logs (spec §9.3): `<vault>/.pla/sync/<device_id>/<YYYY-MM>.jsonl`, one JSON entry a line,
//! only ever appended to and only by the device that owns the folder (MOB-SYN-001).
//!
//! The writer empties the outbox into this device's log; the reader returns the complete lines the
//! other devices added since the last read. A last line without `\n` may still be arriving through
//! the sync tool: it is left for the next read. A line that does not parse, or has a newer version,
//! is skipped and counted (MOB-SYN-004).

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

use super::hlc::{Clock, Hlc};
use super::outbox::{self, Op};
use super::SyncError;

/// The entry format this PLA writes and reads.
pub const LOG_VERSION: u64 = 1;
/// Outbox rows written per round.
const FLUSH_BATCH: usize = 500;
/// Field name of a deletion's tombstone in `sync_field_clock`.
pub const DELETED_FIELD: &str = "__deleted";

/// One change of one row, as written in a log.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub v: u64,
    /// `<device_id>:<outbox seq>`: the same outbox row always gets the same id.
    pub id: String,
    pub dev: String,
    pub hlc: Hlc,
    /// When the change was made on its device (UTC, RFC 3339).
    pub at: String,
    pub tbl: String,
    pub row: String,
    pub op: Op,
    /// Column → `[value]`.
    pub data: Map<String, Value>,
}

impl Entry {
    pub fn to_line(&self) -> String {
        json!({
            "v": self.v,
            "id": self.id,
            "dev": self.dev,
            "hlc": self.hlc.encode(),
            "at": self.at,
            "tbl": self.tbl,
            "row": self.row,
            "op": self.op.as_str(),
            "data": self.data,
        })
        .to_string()
    }

    /// The entry on `line`, or `None` when it is malformed or from a newer format.
    pub fn parse(line: &str) -> Option<Entry> {
        let Value::Object(o) = serde_json::from_str::<Value>(line).ok()? else { return None };
        let v = o.get("v")?.as_u64()?;
        if v == 0 || v > LOG_VERSION {
            return None;
        }
        let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
        let hlc = Hlc::decode(o.get("hlc")?.as_str()?)?;
        let dev = text("dev")?;
        if hlc.device != dev {
            return None;
        }
        Some(Entry {
            v,
            id: text("id")?,
            dev,
            hlc,
            at: text("at")?,
            tbl: text("tbl")?,
            row: text("row")?,
            op: Op::parse(o.get("op")?.as_str()?)?,
            data: o.get("data")?.as_object()?.clone(),
        })
    }
}

/// `<vault>/.pla/sync`.
pub fn sync_dir(vault_root: &Path) -> PathBuf {
    vault_root.join(".pla").join("sync")
}

/// The clock as stored in `sync_state`, for this device.
pub fn load_clock(conn: &Connection, device_id: &str) -> rusqlite::Result<Clock> {
    let last = outbox::state(conn, "hlc")?.and_then(|s| Hlc::decode(&s));
    Ok(Clock::new(device_id, last.as_ref()))
}

/// Writes every outbox row to this device's log, then records the fields' clocks and empties the
/// outbox. If PLA dies between the two, the rows are written again under the same ids, and readers
/// skip what they already applied. Returns how many entries were written.
pub fn flush(conn: &Connection, vault_root: &Path, device_id: &str, now_ms: u64) -> Result<usize, SyncError> {
    let dir = sync_dir(vault_root).join(device_id);
    let mut clock = load_clock(conn, device_id)?;
    let mut written = 0;
    let mut completed = std::collections::BTreeSet::new();
    loop {
        let rows = outbox::pending(conn, FLUSH_BATCH)?;
        let Some(last_seq) = rows.last().map(|r| r.seq) else { break };
        let entries: Vec<Entry> = rows
            .into_iter()
            .map(|r| Entry {
                v: LOG_VERSION,
                id: format!("{device_id}:{}", r.seq),
                dev: device_id.to_owned(),
                hlc: clock.tick(now_ms),
                at: r.at,
                tbl: r.tbl,
                row: r.row_id,
                op: r.op,
                data: r.fields,
            })
            .collect();
        let mut by_month: BTreeMap<String, String> = BTreeMap::new();
        for e in &entries {
            let text = by_month.entry(month_file(&e.at)).or_default();
            text.push_str(&e.to_line());
            text.push('\n');
        }
        std::fs::create_dir_all(&dir)?;
        for (file, text) in by_month {
            append(&dir.join(file), text.as_bytes())?;
        }
        crate::db::atomically(conn, "sync_flush", || -> Result<(), SyncError> {
            for e in &entries {
                record_clocks(conn, e)?;
            }
            outbox::set_state(conn, "hlc", &clock.current().encode())?;
            outbox::remove_through(conn, last_seq)?;
            Ok(())
        })?;
        written += entries.len();
        completed.extend(entries.into_iter().filter(|e| e.tbl == "task" && e.data.contains_key("completed_at")).map(|e| e.row));
    }
    // A completion made here meets the others' in the same history (apply::settle_completion);
    // after every batch, so a later change of the same task in the next batch does not hide it.
    outbox::with_muted(conn, || -> rusqlite::Result<()> {
        for row in &completed {
            if !outbox::has_pending_row(conn, "task", row)? {
                super::apply::settle_completion(conn, row)?;
            }
        }
        Ok(())
    })?;
    Ok(written)
}

/// `YYYY-MM.jsonl` from an RFC 3339 time; malformed times go to `unknown.jsonl`.
fn month_file(at: &str) -> String {
    let month = at.get(..7).filter(|m| m.as_bytes().get(4) == Some(&b'-') && m.bytes().enumerate().all(|(i, b)| i == 4 || b.is_ascii_digit()));
    format!("{}.jsonl", month.unwrap_or("unknown"))
}

fn append(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(bytes)?;
    f.sync_data()
}

/// Remembers `e`'s clock for each field it wrote (or its tombstone), so an older entry from another
/// device does not overwrite it.
pub(crate) fn record_clocks(conn: &Connection, e: &Entry) -> rusqlite::Result<()> {
    let hlc = e.hlc.encode();
    let mut st = conn.prepare_cached(
        "INSERT INTO sync_field_clock (tbl, row_id, field, hlc) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (tbl, row_id, field) DO UPDATE SET hlc = excluded.hlc WHERE excluded.hlc > sync_field_clock.hlc",
    )?;
    match e.op {
        Op::Delete => {
            st.execute(params![e.tbl, e.row, DELETED_FIELD, hlc])?;
        }
        Op::Upsert => {
            for field in e.data.keys() {
                st.execute(params![e.tbl, e.row, field, hlc])?;
            }
            // the history the earliest-completion rule reads (apply::settle_completion)
            if let Some(done) = e.data.get("completed_at").filter(|_| e.tbl == "task").and_then(|v| v.get(0)) {
                conn.prepare_cached("INSERT OR IGNORE INTO sync_completion (task_id, hlc, completed_at) VALUES (?1, ?2, ?3)")?.execute(params![
                    e.row,
                    hlc,
                    done.as_str()
                ])?;
            }
        }
    }
    Ok(())
}

/// Where reading a file reached: the byte after the last complete line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub device_id: String,
    pub file: String,
    pub offset: u64,
}

#[derive(Debug, Default)]
pub struct ReadBatch {
    /// In file order, device by device.
    pub entries: Vec<Entry>,
    /// Lines skipped as malformed or newer (MOB-SYN-004).
    pub skipped: usize,
    /// To store with `advance_cursors` once the entries are applied.
    pub cursors: Vec<Cursor>,
}

/// The complete lines the other devices appended since the stored cursors.
pub fn read_new(conn: &Connection, vault_root: &Path, own_device: &str) -> Result<ReadBatch, SyncError> {
    let mut batch = ReadBatch::default();
    let Ok(devices) = std::fs::read_dir(sync_dir(vault_root)) else { return Ok(batch) };
    let mut devices: Vec<(String, PathBuf)> = devices
        .filter_map(|d| d.ok())
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|d| Some((d.file_name().into_string().ok()?, d.path())))
        .filter(|(name, _)| name != own_device && crate::device::is_device_id(name))
        .collect();
    devices.sort();
    for (device, path) in devices {
        let mut files: Vec<String> = std::fs::read_dir(&path)?
            .filter_map(|f| f.ok())
            .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|f| f.file_name().into_string().ok())
            .filter(|n| n.ends_with(".jsonl"))
            .collect();
        // A snapshot holds the oldest history (compact.rs): read it before the month files.
        files.sort_by_key(|n| (!n.starts_with("snapshot-"), n.clone()));
        for file in files {
            let stored: Option<i64> =
                conn.query_row("SELECT offset FROM sync_cursor WHERE device_id = ?1 AND file = ?2", params![device, file], |r| r.get(0)).optional()?;
            let mut offset = stored.unwrap_or(0).max(0) as u64;
            let mut f = std::fs::File::open(path.join(&file))?;
            if f.metadata()?.len() < offset {
                // The file was replaced by a shorter one: read it again; applied entries are skipped.
                offset = 0;
            }
            f.seek(SeekFrom::Start(offset))?;
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes)?;
            let Some(end) = bytes.iter().rposition(|&b| b == b'\n') else { continue };
            for line in bytes[..end].split(|&b| b == b'\n') {
                let line = String::from_utf8_lossy(line);
                if line.trim().is_empty() {
                    continue;
                }
                match Entry::parse(&line).filter(|e| e.dev == device) {
                    Some(e) => batch.entries.push(e),
                    None => batch.skipped += 1,
                }
            }
            batch.cursors.push(Cursor { device_id: device.clone(), file, offset: offset + end as u64 + 1 });
        }
    }
    Ok(batch)
}

/// Stores the cursors `read_new` returned, after its entries were applied.
pub fn advance_cursors(conn: &Connection, cursors: &[Cursor]) -> rusqlite::Result<()> {
    let mut st = conn.prepare_cached("INSERT OR REPLACE INTO sync_cursor (device_id, file, offset) VALUES (?1, ?2, ?3)")?;
    for c in cursors {
        st.execute(params![c.device_id, c.file, c.offset as i64])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::sync::outbox::{pending, set_enabled};
    use crate::tasks::{add_task, set_done, TaskInput};
    use chrono::DateTime;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const NOW_MS: u64 = 1_766_300_000_000;

    struct Dev {
        _data: tempfile::TempDir,
        conn: Connection,
    }

    fn device() -> Dev {
        let data = tempfile::tempdir().unwrap();
        let conn = open_databases(data.path()).unwrap().pla;
        set_enabled(&conn, true).unwrap();
        Dev { _data: data, conn }
    }

    fn add(conn: &Connection, title: &str) -> String {
        let now = DateTime::parse_from_rfc3339("2026-12-21T10:00:00+03:00").unwrap();
        add_task(conn, &TaskInput { title: title.into(), ..Default::default() }, now).unwrap()
    }

    fn log_text(vault: &Path, device: &str) -> String {
        let dir = sync_dir(vault).join(device);
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        names.sort();
        names.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect()
    }

    fn entry(dev: &str, n: u32) -> Entry {
        Entry {
            v: LOG_VERSION,
            id: format!("{dev}:{n}"),
            dev: dev.into(),
            hlc: Hlc { wall_ms: NOW_MS, counter: n, device: dev.into() },
            at: "2026-12-21T07:00:00.000Z".into(),
            tbl: "task".into(),
            row: format!("t{n}"),
            op: Op::Upsert,
            data: serde_json::from_value(json!({"title": [format!("iş {n}")]})).unwrap(),
        }
    }

    #[test]
    fn entry_line_round_trips() {
        let e = entry(A, 3);
        let line = e.to_line();
        assert!(!line.contains('\n'));
        assert_eq!(Entry::parse(&line), Some(e));
    }

    #[test]
    fn flush_appends_one_line_per_outbox_row_and_empties_outbox() {
        let vault = tempfile::tempdir().unwrap();
        let a = device();
        let id = add(&a.conn, "Ara");
        set_done(&a.conn, &id, true, DateTime::parse_from_rfc3339("2026-12-21T11:00:00+03:00").unwrap()).unwrap();
        assert_eq!(flush(&a.conn, vault.path(), A, NOW_MS).unwrap(), 2);
        assert!(pending(&a.conn, 10).unwrap().is_empty());
        let text = log_text(vault.path(), A);
        let lines: Vec<Entry> = text.lines().map(|l| Entry::parse(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert!(text.ends_with('\n'));
        assert!(lines[0].hlc < lines[1].hlc, "clock order is write order");
        assert_eq!((lines[1].row.as_str(), lines[1].data["status"].clone()), (id.as_str(), json!(["done"])));
        assert_eq!(flush(&a.conn, vault.path(), A, NOW_MS).unwrap(), 0, "nothing left");
    }

    #[test]
    fn flush_records_field_clocks_and_keeps_the_clock() {
        let vault = tempfile::tempdir().unwrap();
        let a = device();
        let id = add(&a.conn, "Ara");
        flush(&a.conn, vault.path(), A, NOW_MS).unwrap();
        let (n, hlc): (i64, String) = a
            .conn
            .query_row("SELECT count(*), max(hlc) FROM sync_field_clock WHERE tbl = 'task' AND row_id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(n, 16);
        assert_eq!(outbox::state(&a.conn, "hlc").unwrap(), Some(hlc.clone()));
        add(&a.conn, "İkinci");
        flush(&a.conn, vault.path(), A, NOW_MS - 5000).unwrap();
        let second = Entry::parse(log_text(vault.path(), A).lines().last().unwrap()).unwrap();
        assert!(second.hlc > Hlc::decode(&hlc).unwrap(), "the clock never goes back, even when the wall clock does");
    }

    #[test]
    fn event_id_is_stable_across_reflush() {
        let vault = tempfile::tempdir().unwrap();
        let a = device();
        add(&a.conn, "Ara");
        let before = pending(&a.conn, 10).unwrap();
        flush(&a.conn, vault.path(), A, NOW_MS).unwrap();
        // PLA died after the append and before the outbox was emptied: the row is still there.
        a.conn
            .execute(
                "INSERT INTO sync_outbox (seq, tbl, row_id, op, fields_json, at) VALUES (?1, ?2, ?3, 'upsert', ?4, ?5)",
                params![before[0].seq, before[0].tbl, before[0].row_id, Value::Object(before[0].fields.clone()).to_string(), before[0].at],
            )
            .unwrap();
        flush(&a.conn, vault.path(), A, NOW_MS).unwrap();
        let ids: Vec<String> = log_text(vault.path(), A).lines().map(|l| Entry::parse(l).unwrap().id).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0], ids[1]);
    }

    #[test]
    fn month_file_follows_entry_time() {
        assert_eq!(month_file("2026-12-31T23:59:59.000Z"), "2026-12.jsonl");
        assert_eq!(month_file("2027-01-01T00:00:00.000Z"), "2027-01.jsonl");
        assert_eq!(month_file("garbage"), "unknown.jsonl");
        assert_eq!(month_file("../../x"), "unknown.jsonl");
    }

    fn write_lines(vault: &Path, dev: &str, file: &str, text: &str) {
        let dir = sync_dir(vault).join(dev);
        std::fs::create_dir_all(&dir).unwrap();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(file)).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn reader_skips_own_device() {
        let vault = tempfile::tempdir().unwrap();
        let b = device();
        write_lines(vault.path(), B, "2026-12.jsonl", &format!("{}\n", entry(B, 1).to_line()));
        write_lines(vault.path(), A, "2026-12.jsonl", &format!("{}\n", entry(A, 1).to_line()));
        let batch = read_new(&b.conn, vault.path(), B).unwrap();
        assert_eq!(batch.entries, vec![entry(A, 1)]);
    }

    #[test]
    fn reader_ignores_unterminated_last_line() {
        let vault = tempfile::tempdir().unwrap();
        let b = device();
        let (one, two) = (entry(A, 1).to_line(), entry(A, 2).to_line());
        let (head, tail) = two.split_at(20);
        write_lines(vault.path(), A, "2026-12.jsonl", &format!("{one}\n{head}"));
        let batch = read_new(&b.conn, vault.path(), B).unwrap();
        assert_eq!((batch.entries.len(), batch.skipped), (1, 0));
        advance_cursors(&b.conn, &batch.cursors).unwrap();
        write_lines(vault.path(), A, "2026-12.jsonl", &format!("{tail}\n"));
        let batch = read_new(&b.conn, vault.path(), B).unwrap();
        assert_eq!(batch.entries, vec![entry(A, 2)], "the line is read once it is complete");
    }

    #[test]
    fn reader_skips_malformed_and_newer_version_lines_and_counts_them() {
        let vault = tempfile::tempdir().unwrap();
        let b = device();
        let newer = entry(A, 2).to_line().replace("\"v\":1", "\"v\":2");
        let wrong_device = entry(B, 3).to_line();
        let text = format!("{}\nnot json\n{newer}\n{wrong_device}\n\n{}\n", entry(A, 1).to_line(), entry(A, 4).to_line());
        write_lines(vault.path(), A, "2026-12.jsonl", &text);
        let batch = read_new(&b.conn, vault.path(), B).unwrap();
        assert_eq!(batch.entries, vec![entry(A, 1), entry(A, 4)]);
        assert_eq!(batch.skipped, 3);
    }

    #[test]
    fn reader_resumes_from_cursor() {
        let vault = tempfile::tempdir().unwrap();
        let b = device();
        write_lines(vault.path(), A, "2026-11.jsonl", &format!("{}\n", entry(A, 1).to_line()));
        write_lines(vault.path(), A, "2026-12.jsonl", &format!("{}\n", entry(A, 2).to_line()));
        let batch = read_new(&b.conn, vault.path(), B).unwrap();
        assert_eq!(batch.entries, vec![entry(A, 1), entry(A, 2)], "files in month order");
        advance_cursors(&b.conn, &batch.cursors).unwrap();
        assert!(read_new(&b.conn, vault.path(), B).unwrap().entries.is_empty());
        write_lines(vault.path(), A, "2026-12.jsonl", &format!("{}\n", entry(A, 3).to_line()));
        assert_eq!(read_new(&b.conn, vault.path(), B).unwrap().entries, vec![entry(A, 3)]);
    }

    #[test]
    fn a_replaced_shorter_file_is_read_again() {
        let vault = tempfile::tempdir().unwrap();
        let b = device();
        write_lines(vault.path(), A, "2026-12.jsonl", &format!("{}\n{}\n", entry(A, 1).to_line(), entry(A, 2).to_line()));
        advance_cursors(&b.conn, &read_new(&b.conn, vault.path(), B).unwrap().cursors).unwrap();
        std::fs::write(sync_dir(vault.path()).join(A).join("2026-12.jsonl"), format!("{}\n", entry(A, 1).to_line())).unwrap();
        assert_eq!(read_new(&b.conn, vault.path(), B).unwrap().entries, vec![entry(A, 1)]);
    }

    #[test]
    fn two_devices_exchange_logs() {
        let vault = tempfile::tempdir().unwrap();
        let (a, b) = (device(), device());
        add(&a.conn, "A'nın işi");
        add(&b.conn, "B'nin işi");
        flush(&a.conn, vault.path(), A, NOW_MS).unwrap();
        flush(&b.conn, vault.path(), B, NOW_MS).unwrap();
        let at_b = read_new(&b.conn, vault.path(), B).unwrap();
        let at_a = read_new(&a.conn, vault.path(), A).unwrap();
        assert_eq!(at_b.entries.len(), 1);
        assert_eq!(at_b.entries[0].data["title"], json!(["A'nın işi"]));
        assert_eq!(at_a.entries[0].data["title"], json!(["B'nin işi"]));
    }
}
