//! One sync round (M5 plan Task 5.10, used from 5.7): write this device's changes to its log, then
//! read and apply the other devices' new entries, then retry the entries that were waiting. The
//! scheduler runs it about once a minute while PLA is open; the phone's alarm receiver runs it
//! before it shows a reminder, so one answered elsewhere is not shown (NFR-MOB-SYN-002).

use std::path::Path;

use rusqlite::Connection;

use super::apply::{apply, retry_pending, ApplyReport};
use super::log::{advance_cursors, flush, load_clock, read_new};
use super::{outbox, SyncError};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// Entries this device wrote to its log.
    pub written: usize,
    /// Log lines skipped as malformed or from a newer version (MOB-SYN-004).
    pub skipped_lines: usize,
    pub applied: ApplyReport,
}

impl SyncReport {
    /// Whether anything in pla.db changed (the task panel should reload).
    pub fn changed_data(&self) -> bool {
        self.applied.applied > 0 || !self.applied.cancelled_reminders.is_empty()
    }
}

impl ApplyReport {
    fn absorb(&mut self, other: ApplyReport) {
        self.applied += other.applied;
        self.skipped_seen += other.skipped_seen;
        self.pending = other.pending; // what still waits after the retry
        self.ignored += other.ignored;
        self.cancelled_reminders.extend(other.cancelled_reminders);
        self.cancelled_reminders.sort();
        self.cancelled_reminders.dedup();
    }
}

/// Nothing happens while sync is off.
pub fn run_once(conn: &Connection, vault_root: &Path, device_id: &str, now_ms: u64) -> Result<SyncReport, SyncError> {
    let mut report = SyncReport::default();
    if !outbox::is_enabled(conn)? {
        return Ok(report);
    }
    report.written = flush(conn, vault_root, device_id, now_ms)?;
    let batch = read_new(conn, vault_root, device_id)?;
    report.skipped_lines = batch.skipped;
    let mut clock = load_clock(conn, device_id)?;
    report.applied = apply(conn, &mut clock, &batch.entries, now_ms)?;
    advance_cursors(conn, &batch.cursors)?;
    let retried = retry_pending(conn, &mut clock, now_ms)?;
    report.applied.absorb(retried);
    // Every other device's log as far as it reached this disk is applied: extraction may start (MOB-SYN-008).
    if !super::join::is_bootstrapped(conn)? {
        super::join::mark_bootstrapped(conn)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::sync::outbox::set_enabled;
    use crate::tasks::{add_task, set_done, TaskInput};
    use chrono::DateTime;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const T0: u64 = 1_766_300_000_000;

    fn db(on: bool) -> (tempfile::TempDir, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(tmp.path()).unwrap().pla;
        set_enabled(&conn, on).unwrap();
        (tmp, conn)
    }

    #[test]
    fn sync_off_does_nothing() {
        let vault = tempfile::tempdir().unwrap();
        let (_t, a) = db(false);
        let now = DateTime::parse_from_rfc3339("2026-12-21T10:00:00+03:00").unwrap();
        add_task(&a, &TaskInput { title: "Ara".into(), ..Default::default() }, now).unwrap();
        assert_eq!(run_once(&a, vault.path(), A, T0).unwrap(), SyncReport::default());
        assert!(!vault.path().join(".pla").exists());
    }

    #[test]
    fn two_rounds_carry_a_completion_across() {
        let vault = tempfile::tempdir().unwrap();
        let ((_ta, a), (_tb, b)) = (db(true), db(true));
        let now = DateTime::parse_from_rfc3339("2026-12-21T10:00:00+03:00").unwrap();
        let id = add_task(
            &a,
            &TaskInput { title: "Ara".into(), date: Some("2026-12-22".into()), time: Some("09:00".into()), remind: Some(true), ..Default::default() },
            now,
        )
        .unwrap();
        assert_eq!(run_once(&a, vault.path(), A, T0).unwrap().written, 1);
        let first = run_once(&b, vault.path(), B, T0).unwrap();
        assert!(first.changed_data() && first.applied.cancelled_reminders.is_empty());
        set_done(&a, &id, true, now).unwrap();
        run_once(&a, vault.path(), A, T0 + 60_000).unwrap();
        let second = run_once(&b, vault.path(), B, T0 + 60_000).unwrap();
        assert_eq!(second.applied.cancelled_reminders, vec![id]);
        assert_eq!(run_once(&b, vault.path(), B, T0 + 120_000).unwrap(), SyncReport::default(), "nothing new");
    }
}
