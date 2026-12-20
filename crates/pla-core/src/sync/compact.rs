//! Folding a device's old log files into a snapshot (spec §9.3 "sıkıştırma"): month files older
//! than `KEEP_MONTHS` become `snapshot-<YYYY-MM>.jsonl`, which keeps, for every row, only the
//! entries that still decide a field (the newest write of each field, and a row's first write
//! whole, since creating it needs every column), every deletion (a tombstone
//! is kept for good, beyond the 180 days the spec asks), and one claim per block. Entries keep their
//! ids, so a device that applied them skips them, and a device that joins later gets the same
//! result as from the full history. A device only ever compacts its own folder.
//!
//! The spec names `snapshot-<YYYY-MM>.json.gz`; plain JSON lines need no new dependency and the
//! reader already knows them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use chrono::{Datelike, NaiveDate};
use serde_json::Map;

use super::hlc::Hlc;
use super::log::{sync_dir, Entry};
use super::outbox::Op;

/// Month files newer than this many months stay as they are.
pub const KEEP_MONTHS: u32 = 12;
const SNAPSHOT_PREFIX: &str = "snapshot-";

/// Folds this device's month files older than `KEEP_MONTHS` before `today` (and the previous
/// snapshot) into one snapshot. Returns how many files were folded (0: nothing to do).
pub fn compact(vault_root: &Path, device_id: &str, today: NaiveDate) -> std::io::Result<usize> {
    let dir = sync_dir(vault_root).join(device_id);
    let Ok(read) = std::fs::read_dir(&dir) else { return Ok(0) };
    let mut names: Vec<String> = read.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.ends_with(".jsonl")).collect();
    names.sort();
    let cutoff = cutoff_month(today);
    let old: Vec<String> = names.iter().filter(|n| month_of(n).is_some_and(|m| m < cutoff.as_str())).cloned().collect();
    if old.is_empty() {
        return Ok(0);
    }
    let snapshots: Vec<String> = names.iter().filter(|n| n.starts_with(SNAPSHOT_PREFIX)).cloned().collect();
    let mut entries = Vec::new();
    for name in snapshots.iter().chain(&old) {
        let text = std::fs::read_to_string(dir.join(name))?;
        // Every line of an own, finished file is complete; a damaged one is dropped, as readers do.
        entries.extend(text.lines().filter_map(Entry::parse).filter(|e| e.dev == device_id));
    }
    let newest = old.iter().filter_map(|n| month_of(n)).max().expect("old files have months").to_owned();
    let target = format!("{SNAPSHOT_PREFIX}{newest}.jsonl");
    let mut text = String::new();
    for e in fold(entries) {
        text.push_str(&e.to_line());
        text.push('\n');
    }
    crate::fs_atomic::write_atomic(&dir.join(&target), text.as_bytes())?;
    for name in snapshots.iter().chain(&old).filter(|n| **n != target) {
        std::fs::remove_file(dir.join(name))?;
    }
    Ok(old.len())
}

/// `YYYY-MM` of a month file `YYYY-MM.jsonl`; `None` for snapshots and anything else.
fn month_of(name: &str) -> Option<&str> {
    let month = name.strip_suffix(".jsonl")?;
    (month.len() == 7 && month.as_bytes()[4] == b'-' && month.bytes().enumerate().all(|(i, b)| i == 4 || b.is_ascii_digit())).then_some(month)
}

/// The first month kept as it is.
fn cutoff_month(today: NaiveDate) -> String {
    let months = today.year() * 12 + today.month0() as i32 - KEEP_MONTHS as i32;
    format!("{:04}-{:02}", months.div_euclid(12), months.rem_euclid(12) + 1)
}

/// The entries that still decide something, in clock order.
fn fold(entries: Vec<Entry>) -> Vec<Entry> {
    let mut seen_ids = HashSet::new();
    let entries: Vec<Entry> = entries.into_iter().filter(|e| seen_ids.insert(e.id.clone())).collect();
    let mut deleted: HashMap<(String, String), Entry> = HashMap::new();
    let mut claims: HashMap<String, Entry> = HashMap::new();
    // (tbl, row) → field → the newest entry index writing it
    let mut newest: HashMap<(String, String), BTreeMap<String, usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        let key = (e.tbl.clone(), e.row.clone());
        if e.tbl == "claim" {
            claims
                .entry(e.row.clone())
                .and_modify(|c| {
                    if e.hlc < c.hlc {
                        *c = e.clone()
                    }
                })
                .or_insert_with(|| e.clone());
            continue;
        }
        match e.op {
            Op::Delete => {
                deleted
                    .entry(key)
                    .and_modify(|d| {
                        if e.hlc > d.hlc {
                            *d = e.clone()
                        }
                    })
                    .or_insert_with(|| e.clone());
            }
            Op::Upsert => {
                let fields = newest.entry(key).or_default();
                for field in e.data.keys() {
                    let keep = fields.get(field).is_none_or(|&j| entries[j].hlc < e.hlc);
                    if keep {
                        fields.insert(field.clone(), i);
                    }
                }
            }
        }
    }
    // A deleted row needs only its tombstone: no write brings it back. A row's first write stays
    // whole: it creates the row, which needs every column (older values lose to newer ones anyway).
    let mut first: HashMap<(String, String), usize> = HashMap::new();
    for (i, e) in entries.iter().enumerate().filter(|(_, e)| e.op == Op::Upsert && e.tbl != "claim") {
        first
            .entry((e.tbl.clone(), e.row.clone()))
            .and_modify(|j| {
                if e.hlc < entries[*j].hlc {
                    *j = i
                }
            })
            .or_insert(i);
    }
    let mut kept: BTreeMap<usize, Map<String, serde_json::Value>> = BTreeMap::new();
    // A task's completions since its last reopening stay: the earliest of them wins (apply::settle_completion).
    let mut reopened: HashMap<&str, &Hlc> = HashMap::new();
    for e in entries.iter().filter(|e| e.tbl == "task" && e.op == Op::Upsert) {
        if e.data.get("completed_at").and_then(|v| v.get(0)).is_some_and(|v| v.is_null()) {
            let at = reopened.entry(e.row.as_str()).or_insert(&e.hlc);
            if e.hlc > **at {
                *at = &e.hlc;
            }
        }
    }
    for (i, e) in entries.iter().enumerate().filter(|(_, e)| e.tbl == "task" && e.op == Op::Upsert) {
        let Some(done) = e.data.get("completed_at") else { continue };
        if !deleted.contains_key(&(e.tbl.clone(), e.row.clone())) && reopened.get(e.row.as_str()).is_none_or(|r| e.hlc >= **r) {
            kept.entry(i).or_default().insert("completed_at".into(), done.clone());
        }
    }
    for (key, fields) in newest {
        if deleted.contains_key(&key) {
            continue;
        }
        if let Some(&i) = first.get(&key) {
            kept.entry(i).or_default().extend(entries[i].data.clone());
        }
        for (field, i) in fields {
            kept.entry(i).or_default().insert(field.clone(), entries[i].data[&field].clone());
        }
    }
    let mut out: Vec<Entry> = kept.into_iter().map(|(i, data)| Entry { data, ..entries[i].clone() }).collect();
    out.extend(deleted.into_values());
    out.extend(claims.into_values());
    out.sort_by(|a, b| a.hlc.cmp(&b.hlc));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::sync::apply::apply;
    use crate::sync::hlc::Hlc;
    use crate::sync::log::{load_clock, read_new, LOG_VERSION};
    use crate::sync::outbox::set_enabled;
    use rusqlite::Connection;
    use serde_json::{json, Value};

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    /// An entry of A at `month` (YYYY-MM), clock `n`.
    fn entry(n: u32, month: &str, row: &str, op: Op, data: serde_json::Value) -> Entry {
        Entry {
            v: LOG_VERSION,
            id: format!("{A}:{n}"),
            dev: A.into(),
            hlc: Hlc { wall_ms: 1_700_000_000_000 + u64::from(n) * 1000, counter: 0, device: A.into() },
            at: format!("{month}-15T10:00:00.000Z"),
            tbl: "task".into(),
            row: row.into(),
            op,
            data: serde_json::from_value(data).unwrap(),
        }
    }

    fn new_task(n: u32, month: &str, row: &str, title: &str) -> Entry {
        entry(
            n,
            month,
            row,
            Op::Upsert,
            json!({"title": [title], "status": ["open"], "origin": ["manual"], "user_modified": [0], "created_at": ["x"], "updated_at": ["x"], "block": [null]}),
        )
    }

    fn history() -> Vec<Entry> {
        vec![
            new_task(1, "2024-01", "t1", "Bir"),
            entry(2, "2024-02", "t1", Op::Upsert, json!({"title": ["Bir (yeni)"]})),
            new_task(3, "2024-02", "t2", "İki"),
            entry(4, "2024-03", "t2", Op::Delete, json!({})),
            entry(5, "2024-03", "t1", Op::Upsert, json!({"status": ["done"], "completed_at": ["2024-03-15"]})),
            new_task(6, "2025-06", "t3", "Üç"),
            entry(7, "2026-11", "t1", Op::Upsert, json!({"title": ["Bir (son)"]})),
        ]
    }

    fn write_history(vault: &Path, entries: &[Entry]) {
        let dir = sync_dir(vault).join(A);
        std::fs::create_dir_all(&dir).unwrap();
        let mut files: BTreeMap<String, String> = BTreeMap::new();
        for e in entries {
            let f = files.entry(format!("{}.jsonl", &e.at[..7])).or_default();
            f.push_str(&e.to_line());
            f.push('\n');
        }
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
    }

    fn files(vault: &Path) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(sync_dir(vault).join(A)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        n
    }

    fn replay(vault: &Path) -> Vec<(String, String, String)> {
        let tmp = tempfile::tempdir().unwrap();
        let conn: Connection = open_databases(tmp.path()).unwrap().pla;
        set_enabled(&conn, true).unwrap();
        let batch = read_new(&conn, vault, B).unwrap();
        let mut clock = load_clock(&conn, B).unwrap();
        apply(&conn, &mut clock, &batch.entries, 1_800_000_000_000).unwrap();
        let rows: Vec<(String, String, String)> = conn
            .prepare("SELECT task_id, title, status FROM task ORDER BY task_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows
    }

    #[test]
    fn cutoff_is_twelve_months_back() {
        assert_eq!(cutoff_month(d("2026-12-21")), "2025-12");
        assert_eq!(cutoff_month(d("2026-01-01")), "2025-01");
        assert_eq!(month_of("2026-01.jsonl"), Some("2026-01"));
        assert_eq!(month_of("snapshot-2026-01.jsonl"), None);
    }

    #[test]
    fn snapshot_plus_tail_equals_full_replay() {
        let vault = tempfile::tempdir().unwrap();
        write_history(vault.path(), &history());
        let before = replay(vault.path());
        assert_eq!(compact(vault.path(), A, d("2026-12-21")).unwrap(), 4);
        assert_eq!(files(vault.path()), ["2026-11.jsonl", "snapshot-2025-06.jsonl"]);
        assert_eq!(replay(vault.path()), before);
        assert_eq!(before, [("t1".into(), "Bir (son)".into(), "done".into()), ("t3".into(), "Üç".into(), "open".into())]);
    }

    #[test]
    fn compaction_drops_overwritten_writes_and_keeps_tombstones() {
        let vault = tempfile::tempdir().unwrap();
        write_history(vault.path(), &history());
        compact(vault.path(), A, d("2026-12-21")).unwrap();
        let text = std::fs::read_to_string(sync_dir(vault.path()).join(A).join("snapshot-2025-06.jsonl")).unwrap();
        let kept: Vec<Entry> = text.lines().map(|l| Entry::parse(l).unwrap()).collect();
        let ids: Vec<&str> = kept.iter().map(|e| e.id.rsplit(':').next().unwrap()).collect();
        assert_eq!(ids, ["1", "2", "4", "5", "6"], "t2's creation went with its deletion; the deletion stays");
        assert_eq!(kept[0].data["title"], json!(["Bir"]), "t1's creation stays whole, it needs every column");
        assert_eq!(Value::Object(kept[1].data.clone()), json!({"title": ["Bir (yeni)"]}));
        assert_eq!(kept[2].op, Op::Delete);
    }

    #[test]
    fn compacting_again_folds_the_old_snapshot_in() {
        let vault = tempfile::tempdir().unwrap();
        write_history(vault.path(), &history());
        compact(vault.path(), A, d("2026-12-21")).unwrap();
        let before = replay(vault.path());
        assert_eq!(compact(vault.path(), A, d("2026-12-21")).unwrap(), 0, "nothing old left");
        assert_eq!(compact(vault.path(), A, d("2027-12-21")).unwrap(), 1, "a year later 2026-11 goes too");
        assert_eq!(files(vault.path()), ["snapshot-2026-11.jsonl"]);
        assert_eq!(replay(vault.path()), before);
    }

    #[test]
    fn a_device_that_already_applied_everything_changes_nothing() {
        let vault = tempfile::tempdir().unwrap();
        write_history(vault.path(), &history());
        let tmp = tempfile::tempdir().unwrap();
        let conn: Connection = open_databases(tmp.path()).unwrap().pla;
        set_enabled(&conn, true).unwrap();
        let mut clock = load_clock(&conn, B).unwrap();
        let batch = read_new(&conn, vault.path(), B).unwrap();
        apply(&conn, &mut clock, &batch.entries, 1_800_000_000_000).unwrap();
        crate::sync::log::advance_cursors(&conn, &batch.cursors).unwrap();
        compact(vault.path(), A, d("2026-12-21")).unwrap();
        let again = apply(&conn, &mut clock, &read_new(&conn, vault.path(), B).unwrap().entries, 1_800_000_000_000).unwrap();
        assert_eq!((again.applied, again.skipped_seen), (0, 5));
    }
}
