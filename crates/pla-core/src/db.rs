//! Per-vault databases: pla.db (user data, backed up) and cache.db (rebuildable) — SRS Appendix C, E-C7.

use std::path::Path;

use rusqlite::Connection;

const PLA_MIGRATIONS: &[&str] = &[
    include_str!("../migrations/pla/001_init.sql"),
    include_str!("../migrations/pla/002_blocks_queue.sql"),
    include_str!("../migrations/pla/003_reminders.sql"),
    include_str!("../migrations/pla/004_reminder_seen.sql"),
    include_str!("../migrations/pla/005_qa.sql"),
    include_str!("../migrations/pla/006_item_block_index.sql"),
    include_str!("../migrations/pla/007_routines.sql"),
    include_str!("../migrations/pla/008_requeue_repeated_items.sql"),
    include_str!("../migrations/pla/009_memory_entry.sql"),
    include_str!("../migrations/pla/010_memory_source.sql"),
    include_str!("../migrations/pla/011_queue_claim.sql"),
    include_str!("../migrations/pla/012_sync.sql"),
    include_str!("../migrations/pla/013_sync_claims.sql"),
    include_str!("../migrations/pla/014_sync_completion.sql"),
    include_str!("../migrations/pla/015_daily_model_job.sql"),
    include_str!("../migrations/pla/016_memory_inbox.sql"),
];
const CACHE_MIGRATIONS: &[&str] = &[
    include_str!("../migrations/cache/001_init.sql"),
    include_str!("../migrations/cache/002_link_line.sql"),
    include_str!("../migrations/cache/003_tag_keys.sql"),
    include_str!("../migrations/cache/004_yaml_frontmatter.sql"),
    include_str!("../migrations/cache/005_chunks.sql"),
    include_str!("../migrations/cache/006_summaries.sql"),
    include_str!("../migrations/cache/007_parse_notes_again.sql"),
];

pub struct Databases {
    pub pla: Connection,
    pub cache: Connection,
}

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("database schema version {found} is newer than this app supports ({supported})")]
    NewerSchema { found: i64, supported: i64 },
}

/// The newest pla.db schema this PLA reads (a backup beyond it is refused, final review C2).
pub fn pla_schema_supported() -> i64 {
    PLA_MIGRATIONS.len() as i64
}

/// Opens (creating if needed) `dir/pla.db` and `dir/cache.db` and brings both to the current schema.
pub fn open_databases(dir: &Path) -> Result<Databases, DbError> {
    std::fs::create_dir_all(dir)?;
    let mut pla = connect(&dir.join("pla.db"))?;
    migrate(&mut pla, PLA_MIGRATIONS, Some(&dir.join("pla.before-upgrade.db")))?;
    let cache = match open_cache(dir) {
        Ok(c) => c,
        // busy or locked (another window has it open) is not damage: nothing is deleted
        Err(DbError::Sqlite(rusqlite::Error::SqliteFailure(e, _)))
            if matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) =>
        {
            return Err(DbError::Sqlite(rusqlite::Error::SqliteFailure(e, None)));
        }
        Err(_) => {
            // FR-MEM-012: cache.db holds nothing that is not in the vault or pla.db; a damaged one
            // is started over and the indexer fills it again in the background.
            for name in ["cache.db", "cache.db-wal", "cache.db-shm"] {
                let _ = std::fs::remove_file(dir.join(name));
            }
            open_cache(dir)?
        }
    };
    Ok(Databases { pla, cache })
}

/// cache.db at the current schema, refused when SQLite finds it damaged.
fn open_cache(dir: &Path) -> Result<Connection, DbError> {
    let mut cache = connect(&dir.join("cache.db"))?;
    let check: String = cache.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(DbError::Sqlite(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT), Some(check))));
    }
    migrate(&mut cache, CACHE_MIGRATIONS, None)?;
    Ok(cache)
}

/// A connection with PLA's pragmas (busy timeout, WAL, foreign keys); no migration.
pub fn connect(path: &Path) -> Result<Connection, DbError> {
    crate::memory::register_vec(); // cache.db's vectors (FR-MEM-004)
    let conn = Connection::open(path)?;
    // A second writer (another window, a restarting worker) waits instead of failing.
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(conn)
}

/// Runs `f` as one step: a savepoint works alone and inside a caller's transaction (architecture
/// review M9). `name` is a fixed identifier of the caller, never user text.
pub(crate) fn atomically<T, E: From<rusqlite::Error>>(conn: &Connection, name: &str, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    conn.execute_batch(&format!("SAVEPOINT {name}"))?;
    match f() {
        Ok(v) => {
            conn.execute_batch(&format!("RELEASE {name}"))?;
            Ok(v)
        }
        Err(e) => {
            conn.execute_batch(&format!("ROLLBACK TO {name}; RELEASE {name}"))?;
            Err(e)
        }
    }
}

/// Applies `migrations[current..]`, one transaction each. `backup_to` receives a consistent copy
/// of the database before an existing one is upgraded (E-C3).
pub fn migrate(conn: &mut Connection, migrations: &[&str], backup_to: Option<&Path>) -> Result<(), DbError> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_version (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL)")?;
    let current: i64 = conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_version", [], |r| r.get(0))?;
    let supported = migrations.len() as i64;
    if current > supported {
        return Err(DbError::NewerSchema { found: current, supported });
    }
    if current == supported {
        return Ok(());
    }
    if let (true, Some(backup)) = (current > 0, backup_to) {
        if backup.exists() {
            std::fs::remove_file(backup)?;
        }
        conn.execute("VACUUM INTO ?1", [backup.to_string_lossy()])?;
    }
    for (index, sql) in migrations.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute("INSERT INTO schema_version (version, applied_at) VALUES (?1, datetime('now'))", [index as i64 + 1])?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tables(conn: &Connection) -> Vec<String> {
        let mut st = conn.prepare("SELECT name FROM sqlite_master WHERE type IN ('table') ORDER BY name").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn an_upgraded_cache_marks_its_notes_for_parsing_and_keeps_them() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cache = connect(&tmp.path().join("cache.db")).unwrap();
        migrate(&mut cache, &CACHE_MIGRATIONS[..6], None).unwrap();
        cache
            .execute("INSERT INTO note_index (note_path, title, aliases, tags, mtime, size, content_hash) VALUES ('a.md', 'a', '[]', '[]', 5, 7, 'h')", [])
            .unwrap();
        migrate(&mut cache, CACHE_MIGRATIONS, None).unwrap();
        let row: (i64, i64, String) =
            cache.query_row("SELECT mtime, size, content_hash FROM note_index", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!(row, (5, -1, "h".to_owned()), "only the size says so");
    }

    #[test]
    fn a_damaged_cache_is_started_over() {
        // FR-MEM-012: the user's data (pla.db) stays; the rebuildable cache is made again
        let tmp = tempfile::tempdir().unwrap();
        let dbs = open_databases(tmp.path()).unwrap();
        dbs.pla.execute("INSERT INTO qa_turn (turn_id, question, answer, created_at) VALUES ('t', 'q', 'a', 'x')", []).unwrap();
        drop(dbs);
        std::fs::write(tmp.path().join("cache.db"), b"this is not a database at all, just bytes".repeat(200)).unwrap();
        let dbs = open_databases(tmp.path()).unwrap();
        let chunks: i64 = dbs.cache.query_row("SELECT count(*) FROM chunk", [], |r| r.get(0)).unwrap();
        let kept: i64 = dbs.pla.query_row("SELECT count(*) FROM qa_turn", [], |r| r.get(0)).unwrap();
        assert_eq!((chunks, kept), (0, 1));
    }

    #[test]
    fn creates_both_databases_with_the_appendix_c_tables() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("vaults").join("0123456789abcdef0123456789abcdef");
        let dbs = open_databases(&dir).unwrap();
        let pla = tables(&dbs.pla);
        for t in [
            "block",
            "task",
            "metric_record",
            "rejection",
            "review_item",
            "job_run",
            "qa_turn",
            "memory_entry",
            "memory_source",
            "memory_inbox",
            "memory_turn",
            "schema_version",
        ] {
            assert!(pla.contains(&t.to_string()), "pla.db missing {t}");
        }
        let cache = tables(&dbs.cache);
        for t in ["note_index", "note_fts", "link", "chunk", "daily_summary"] {
            assert!(cache.contains(&t.to_string()), "cache.db missing {t}");
        }
        assert!(dir.join("pla.db").is_file() && dir.join("cache.db").is_file());
    }

    #[test]
    fn uses_wal_and_foreign_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let dbs = open_databases(tmp.path()).unwrap();
        let mode: String = dbs.pla.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let fk: i64 = dbs.pla.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 1);
        let err = dbs.pla.execute(
            "INSERT INTO task (task_id, title, origin, block_id, created_at, updated_at) VALUES ('t', 'x', 'extracted', 'no-such-block', 'now', 'now')",
            [],
        );
        assert!(err.is_err(), "foreign key must be enforced");
    }

    #[test]
    fn items_are_found_by_their_block_through_an_index() {
        // architecture review A10: every block that goes missing updates metric_record by block_id,
        // and extraction reads review_item by it
        let tmp = tempfile::tempdir().unwrap();
        let dbs = open_databases(tmp.path()).unwrap();
        for table in ["task", "metric_record", "review_item"] {
            let plan: String = dbs.pla.query_row(&format!("EXPLAIN QUERY PLAN SELECT * FROM {table} WHERE block_id = 'b'"), [], |r| r.get(3)).unwrap();
            assert!(plan.contains("USING INDEX"), "{table}: {plan}");
        }
    }

    #[test]
    fn reopening_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        drop(open_databases(tmp.path()).unwrap());
        let dbs = open_databases(tmp.path()).unwrap();
        let n: i64 = dbs.pla.query_row("SELECT COUNT(*) FROM schema_version", [], |r| r.get(0)).unwrap();
        assert_eq!(n, PLA_MIGRATIONS.len() as i64);
    }

    #[test]
    fn full_text_search_finds_turkish_words() {
        let tmp = tempfile::tempdir().unwrap();
        let dbs = open_databases(tmp.path()).unwrap();
        dbs.cache.execute("INSERT INTO note_fts (note_path, title, body) VALUES ('a.md', 'Randevu', 'yarın dişçi var')", []).unwrap();
        let hit: String = dbs.cache.query_row("SELECT note_path FROM note_fts WHERE note_fts MATCH 'dişçi'", [], |r| r.get(0)).unwrap();
        assert_eq!(hit, "a.md");
    }

    #[test]
    fn upgrade_backs_up_first_and_newer_schema_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.db");
        let backup = tmp.path().join("x.before-upgrade.db");
        let v1 = ["CREATE TABLE a (id INTEGER);"];
        let v2 = ["CREATE TABLE a (id INTEGER);", "CREATE TABLE b (id INTEGER);"];

        let mut conn = Connection::open(&path).unwrap();
        migrate(&mut conn, &v1, Some(&backup)).unwrap();
        assert!(!backup.exists(), "fresh database needs no backup");
        migrate(&mut conn, &v2, Some(&backup)).unwrap();
        assert!(backup.is_file(), "backup must exist before upgrading");

        // Review Focus 5: an older app opening a newer database
        let err = migrate(&mut conn, &v1, Some(&backup)).unwrap_err();
        assert!(matches!(err, DbError::NewerSchema { found: 2, supported: 1 }));
    }

    #[test]
    fn blocks_that_made_one_task_per_day_are_extracted_again() {
        // spec 2026-10-18: a weekly habit written as five one-off tasks gets one more pass, as a routine
        let tmp = tempfile::tempdir().unwrap();
        let mut conn = connect(&tmp.path().join("pla.db")).unwrap();
        migrate(&mut conn, &PLA_MIGRATIONS[..7], None).unwrap();
        conn.execute_batch(
            "INSERT INTO block (block_id, note_path, position, text, text_hash, first_seen_at, last_seen_at, extracted_hash)
               VALUES ('spor', 'spor.md', 0, 'x', 'h1', 't', 't', 'h1'), ('one', 'one.md', 0, 'y', 'h2', 't', 't', 'h2');
             INSERT INTO task (task_id, title, date, status, origin, block_id, item_signature, created_at, updated_at) VALUES
               ('s1', 'Spor', '2026-10-25', 'done', 'extracted', 'spor', 'action:spor', 't', 't'),
               ('s2', 'Spor', '2026-10-26', 'open', 'extracted', 'spor', 'action:spor', 't', 't'),
               ('s3', 'Spor', '2026-10-28', 'open', 'extracted', 'spor', 'action:spor', 't', 't'),
               ('s4', 'Spor', '2026-10-29', 'open', 'extracted', 'spor', 'action:spor', 't', 't'),
               ('s5', 'Spor', '2026-10-30', 'open', 'extracted', 'spor', 'action:spor', 't', 't'),
               ('o1', 'Dişçi', '2026-10-27', 'open', 'extracted', 'one', 'action:dişçi', 't', 't');",
        )
        .unwrap();
        migrate(&mut conn, PLA_MIGRATIONS, None).unwrap();
        let hash = |id: &str| -> Option<String> { conn.query_row("SELECT extracted_hash FROM block WHERE block_id = ?1", [id], |r| r.get(0)).unwrap() };
        assert_eq!((hash("spor"), hash("one")), (None, Some("h2".into())));
        let queued: Vec<String> =
            conn.prepare("SELECT note_path FROM extraction_queue").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(queued, ["spor.md"]);
        let tasks: i64 = conn.query_row("SELECT count(*) FROM task", [], |r| r.get(0)).unwrap();
        assert_eq!(tasks, 6, "the migration only queues; nothing is deleted");
    }

    #[test]
    fn the_phones_model_work_gets_its_own_job_row_and_the_others_stay() {
        // mobile M6 Task 6.1: the CHECK on job_type did not know `daily_model`
        let tmp = tempfile::tempdir().unwrap();
        let mut conn = connect(&tmp.path().join("pla.db")).unwrap();
        migrate(&mut conn, &PLA_MIGRATIONS[..14], None).unwrap();
        conn.execute("INSERT INTO job_run VALUES ('daily_maintenance', 's', 'a', 'e', 2)", []).unwrap();
        migrate(&mut conn, PLA_MIGRATIONS, None).unwrap();
        let row: (String, String, String, i64) = conn
            .query_row("SELECT last_success_at, last_attempt_at, last_error, attempts FROM job_run WHERE job_type = 'daily_maintenance'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!(row, ("s".into(), "a".into(), "e".into(), 2));
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-22T10:00:00+03:00").unwrap();
        assert!(crate::jobs::job_due(&conn, crate::jobs::DAILY_MODEL, now.date_naive()).unwrap());
        crate::jobs::record_success(&conn, crate::jobs::DAILY_MODEL, now).unwrap();
        assert!(!crate::jobs::job_due(&conn, crate::jobs::DAILY_MODEL, now.date_naive()).unwrap(), "once a day");
    }

    #[test]
    fn writers_wait_instead_of_failing_when_busy() {
        // Final review I6
        let tmp = tempfile::tempdir().unwrap();
        let dbs = open_databases(tmp.path()).unwrap();
        let ms: i64 = dbs.pla.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).unwrap();
        assert!(ms >= 5000, "busy_timeout {ms}");
    }
}
