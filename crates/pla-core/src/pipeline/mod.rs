//! The extraction pipeline: note → blocks → model → items in pla.db (SRS FR-EXT).
//! Runs headless; the UI (F4) only enqueues notes and calls `process_queue`.

pub mod blocks;
pub mod items;
pub mod matching;

use std::collections::{HashSet, VecDeque};

use chrono::{DateTime, FixedOffset, Local, NaiveDate, TimeDelta};
use rusqlite::{params, Connection, OptionalExtension};

use crate::extraction::{extract_block, section_of, Source, ValidationSettings, MAY_HOLD_MORE};
use crate::llm::LlmError;
use crate::notes::{daily_note_date, is_checked_item, is_excluded, is_generated, list_user_notes, split_blocks};
use crate::vault::Vault;

pub use items::{ItemRef, Outcome};

/// Longer blocks (pasted articles, transcripts) do not fit the model's context; they go to Review.
pub const MAX_BLOCK_CHARS: usize = 2000;

/// The model, as seen by the pipeline. `llm::ModelHost` is the real one; tests script answers.
pub trait Extractor {
    fn extract_raw(&mut self, reference: NaiveDate, text: &str) -> Result<String, LlmError>;
    /// Called about once a second while nothing else happens (lets the host stop an idle model, FR-MDL-013).
    fn tick(&mut self) {}
    fn is_running(&self) -> bool {
        false
    }
    /// Stops the model process now, if one runs (the phone is short of memory, MOB-PLT-006); the
    /// next call starts it again.
    fn stop_model(&mut self) {}
    /// A switch that stops the call in flight (removing the model, a question, pause, closing):
    /// once set, `extract_raw` returns `LlmError::Cancelled` within about a second.
    fn set_interrupt(&mut self, _flag: std::sync::Arc<std::sync::atomic::AtomicBool>) {}
    /// Who hears that the model process starts, and how that went (FR-MDL-014).
    fn set_start_listener(&mut self, _listener: crate::llm::OnStart) {}
    /// The same model for the Q&A panel (FR-QA-003), when this extractor has one.
    fn chat_model(&mut self) -> Option<&mut dyn crate::qa::ChatModel> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipelineSettings {
    pub similarity_threshold: f64,
    pub validation: ValidationSettings,
    /// Who claims queued notes in this run (`claim_next`); the desktop worker is the only one there.
    pub queue_owner: &'static str,
    /// How long a claim holds before another worker may take the note over.
    pub lease: chrono::TimeDelta,
    /// With sync on, how long an outside change waits for another device's extraction claim
    /// before this device extracts it (spec §9.3).
    pub claim_wait: chrono::TimeDelta,
}

impl Default for PipelineSettings {
    fn default() -> Self {
        Self {
            similarity_threshold: 0.6,
            validation: ValidationSettings::default(),
            queue_owner: DESKTOP_OWNER,
            lease: chrono::TimeDelta::minutes(DEFAULT_LEASE_MINUTES),
            claim_wait: chrono::TimeDelta::minutes(crate::sync::claims::CLAIM_WAIT_MINUTES),
        }
    }
}

/// The queue owner name of the desktop worker.
pub const DESKTOP_OWNER: &str = "desktop";
/// A claim's default length: far longer than one note takes, so only a dead worker's claim runs out.
pub const DEFAULT_LEASE_MINUTES: i64 = 30;

#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Default)]
pub struct RunReport {
    pub notes_done: usize,
    pub blocks_extracted: usize,
    pub outcomes: Vec<(String, Outcome)>,
    /// Set when the run stopped because the model failed; the rest stays queued (FR-EXT-022).
    pub model_error: Option<String>,
}

/// How a note got queued (mobile spec §8.2, MOB-BG-008): an edit made on this device is
/// `Interactive` and goes first; outside changes and the catch-up at start are `Auto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Interactive,
    Auto,
}

impl Channel {
    fn as_str(self) -> &'static str {
        match self {
            Channel::Interactive => "interactive",
            Channel::Auto => "auto",
        }
    }
}

/// The order queued notes are taken in: this device's edits first, then fewest attempts, oldest.
const QUEUE_ORDER: &str = "channel = 'interactive' DESC, attempts, queued_at, note_path";

/// Queues `note_path` as an outside change (`Channel::Auto`).
pub fn enqueue(conn: &Connection, note_path: &str, now: DateTime<FixedOffset>) -> rusqlite::Result<()> {
    enqueue_on(conn, note_path, Channel::Auto, now)
}

/// Queues `note_path` on `channel`. A note already queued keeps the more urgent channel: an
/// outside change never moves this device's edit back behind the catch-up.
pub fn enqueue_on(conn: &Connection, note_path: &str, channel: Channel, now: DateTime<FixedOffset>) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO extraction_queue (note_path, queued_at, channel) VALUES (?1, ?2, ?3)
         ON CONFLICT (note_path) DO UPDATE SET generation = generation + 1,
             channel = CASE WHEN excluded.channel = 'interactive' THEN 'interactive' ELSE channel END",
        params![note_path, now.to_rfc3339(), channel.as_str()],
    )?;
    Ok(())
}

/// Whether an edit made on this device waits for the model (the phone then starts its service).
pub fn has_interactive(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM extraction_queue WHERE channel = 'interactive')", [], |r| r.get(0))
}

/// A note PLA has never read is extracted only when it changed within this many days: an existing
/// vault of 10 000 notes was days of model work on the reference machine (M6, owner decision a).
pub const NEW_NOTE_DAYS: i64 = 30;

/// Queues every user note (first run, or after the app was closed while notes changed), and every
/// known note that is no longer on disk, so its items get marked (FR-VLT-019). The note changed last
/// goes first (user test finding Y9): the model may need days for a vault that was there before it.
pub fn enqueue_all(vault: &Vault, conn: &Connection, now: DateTime<FixedOffset>) -> Result<usize, PipelineError> {
    let changed = |n: &str| std::fs::metadata(vault.root.join(n)).and_then(|m| m.modified()).ok();
    let mut notes: Vec<(Option<std::time::SystemTime>, String)> = list_user_notes(vault)?.into_iter().map(|n| (changed(&n), n)).collect();
    let known: HashSet<String> =
        conn.prepare("SELECT DISTINCT note_path FROM block WHERE missing = 0")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let since: std::time::SystemTime = (now - chrono::Duration::days(NEW_NOTE_DAYS)).into();
    // gone from disk, or no longer the user's (moved into templates/, renamed to a conflict copy)
    let listed: HashSet<&String> = notes.iter().map(|(_, n)| n).collect();
    let gone = |n: &&String| !listed.contains(n) && (!vault.root.join(n).exists() || is_excluded(n, &vault.config.folders));
    let gone: Vec<String> = known.iter().filter(gone).cloned().collect();
    // A note PLA wrote itself (FR-EXT-001) that never had blocks has nothing to extract: leaving it
    // out keeps "waiting for the model" honest. One that had blocks is still queued, so its items
    // are marked as having lost their source.
    let recent = |at: &Option<std::time::SystemTime>| at.is_some_and(|t| t >= since);
    notes.retain(|(at, n)| known.contains(n) || (recent(at) && !std::fs::read_to_string(vault.root.join(n)).is_ok_and(|t| is_generated(&t))));
    notes.sort_by(|(at, n), (bt, m)| bt.cmp(at).then_with(|| n.cmp(m)));
    let order: Vec<String> = gone.into_iter().chain(notes.into_iter().map(|(_, n)| n)).collect();
    // `QUEUE_ORDER` goes by the time a note was queued: a millisecond each, the last one at `now`, so
    // an outside change that comes later is behind them. A note still waiting from before takes its new
    // place; this device's edits stay ahead of all of them.
    crate::db::atomically(conn, "enqueue_all", || {
        for (i, note) in order.iter().enumerate() {
            let place = now - TimeDelta::milliseconds((order.len() - 1 - i) as i64);
            conn.execute(
                "INSERT INTO extraction_queue (note_path, queued_at, channel) VALUES (?1, ?2, 'auto')
                 ON CONFLICT (note_path) DO UPDATE SET generation = generation + 1,
                     queued_at = CASE WHEN channel = 'auto' THEN excluded.queued_at ELSE queued_at END",
                params![note, place.to_rfc3339()],
            )?;
        }
        Ok::<_, rusqlite::Error>(())
    })?;
    Ok(order.len())
}

pub fn queued_notes(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare(&format!("SELECT note_path FROM extraction_queue ORDER BY {QUEUE_ORDER}"))?.query_map([], |r| r.get(0))?.collect()
}

/// Queued notes that may be extracted now: not waiting for another device's claim (Task 5.6). The
/// worker reports this count, so the phone's service does not stay up for notes that only wait.
pub fn due_count(conn: &Connection, now: DateTime<FixedOffset>) -> rusqlite::Result<usize> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM extraction_queue WHERE not_before IS NULL OR not_before <= ?1", [lease_time(now)], |r| r.get(0))?;
    Ok(n.max(0) as usize)
}

/// When the first waiting note becomes due, if any waits past `now`.
pub fn next_deferred(conn: &Connection, now: DateTime<FixedOffset>) -> rusqlite::Result<Option<DateTime<FixedOffset>>> {
    let next: Option<String> = conn.query_row("SELECT MIN(not_before) FROM extraction_queue WHERE not_before > ?1", [lease_time(now)], |r| r.get(0))?;
    Ok(next.and_then(|t| DateTime::parse_from_rfc3339(&t).ok()))
}

/// A lease time as stored in `extraction_queue.lease_until`: UTC, fixed width, so text order is time order.
fn lease_time(t: DateTime<FixedOffset>) -> String {
    t.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Claims the next queued note nobody holds (or whose claim ran out before `now`) for `owner` until
/// `now + stale_after`, in one statement, so two workers on two connections never get the same note.
/// A note `owner` already holds is not returned again: the caller releases it when done.
pub fn claim_next(conn: &Connection, owner: &str, stale_after: chrono::TimeDelta, now: DateTime<FixedOffset>) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        &format!(
            "UPDATE extraction_queue SET lease_owner = ?1, lease_until = ?2
             WHERE note_path = (SELECT note_path FROM extraction_queue
                                WHERE lease_owner IS NULL OR lease_until IS NULL OR lease_until < ?3
                                ORDER BY {QUEUE_ORDER} LIMIT 1)
             RETURNING note_path"
        ),
        params![owner, lease_time(now + stale_after), lease_time(now)],
        |r| r.get(0),
    )
    .optional()
}

/// Claims `note` for `owner` when it is still queued and free, already `owner`'s, or its claim ran
/// out; returns the queue generation it was claimed at.
fn claim_note(conn: &Connection, note: &str, owner: &str, stale_after: chrono::TimeDelta, now: DateTime<FixedOffset>) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "UPDATE extraction_queue SET lease_owner = ?2, lease_until = ?3
         WHERE note_path = ?1 AND (lease_owner IS NULL OR lease_owner = ?2 OR lease_until IS NULL OR lease_until < ?4)
         RETURNING generation",
        params![note, owner, lease_time(now + stale_after), lease_time(now)],
        |r| r.get(0),
    )
    .optional()
}

/// Lets go of `note` if `owner` still holds it (it stays queued for the next run).
fn release_note(conn: &Connection, note: &str, owner: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE extraction_queue SET lease_owner = NULL, lease_until = NULL WHERE note_path = ?1 AND lease_owner = ?2", params![note, owner])?;
    Ok(())
}

/// Drops every claim `owner` holds: a worker calls it when it starts, since claims left from a run
/// that died are its own unfinished work. Returns how many notes were released.
pub fn release_claims(conn: &Connection, owner: &str) -> rusqlite::Result<usize> {
    conn.execute("UPDATE extraction_queue SET lease_owner = NULL, lease_until = NULL WHERE lease_owner = ?1", [owner])
}

/// A write transaction that takes the write lock at once. With two connections (worker and task
/// panel) a deferred transaction that reads and then writes can fail immediately with
/// SQLITE_BUSY_SNAPSHOT; an immediate one waits for `busy_timeout` instead.
pub fn write_tx(conn: &mut Connection) -> rusqlite::Result<rusqlite::Transaction<'_>> {
    conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
}

/// FR-VLT-019: the note's blocks are missing, their items kept and marked; a note that comes back
/// within a day takes them again.
fn mark_note_gone(conn: &mut Connection, note: &str, now: DateTime<FixedOffset>) -> Result<(), PipelineError> {
    let tx = write_tx(conn)?;
    blocks::mark_note_missing(&tx, note, now)?;
    tx.commit()?;
    Ok(())
}

/// Processes queued notes in one model session (FR-EXT-008). Only changed blocks reach the model.
pub fn process_queue(
    vault: &Vault,
    conn: &mut Connection,
    extractor: &mut dyn Extractor,
    settings: &PipelineSettings,
    now: DateTime<FixedOffset>,
) -> Result<RunReport, PipelineError> {
    process_queue_with(vault, conn, extractor, settings, now, &mut Vec::new, &mut |_, _| {})
}

/// The queue as a run takes it: vanished notes first, so a renamed note can take over their blocks
/// (decision 2026-10-02), without those the run is `done` with.
fn next_notes(vault: &Vault, conn: &Connection, done: &HashSet<String>) -> rusqlite::Result<VecDeque<String>> {
    let mut queue = queued_notes(conn)?;
    queue.retain(|note| !done.contains(note));
    queue.sort_by_key(|note| vault.root.join(note).exists());
    Ok(queue.into())
}

/// `process_queue`, reporting each note's outcomes as soon as the note is done (the UI shows them
/// with an Undo action while a long run continues, FR-EXT-015).
///
/// The queue is read again whenever it may have changed, so what the user writes during a run of
/// hours is next, not last (user test finding Y9). `edited` gives the notes edited on this device
/// since it was last asked, before each note. A note is taken once a run, however often it is queued
/// again, unless the user edited it again.
pub fn process_queue_with(
    vault: &Vault,
    conn: &mut Connection,
    extractor: &mut dyn Extractor,
    settings: &PipelineSettings,
    started: DateTime<FixedOffset>,
    edited: &mut dyn FnMut() -> Vec<String>,
    on_note: &mut dyn FnMut(&str, &[Outcome]),
) -> Result<RunReport, PipelineError> {
    let mut report = RunReport::default();
    // A device that just turned sync on reads the other devices' logs before it extracts anything (MOB-SYN-008).
    if crate::sync::join::extraction_waits(conn)? {
        return Ok(report);
    }
    let clock = std::time::SystemTime::now(); // an `Instant` stands still while the computer sleeps
    let mut done: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    let mut read_at: Option<i64> = None;
    loop {
        // "Tomorrow" in a note written during the run is counted from the day it was written.
        let now = started + TimeDelta::from_std(clock.elapsed().unwrap_or_default()).unwrap_or_default();
        let edits = edited();
        for note in &edits {
            enqueue_on(conn, note, Channel::Interactive, now)?;
            done.remove(note);
        }
        // Changes when another connection wrote to the database: reading 2,000 notes after each note would cost more.
        let version: i64 = conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        if read_at != Some(version) || !edits.is_empty() {
            queue = next_notes(vault, conn, &done)?;
            read_at = Some(version);
        }
        let Some(note) = queue.pop_front() else { break };
        done.insert(note.clone());
        // A rename in the UI moves the queue row meanwhile (fileops); the new path is queued under its own name.
        // Another worker holding the note keeps it (Android plan Task 1.4).
        let owner = settings.queue_owner;
        // Waiting for another device's claim (Task 5.6): not yet.
        let waiting: Option<String> =
            conn.query_row("SELECT not_before FROM extraction_queue WHERE note_path = ?1", [&note], |r| r.get(0)).optional()?.flatten();
        if waiting.as_deref().is_some_and(|t| t > lease_time(now).as_str()) {
            continue;
        }
        let Some(generation) = claim_note(conn, &note, owner, settings.lease, now)? else {
            continue;
        };
        let path = vault.root.join(&note);
        let mut written = None;
        // Gone, excluded (moved into templates/, a conflict copy) or written by PLA: the note no
        // longer says its items, so they lose their source (architecture review M6).
        let text = if is_excluded(&note, &vault.config.folders) {
            mark_note_gone(conn, &note, now)?;
            None
        } else {
            match std::fs::metadata(&path).and_then(|meta| {
                written = meta.modified().ok().map(|t| DateTime::<Local>::from(t).fixed_offset());
                std::fs::read_to_string(&path)
            }) {
                Ok(text) if !is_generated(&text) => Some(text),
                Ok(_) => {
                    mark_note_gone(conn, &note, now)?;
                    None
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    mark_note_gone(conn, &note, now)?;
                    None
                }
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => None, // FR-VLT-016: not UTF-8, left alone
                Err(e) => {
                    // Locked or unreadable right now: try again next run, keep going with the others.
                    conn.execute("UPDATE extraction_queue SET attempts = attempts + 1, last_error = ?1 WHERE note_path = ?2", params![e.to_string(), note])?;
                    release_note(conn, &note, owner)?;
                    continue;
                }
            }
        };

        let first_outcome = report.outcomes.len();
        if let Some(text) = text {
            let tx = write_tx(conn)?;
            let synced = blocks::sync_note_blocks(
                &tx,
                &note,
                &split_blocks(&text),
                daily_note_date(&note, &vault.config.folders),
                written,
                now,
                settings.similarity_threshold,
            )?;
            tx.commit()?;

            let adopted = match adopt_claimed_blocks(conn, &note, &synced, waiting.is_some(), settings, now)? {
                Some(adopted) => adopted,
                None => {
                    // An outside change of a shared vault: give the other device time to say it extracted it.
                    release_note(conn, &note, owner)?;
                    continue;
                }
            };
            for block in synced.iter().filter(|b| b.needs_extraction && !adopted.contains(&b.block_id)) {
                if is_checked_item(&block.text) {
                    blocks::mark_extracted(conn, &block.block_id)?;
                    continue;
                }
                let found = if block.text.chars().count() > MAX_BLOCK_CHARS {
                    Err("block too long for the model".to_owned())
                } else {
                    let source = Source { block: &block.text, section: section_of(&text, &block.text), reference: block.reference_date };
                    match extract_block(&source, &mut |piece| extractor.extract_raw(block.reference_date, piece)) {
                        Ok(found) => Ok(found),
                        // The server refused or gave up on this block: its problem, not the run's (FR-EXT-022 covers outages).
                        Err(e) if e.is_about_the_text() => Err(e.to_string()),
                        Err(e) => {
                            conn.execute(
                                "UPDATE extraction_queue SET attempts = attempts + 1, last_error = ?1 WHERE note_path = ?2",
                                params![e.to_string(), note],
                            )?;
                            release_note(conn, &note, owner)?;
                            report.model_error = Some(e.to_string());
                            let done: Vec<Outcome> = report.outcomes[first_outcome..].iter().map(|(_, o)| o.clone()).collect();
                            if !done.is_empty() {
                                on_note(&note, &done); // what this note already added still gets its Undo
                            }
                            return Ok(report);
                        }
                    }
                };
                let tx = write_tx(conn)?;
                let outcomes = match found {
                    Err(problem) => vec![items::record_block_problem(&tx, &block.block_id, &problem, now)?],
                    Ok(found) => {
                        let mut outcomes = items::apply_block_items(
                            &tx,
                            &block.block_id,
                            block.reference_date,
                            &found.extraction,
                            &settings.validation,
                            block.first_sight.then(|| now.date_naive()),
                            now,
                        )?;
                        if let Some(bad) = &found.unreadable {
                            outcomes.push(items::record_unreadable_answer(&tx, &block.block_id, &bad.answer, &bad.reason, now)?);
                        }
                        if found.more {
                            outcomes.push(items::record_block_problem(&tx, &block.block_id, MAY_HOLD_MORE, now)?);
                        }
                        outcomes
                    }
                };
                blocks::mark_extracted(&tx, &block.block_id)?;
                tx.commit()?;
                report.blocks_extracted += 1;
                report.outcomes.extend(outcomes.into_iter().map(|o| (note.clone(), o)));
            }
        }
        let note_outcomes: Vec<Outcome> = report.outcomes[first_outcome..].iter().map(|(_, o)| o.clone()).collect();
        if !note_outcomes.is_empty() {
            on_note(&note, &note_outcomes);
        }
        // Only if nobody re-queued the note meanwhile (an edit during processing must not be lost).
        conn.execute("DELETE FROM extraction_queue WHERE note_path = ?1 AND generation = ?2", params![note, generation])?;
        conn.execute("UPDATE extraction_queue SET not_before = NULL WHERE note_path = ?1", [&note])?;
        release_note(conn, &note, owner)?;
        report.notes_done += 1;
    }
    Ok(report)
}

/// With sync on (spec §9.3, MOB-SYN-003): blocks another device already extracted are marked
/// extracted here without the model (their items come from that device's log) and returned. `None`
/// when the note must wait for claims: it is an outside change (`Auto`), another device is known,
/// a block is still unclaimed, and the note has not waited yet; the wait is then set.
fn adopt_claimed_blocks(
    conn: &Connection,
    note: &str,
    synced: &[blocks::SyncedBlock],
    waited: bool,
    settings: &PipelineSettings,
    now: DateTime<FixedOffset>,
) -> rusqlite::Result<Option<HashSet<String>>> {
    let mut adopted = std::collections::HashSet::new();
    if !crate::sync::outbox::is_enabled(conn)? {
        return Ok(Some(adopted));
    }
    let mut unclaimed = false;
    for block in synced.iter().filter(|b| b.needs_extraction && !is_checked_item(&b.text)) {
        if crate::sync::claims::claimed_elsewhere(conn, &block.block_id)? {
            // Muted: taking over another device's claim is not a claim of this device.
            crate::sync::outbox::with_muted(conn, || blocks::mark_extracted(conn, &block.block_id))?;
            adopted.insert(block.block_id.clone());
        } else {
            unclaimed = true;
        }
    }
    let channel: Option<String> = conn.query_row("SELECT channel FROM extraction_queue WHERE note_path = ?1", [note], |r| r.get(0)).optional()?;
    if unclaimed && !waited && channel.as_deref() != Some("interactive") && crate::sync::claims::other_devices_known(conn)? {
        conn.execute("UPDATE extraction_queue SET not_before = ?1 WHERE note_path = ?2", params![lease_time(now + settings.claim_wait), note])?;
        return Ok(None);
    }
    Ok(Some(adopted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::vault::open_vault;
    use std::collections::HashMap;

    struct Scripted {
        answers: HashMap<String, String>,
        calls: Vec<(NaiveDate, String)>,
        down: bool,
        rejects: HashMap<String, u16>,
        /// Enqueues this note through a second connection during the first call (an edit arriving mid-run).
        side_enqueue: Option<(Connection, String)>,
        /// The channel of `side_enqueue`.
        side_channel: Option<Channel>,
    }

    impl Scripted {
        fn new(pairs: &[(&str, &str)]) -> Self {
            Self {
                answers: pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
                calls: Vec::new(),
                down: false,
                rejects: HashMap::new(),
                side_enqueue: None,
                side_channel: None,
            }
        }
    }

    impl Extractor for Scripted {
        fn extract_raw(&mut self, reference: NaiveDate, text: &str) -> Result<String, LlmError> {
            if self.down {
                return Err(LlmError::Http("connection refused".into()));
            }
            if let Some((side, note)) = self.side_enqueue.take() {
                enqueue_on(&side, &note, self.side_channel.unwrap_or(Channel::Auto), at(T2)).unwrap();
            }
            if let Some(code) = self.rejects.get(text) {
                return Err(LlmError::Status(*code));
            }
            self.calls.push((reference, text.to_owned()));
            Ok(self.answers.get(text).cloned().unwrap_or_else(|| r#"{"items": []}"#.into()))
        }
    }

    const T1: &str = "2026-10-06T10:00:00+03:00";
    const T2: &str = "2026-10-07T08:00:00+03:00";
    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }
    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    /// Writes a note "just now": tests simulate `now`, so the real file time is pushed past it
    /// (a file time later than `now` counts as written now).
    fn write(vault: &Vault, rel: &str, body: &[u8]) {
        let p = vault.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, body).unwrap();
        let later = std::time::SystemTime::from(DateTime::parse_from_rfc3339("2030-01-01T00:00:00+03:00").unwrap());
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(later).unwrap();
    }
    fn tasks(conn: &Connection) -> Vec<(String, Option<String>, i64)> {
        conn.prepare("SELECT title, date, source_missing FROM task ORDER BY title")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
    fn run(vault: &Vault, conn: &mut Connection, x: &mut Scripted, now: &str) -> RunReport {
        enqueue_all(vault, conn, at(now)).unwrap();
        process_queue(vault, conn, x, &PipelineSettings::default(), at(now)).unwrap()
    }

    const DENTIST: &str = "Yarın 9'da dişçi.";
    const DENTIST_JSON: &str = r#"{"items": [{"type": "task", "title": "Dişçi", "when": {"day_offset": 1, "time": "09:00"}}]}"#;

    /// A device of a shared vault with sync on; `others` = it has read another device's log.
    fn synced(others: bool) -> (tempfile::TempDir, Vault, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        crate::sync::outbox::set_enabled(&conn, true).unwrap();
        crate::sync::join::mark_bootstrapped(&conn).unwrap();
        if others {
            conn.execute("INSERT INTO sync_cursor (device_id, file, offset) VALUES ('bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', '2026-10.jsonl', 0)", []).unwrap();
        }
        write(&vault, "inbox/a.md", DENTIST.as_bytes());
        (tmp, vault, conn)
    }

    fn minutes_after(base: &str, m: i64) -> DateTime<FixedOffset> {
        at(base) + chrono::TimeDelta::minutes(m)
    }

    fn claims_logged(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM sync_outbox WHERE tbl = 'claim'", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn external_block_waits_for_claim_then_extracts() {
        let (_tmp, vault, mut conn) = synced(true);
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        let settings = PipelineSettings::default();
        enqueue(&conn, "inbox/a.md", at(T1)).unwrap();
        let first = process_queue(&vault, &mut conn, &mut x, &settings, at(T1)).unwrap();
        assert_eq!((first.notes_done, x.calls.len()), (0, 0), "waits for another device's claim");
        assert_eq!(queued_notes(&conn).unwrap(), ["inbox/a.md"]);
        process_queue(&vault, &mut conn, &mut x, &settings, minutes_after(T1, 5)).unwrap();
        assert!(x.calls.is_empty(), "still within the 10 minutes");
        process_queue(&vault, &mut conn, &mut x, &settings, minutes_after(T1, 11)).unwrap();
        assert_eq!(x.calls.len(), 1, "no claim came: this device extracts it");
        assert_eq!(tasks(&conn).len(), 1);
        assert!(queued_notes(&conn).unwrap().is_empty());
        assert_eq!(claims_logged(&conn), 1, "and says so in its log");
    }

    #[test]
    fn claimed_block_is_not_extracted_again() {
        let (_tmp, vault, mut conn) = synced(true);
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        let settings = PipelineSettings::default();
        enqueue(&conn, "inbox/a.md", at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &settings, at(T1)).unwrap();
        // The other device's claim arrives while the note waits.
        let hash: String = conn.query_row("SELECT text_hash FROM block WHERE note_path = 'inbox/a.md'", [], |r| r.get(0)).unwrap();
        crate::sync::claims::record(&conn, "inbox/a.md", &hash, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "x").unwrap();
        process_queue(&vault, &mut conn, &mut x, &settings, minutes_after(T1, 3)).unwrap();
        assert_eq!(x.calls.len(), 0, "a waiting note is not taken before its time");
        let report = process_queue(&vault, &mut conn, &mut x, &settings, minutes_after(T1, 11)).unwrap();
        assert_eq!((report.notes_done, x.calls.len()), (1, 0), "the claimed block is not sent to the model");
        let extracted: bool = conn.query_row("SELECT extracted_hash = text_hash FROM block WHERE note_path = 'inbox/a.md'", [], |r| r.get(0)).unwrap();
        assert!(extracted);
        assert_eq!(claims_logged(&conn), 0, "taking over a claim is not a claim");
    }

    #[test]
    fn a_claim_found_at_once_needs_no_wait() {
        let (_tmp, vault, mut conn) = synced(true);
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        // The claim came before the note did.
        let hash = crate::util::content_hash(DENTIST.as_bytes());
        crate::sync::claims::record(&conn, "inbox/a.md", &hash, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "x").unwrap();
        enqueue(&conn, "inbox/a.md", at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        let stored: String = conn.query_row("SELECT text_hash FROM block WHERE note_path = 'inbox/a.md'", [], |r| r.get(0)).unwrap();
        assert_eq!(stored, hash, "a block's signature is the hash of its text");
        assert!(queued_notes(&conn).unwrap().is_empty() && x.calls.is_empty());
    }

    #[test]
    fn a_device_that_just_turned_sync_on_extracts_nothing_before_its_first_round() {
        let (_tmp, vault, mut conn) = synced(false);
        conn.execute("DELETE FROM sync_state WHERE key = 'bootstrapped'", []).unwrap();
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        enqueue_on(&conn, "inbox/a.md", Channel::Interactive, at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert!(x.calls.is_empty());
        assert_eq!(queued_notes(&conn).unwrap(), ["inbox/a.md"], "kept for after the round");
        crate::sync::cycle::run_once(&conn, &vault.root, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1_759_734_000_000).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(x.calls.len(), 1);
    }

    #[test]
    fn a_waiting_note_is_not_due_until_its_time() {
        let (_tmp, _vault, conn) = synced(true);
        enqueue_on(&conn, "inbox/a.md", Channel::Auto, at(T1)).unwrap();
        assert_eq!(due_count(&conn, at(T1)).unwrap(), 1);
        let later = at(T1) + chrono::TimeDelta::minutes(10);
        conn.execute("UPDATE extraction_queue SET not_before = ?1", [lease_time(later)]).unwrap();
        assert_eq!(due_count(&conn, at(T1)).unwrap(), 0);
        assert_eq!(next_deferred(&conn, at(T1)).unwrap(), Some(later));
        assert_eq!(due_count(&conn, later).unwrap(), 1);
        assert_eq!(next_deferred(&conn, later).unwrap(), None);
    }

    #[test]
    fn own_editor_block_is_extracted_without_waiting() {
        let (_tmp, vault, mut conn) = synced(true);
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        enqueue_on(&conn, "inbox/a.md", Channel::Interactive, at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(x.calls.len(), 1);
    }

    #[test]
    fn a_device_alone_does_not_wait() {
        let (_tmp, vault, mut conn) = synced(false);
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        enqueue(&conn, "inbox/a.md", at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(x.calls.len(), 1);
    }

    #[test]
    fn a_pasted_program_gives_no_workouts_item_by_item() {
        // the real window: each list item is a block, and "- Squat: 4x5" alone looked done today
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "inbox/Program.md", "Güç 2 (Pazartesi)\n- Squat: 4x5\n- Deadlift: 3-4x5 (RPE 8)\n\nBugün bench press 4x6 60 kg yaptım.\n".as_bytes());
        let squat = r#"{"items":[{"type":"metric","metric":{"kind":"workout","exercise":"squat","sets":4,"reps":5}}]}"#;
        let bench = r#"{"items":[{"type":"metric","metric":{"kind":"workout","exercise":"bench press","sets":4,"reps":6,"value":60,"unit":"kg"}}]}"#;
        let mut x = Scripted::new(&[("- Squat: 4x5", squat), ("Bugün bench press 4x6 60 kg yaptım.", bench)]);
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        let exercises: Vec<String> = conn
            .prepare("SELECT json_extract(value_json, '$.exercise') FROM metric_record")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(exercises, ["bench press"], "the log stays, the program's items go");
    }

    #[test]
    fn a_note_that_asks_for_a_reminder_gets_one() {
        // user test finding B-02: the model calls it a task, and a task never rings
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let asked = "Yarın saat 15:00'te faturayı ödemeyi hatırlat";
        write(&vault, "inbox/a.md", format!("{asked}\n\n{DENTIST}").as_bytes());
        let bill = r#"{"items": [{"type": "task", "title": "Faturayı öde", "when": {"day_offset": 1, "time": "15:00"}}]}"#;
        run(&vault, &mut conn, &mut Scripted::new(&[(asked, bill), (DENTIST, DENTIST_JSON)]), T1);
        let notify: Vec<(String, Option<String>)> = conn
            .prepare("SELECT title, notify_at FROM task ORDER BY title")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(notify, [("Dişçi".to_owned(), None), ("Faturayı öde".to_owned(), Some("2026-10-07T15:00".to_owned()))]);
    }

    /// What the model answers for lines that are one task each: a task per line, `max_items` at most.
    fn task_per_line(text: &str) -> String {
        let items: Vec<_> = text.lines().take(crate::extraction::max_items()).map(|l| serde_json::json!({ "type": "task", "title": l })).collect();
        serde_json::json!({ "items": items }).to_string()
    }

    /// Answers every text with `answer`, and with an error from call `fails_at` on.
    struct Answering {
        answer: fn(&str) -> String,
        calls: Vec<(NaiveDate, String)>,
        fails_at: Option<(usize, fn() -> LlmError)>,
    }

    impl Answering {
        fn new(answer: fn(&str) -> String) -> Self {
            Self { answer, calls: Vec::new(), fails_at: None }
        }
    }

    impl Extractor for Answering {
        fn extract_raw(&mut self, reference: NaiveDate, text: &str) -> Result<String, LlmError> {
            if let Some((_, error)) = self.fails_at.filter(|(n, _)| self.calls.len() >= *n) {
                return Err(error());
            }
            self.calls.push((reference, text.to_owned()));
            Ok((self.answer)(text))
        }
    }

    const TEN: &str = "Faturayı öde\nAnnemi ara\nÇöpü çıkar\nKitapları iade et\nBerberden randevu al\nArabayı yıkat\nKargoyu gönder\nPasaport başvurusu yap\nÇiçekleri sula\nRapor yaz";

    fn extract_note(text: &str, x: &mut Answering) -> (tempfile::TempDir, Connection, RunReport) {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "inbox/a.md", text.as_bytes());
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        let report = process_queue(&vault, &mut conn, x, &PipelineSettings::default(), at(T1)).unwrap();
        (tmp, conn, report)
    }

    #[test]
    fn ten_tasks_in_one_block_are_ten_tasks() {
        // user test finding Y10: the answer holds five, and the other five were lost without a word
        let mut x = Answering::new(task_per_line);
        let (_tmp, conn, report) = extract_note(TEN, &mut x);
        assert_eq!(tasks(&conn).len(), 10);
        assert_eq!(report.blocks_extracted, 1);
        assert_eq!(x.calls.iter().map(|c| c.1.lines().count()).collect::<Vec<_>>(), [10, 4, 4, 2], "the block, then four lines at a time");
        assert!(x.calls.iter().all(|c| c.0 == d("2026-10-06")), "the same reference date");
        let blocks: i64 = conn.query_row("SELECT COUNT(DISTINCT block_id) FROM task WHERE block_id = (SELECT block_id FROM block)", [], |r| r.get(0)).unwrap();
        assert_eq!(blocks, 1, "every item belongs to the whole block");
        assert!(queued_notes(&conn).unwrap().is_empty());
    }

    #[test]
    fn an_answer_cut_off_is_asked_for_in_pieces() {
        // more than `max_tokens` of JSON is no JSON; it went to Review as a whole
        let mut x = Answering::new(|text| if text.lines().count() > 4 { r#"{"items": [{"type": "ta"#.into() } else { task_per_line(text) });
        let (_tmp, conn, _) = extract_note(TEN, &mut x);
        assert_eq!(tasks(&conn).len(), 10);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM review_item", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        // one line that stays unreadable goes to Review; the others are kept
        let mut x = Answering::new(|text| if text.contains("Rapor") { r#"{"items": [{"type": "ta"#.into() } else { task_per_line(text) });
        let (_tmp, conn, _) = extract_note(TEN, &mut x);
        assert_eq!(tasks(&conn).len(), 9);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM review_item", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn a_stop_or_an_error_between_the_pieces_applies_nothing() {
        let mut x = Answering { fails_at: Some((2, || LlmError::Cancelled)), ..Answering::new(task_per_line) };
        let (_tmp, conn, report) = extract_note(TEN, &mut x);
        assert!(tasks(&conn).is_empty());
        assert!(report.model_error.is_some());
        assert_eq!(queued_notes(&conn).unwrap(), ["inbox/a.md"], "the note waits for the next run");
    }

    #[test]
    fn a_piece_the_server_gives_up_on_leaves_the_blocks_items_and_an_entry() {
        // review of Task 2, ruling R5: they used to be stored, then everything went to Review
        let mut x = Answering { fails_at: Some((1, || LlmError::Timeout)), ..Answering::new(task_per_line) };
        let (_tmp, conn, report) = extract_note(TEN, &mut x);
        assert_eq!(tasks(&conn).len(), 5);
        assert!(queued_notes(&conn).unwrap().is_empty());
        assert!(matches!(report.outcomes.last(), Some((_, Outcome::Review { reason, .. })) if reason == MAY_HOLD_MORE), "{:?}", report.outcomes);
        let entries = crate::tasks::list_review(&conn).unwrap();
        assert_eq!((entries.len(), entries[0].is_action, entries[0].block_text.as_deref()), (1, false, Some(TEN)));
    }

    #[test]
    fn a_line_about_yesterday_does_not_write_a_workout_twice() {
        // second review of Task 2, N1: the stored squat moved to yesterday, beside itself
        let squat = |_: &str| r#"{"items":[{"type":"metric","metric":{"kind":"workout","exercise":"squat","sets":5,"reps":5}}]}"#.to_owned();
        let mut x = Answering::new(squat);
        let (tmp, mut conn, _) = extract_note("Squat 5x5 yaptım.", &mut x);
        let vault = open_vault(tmp.path()).unwrap();
        write(&vault, "inbox/a.md", "Squat 5x5 yaptım. Dün dinlenmiştim.".as_bytes());
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(x.calls.len(), 2);
        let days: Vec<String> = conn.prepare("SELECT date FROM metric_record").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(days, ["2026-10-06"]);
    }

    #[test]
    fn a_dismissed_word_that_there_may_be_more_does_not_come_back() {
        // ruling R4: one sentence with more plans than an answer holds
        let five = |_: &str| task_per_line("a işi\nb işi\nc işi\nd işi\ne işi");
        let mut x = Answering::new(five);
        let sentence = "Yarın a, b, c, d, e ve f işini yap.";
        let (tmp, mut conn, _) = extract_note(sentence, &mut x);
        let vault = open_vault(tmp.path()).unwrap();
        let entries = crate::tasks::list_review(&conn).unwrap();
        assert_eq!((tasks(&conn).len(), entries.len()), (5, 1));
        crate::tasks::reject_review(&conn, &entries[0].review_id).unwrap();
        write(&vault, "inbox/a.md", format!("{sentence} Tamam mı").as_bytes());
        enqueue_all(&vault, &conn, at(T2)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T2)).unwrap();
        assert!(x.calls.len() > 1);
        assert!(crate::tasks::list_review(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_daily_note_becomes_a_task_once() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "daily/2026/2026-10-05.md", format!("{DENTIST}\n\nBugün çok yorgundum.").as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);

        let report = run(&vault, &mut conn, &mut x, T1);
        assert_eq!(report.notes_done, 1);
        assert_eq!(report.blocks_extracted, 2);
        assert_eq!(x.calls[0].0, d("2026-10-05"), "reference = the daily note's date");
        assert_eq!(tasks(&conn), vec![("Dişçi".into(), Some("2026-10-06".into()), 0)]);
        assert!(queued_notes(&conn).unwrap().is_empty());

        let again = run(&vault, &mut conn, &mut x, T2);
        assert_eq!(again.blocks_extracted, 0, "unchanged blocks are not sent again");
        assert_eq!(x.calls.len(), 2);
    }

    #[test]
    fn editing_the_note_updates_instead_of_duplicating() {
        // Review Focus 1
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let typo = "Yarın 9da dişci.";
        write(&vault, "notes/plan.md", typo.as_bytes());
        let mut x = Scripted::new(&[
            (typo, DENTIST_JSON),
            (DENTIST, r#"{"items": [{"type": "task", "title": "Dişçi randevusu", "when": {"day_offset": 1, "time": "09:00"}}]}"#),
        ]);
        run(&vault, &mut conn, &mut x, T1);
        write(&vault, "notes/plan.md", format!("Önce market.\n\n{DENTIST}").as_bytes());
        run(&vault, &mut conn, &mut x, T2);
        assert_eq!(tasks(&conn), vec![("Dişçi randevusu".into(), Some("2026-10-07".into()), 0)], "reference stays first-seen (T1)");
    }

    #[test]
    fn removing_the_paragraph_or_the_note_keeps_the_task() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/plan.md", format!("{DENTIST}\n\nBaşka.").as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        run(&vault, &mut conn, &mut x, T1);

        write(&vault, "notes/plan.md", b"Ba\xc5\x9fka.");
        run(&vault, &mut conn, &mut x, T2);
        assert_eq!(tasks(&conn)[0].2, 1, "FR-EXT-020");

        std::fs::remove_file(vault.root.join("notes/plan.md")).unwrap();
        enqueue(&conn, "notes/plan.md", at(T2)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T2)).unwrap();
        assert_eq!(tasks(&conn).len(), 1, "FR-EXT-021: never deleted");
        assert!(queued_notes(&conn).unwrap().is_empty());
    }

    #[test]
    fn interactive_is_claimed_before_older_auto() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        enqueue(&conn, "notes/old.md", at(T1)).unwrap();
        enqueue_on(&conn, "notes/edit.md", Channel::Interactive, at(T2)).unwrap();
        assert_eq!(queued_notes(&conn).unwrap(), ["notes/edit.md", "notes/old.md"]);
        assert!(has_interactive(&conn).unwrap());
        let lease = chrono::TimeDelta::minutes(DEFAULT_LEASE_MINUTES);
        assert_eq!(claim_next(&conn, "a", lease, at(T2)).unwrap().as_deref(), Some("notes/edit.md"));
    }

    /// Notes `a` to `d`, one line each that names its note, and a script that remembers the order.
    fn four_notes() -> (tempfile::TempDir, Vault, Connection, Scripted) {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        for name in ["a", "b", "c", "d"] {
            write(&vault, &format!("notes/{name}.md"), name.as_bytes());
        }
        (tmp, vault, conn, Scripted::new(&[]))
    }
    fn read(x: &Scripted) -> String {
        x.calls.iter().map(|(_, text)| text.as_str()).collect()
    }

    #[test]
    fn a_note_written_during_a_long_run_is_next() {
        // User test finding Y9: it waited for the 37 notes the run had started with.
        let (tmp, vault, mut conn, mut x) = four_notes();
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        write(&vault, "notes/yeni.md", b"YENI");
        x.side_enqueue = Some((Connection::open(tmp.path().join(".data/pla.db")).unwrap(), "notes/yeni.md".into()));
        x.side_channel = Some(Channel::Interactive);
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(read(&x), "aYENIbcd");
        assert!(queued_notes(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_note_is_taken_again_in_one_run_only_when_the_user_edits_it() {
        let (tmp, vault, mut conn, mut x) = four_notes();
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        // "a" is queued again while it is read, as by the folder watcher
        x.side_enqueue = Some((Connection::open(tmp.path().join(".data/pla.db")).unwrap(), "notes/a.md".into()));
        let mut asked = 0;
        let mut edited = || {
            asked += 1;
            // after "a" and "b" the user goes on writing "a"
            if asked == 3 {
                write(&vault, "notes/a.md", b"a\n\nA2");
                return vec!["notes/a.md".to_owned()];
            }
            Vec::new()
        };
        process_queue_with(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1), &mut edited, &mut |_, _| {}).unwrap();
        assert_eq!(read(&x), "abA2cd");
        assert!(queued_notes(&conn).unwrap().is_empty());
    }

    #[test]
    fn the_catch_up_starts_with_the_note_changed_last() {
        let (_tmp, vault, mut conn, mut x) = four_notes();
        for (name, day) in [("a", 1), ("b", 4), ("c", 3), ("d", 5)] {
            let then = std::time::SystemTime::from(at(&format!("2026-10-0{day}T09:00:00+03:00")));
            std::fs::File::options().write(true).open(vault.root.join(format!("notes/{name}.md"))).unwrap().set_modified(then).unwrap();
        }
        // Queued before the model was there; since then "a" was edited outside PLA.
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        assert_eq!(queued_notes(&conn).unwrap(), ["notes/d.md", "notes/b.md", "notes/c.md", "notes/a.md"]);
        write(&vault, "notes/a.md", b"a");
        enqueue_all(&vault, &conn, at(T2)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T2)).unwrap();
        assert_eq!(read(&x), "adbc");
    }

    #[test]
    fn auto_enqueue_never_demotes_interactive() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        enqueue_on(&conn, "notes/a.md", Channel::Interactive, at(T1)).unwrap();
        enqueue(&conn, "notes/a.md", at(T2)).unwrap();
        assert!(has_interactive(&conn).unwrap(), "an outside change to the same note keeps it first");
        enqueue(&conn, "notes/b.md", at(T1)).unwrap();
        enqueue_on(&conn, "notes/b.md", Channel::Interactive, at(T2)).unwrap();
        let channel: String = conn.query_row("SELECT channel FROM extraction_queue WHERE note_path = 'notes/b.md'", [], |r| r.get(0)).unwrap();
        assert_eq!(channel, "interactive", "an edit here moves a waiting outside change forward");
    }

    #[test]
    fn model_outage_keeps_the_work_queued() {
        // Review Focus 3: FR-EXT-022
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/plan.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        x.down = true;

        let report = run(&vault, &mut conn, &mut x, T1);
        assert!(report.model_error.as_deref().is_some_and(|e| e.contains("connection refused")));
        assert_eq!(queued_notes(&conn).unwrap(), vec!["notes/plan.md"]);
        let attempts: i64 = conn.query_row("SELECT attempts FROM extraction_queue", [], |r| r.get(0)).unwrap();
        assert_eq!(attempts, 1);
        assert!(tasks(&conn).is_empty());

        x.down = false;
        let report = process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T2)).unwrap();
        assert_eq!(report.model_error, None);
        assert_eq!(tasks(&conn).len(), 1);
        assert_eq!(x.calls[0].0, d("2026-10-06"), "reference = first seen during the failed run");
    }

    #[test]
    fn unreadable_answers_go_to_review_and_are_not_retried() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/plan.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, r#"{"items": [{"type": "ta"#)]);
        let report = run(&vault, &mut conn, &mut x, T1);
        assert!(matches!(&report.outcomes[..], [(_, Outcome::Review { .. })]));
        run(&vault, &mut conn, &mut x, T2);
        assert_eq!(x.calls.len(), 1);
    }

    #[test]
    fn generated_excluded_and_unreadable_notes_are_skipped() {
        // Review Focus 5
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/rapor.md", format!("---\npla_generated: true\n---\n{DENTIST}").as_bytes());
        write(&vault, "templates/gunluk.md", DENTIST.as_bytes());
        write(&vault, "notes/eski.md", b"Yar\xfdn di\xfe\xe7i"); // Windows-1254, not UTF-8
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);

        enqueue(&conn, "templates/gunluk.md", at(T1)).unwrap();
        let report = run(&vault, &mut conn, &mut x, T1);
        assert!(x.calls.is_empty());
        assert!(tasks(&conn).is_empty());
        assert!(queued_notes(&conn).unwrap().is_empty());
        assert_eq!(report.model_error, None);
    }

    #[test]
    fn a_note_that_stops_being_the_users_loses_its_source() {
        // architecture review M6: moved into templates/ or marked pla_generated, the note no longer
        // says its items; they stay, marked like a deleted note's, and come back with the note
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/a.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        run(&vault, &mut conn, &mut x, T1);
        assert_eq!(tasks(&conn)[0].2, 0);

        crate::fileops::move_note(&vault, &conn, "notes/a.md", "templates/a.md").unwrap();
        enqueue(&conn, "templates/a.md", at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(tasks(&conn)[0].2, 1, "moved into templates/");

        crate::fileops::move_note(&vault, &conn, "templates/a.md", "notes/a.md").unwrap();
        enqueue(&conn, "notes/a.md", at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(tasks(&conn), vec![("Dişçi".to_owned(), Some("2026-10-07".to_owned()), 0)], "back again, the same task");

        write(&vault, "notes/a.md", format!("---\npla_generated: true\n---\n{DENTIST}").as_bytes());
        enqueue(&conn, "notes/a.md", at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(tasks(&conn)[0].2, 1, "marked pla_generated");
    }

    #[test]
    fn a_known_note_moved_out_of_the_users_notes_is_queued_again() {
        // architecture review M6: the catch-up finds it too, not only a deleted one
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/a.md", DENTIST.as_bytes());
        run(&vault, &mut conn, &mut Scripted::new(&[(DENTIST, DENTIST_JSON)]), T1);
        crate::fileops::move_note(&vault, &conn, "notes/a.md", "templates/a.md").unwrap();
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        assert_eq!(queued_notes(&conn).unwrap(), vec!["templates/a.md".to_owned()]);
    }

    #[test]
    fn notes_pla_wrote_itself_never_wait_for_the_model() {
        // settings E2E finding: a new vault showed "1 note waiting for the model" for its welcome note
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "inbox/Hoş geldin.md", format!("---\npla_generated: true\n---\n{DENTIST}").as_bytes());
        write(&vault, "notes/benim.md", DENTIST.as_bytes());
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        assert_eq!(queued_notes(&conn).unwrap(), vec!["notes/benim.md".to_owned()]);
    }

    #[test]
    fn a_block_the_model_rejects_does_not_block_the_vault() {
        // Final review C1: a request the server refuses (e.g. too long) is the block's problem, not the run's
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/a.md", b"Sorunlu blok.");
        write(&vault, "notes/b.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        x.rejects.insert("Sorunlu blok.".into(), 400);

        let report = run(&vault, &mut conn, &mut x, T1);
        assert_eq!(report.model_error, None);
        assert_eq!(tasks(&conn).len(), 1, "the other note is processed");
        assert!(queued_notes(&conn).unwrap().is_empty());
        let reviews: i64 = conn.query_row("SELECT COUNT(*) FROM review_item", [], |r| r.get(0)).unwrap();
        assert_eq!(reviews, 1);
        run(&vault, &mut conn, &mut x, T2);
        assert_eq!(x.calls.len(), 1, "the failed block is not retried forever");
    }

    #[test]
    fn an_oversized_block_goes_to_review_without_a_model_call() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/makale.md", "uzun ".repeat(1000).as_bytes());
        let mut x = Scripted::new(&[]);
        let report = run(&vault, &mut conn, &mut x, T1);
        assert!(x.calls.is_empty());
        assert!(matches!(&report.outcomes[..], [(_, Outcome::Review { reason, .. })] if reason.contains("too long")), "{:?}", report.outcomes);
    }

    #[cfg(windows)]
    #[test]
    fn an_unreadable_note_does_not_stop_the_others() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/a.md", b"Kilitli.");
        write(&vault, "notes/b.md", DENTIST.as_bytes());
        let _lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(vault.root.join("notes/a.md")).unwrap();
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        let report = run(&vault, &mut conn, &mut x, T1);
        assert_eq!(tasks(&conn).len(), 1);
        assert_eq!(queued_notes(&conn).unwrap(), vec!["notes/a.md"], "kept for the next run");
        assert_eq!(report.notes_done, 1);
    }

    #[test]
    fn an_edit_arriving_during_processing_stays_queued() {
        // Final review I3
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let mut conn = open_databases(&data).unwrap().pla;
        write(&vault, "notes/plan.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        x.side_enqueue = Some((Connection::open(data.join("pla.db")).unwrap(), "notes/plan.md".into()));
        run(&vault, &mut conn, &mut x, T1);
        assert_eq!(queued_notes(&conn).unwrap(), vec!["notes/plan.md"]);
    }

    #[test]
    fn a_note_deleted_while_the_app_was_closed_is_noticed() {
        // Final review I4: FR-VLT-019
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/plan.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        run(&vault, &mut conn, &mut x, T1);
        std::fs::remove_file(vault.root.join("notes/plan.md")).unwrap();
        run(&vault, &mut conn, &mut x, T2);
        assert_eq!(tasks(&conn)[0].2, 1);
    }

    #[test]
    fn splitting_a_paragraph_into_a_list_keeps_the_tasks() {
        // Final review I1
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let para = "Yarın dişçiye git, cuma faturayı öde.";
        let both = r#"{"items": [{"type": "task", "title": "Dişçi", "when": {"day_offset": 1}}, {"type": "task", "title": "Fatura öde", "when": {"weekday": "fri"}}]}"#;
        let mut x = Scripted::new(&[
            (para, both),
            ("- Yarın dişçiye git", r#"{"items": [{"type": "task", "title": "Dişçi", "when": {"day_offset": 1}}]}"#),
            ("- Cuma faturayı öde", r#"{"items": [{"type": "task", "title": "Fatura öde", "when": {"weekday": "fri"}}]}"#),
        ]);
        write(&vault, "notes/plan.md", para.as_bytes());
        run(&vault, &mut conn, &mut x, T1);
        write(&vault, "notes/plan.md", "- Yarın dişçiye git\n- Cuma faturayı öde".as_bytes());
        run(&vault, &mut conn, &mut x, T2);
        assert_eq!(tasks(&conn), vec![("Dişçi".into(), Some("2026-10-07".into()), 0), ("Fatura öde".into(), Some("2026-10-09".into()), 0)]);
    }

    #[test]
    fn a_split_paragraph_keeps_its_tasks_when_the_model_was_away_meanwhile() {
        // code review 2026-11-14: the split was synced in one run and extracted in the next, and the
        // vanished paragraph's tasks were only looked for among blocks gone at that same instant
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let para = "Yarın dişçiye git, cuma faturayı öde.";
        let both = r#"{"items": [{"type": "task", "title": "Dişçi", "when": {"day_offset": 1}}, {"type": "task", "title": "Fatura öde", "when": {"weekday": "fri"}}]}"#;
        let mut x = Scripted::new(&[
            (para, both),
            ("- Yarın dişçiye git", r#"{"items": [{"type": "task", "title": "Dişçi", "when": {"day_offset": 1}}]}"#),
            ("- Cuma faturayı öde", r#"{"items": [{"type": "task", "title": "Fatura öde", "when": {"weekday": "fri"}}]}"#),
        ]);
        write(&vault, "notes/plan.md", para.as_bytes());
        run(&vault, &mut conn, &mut x, T1);
        write(&vault, "notes/plan.md", "- Yarın dişçiye git\n- Cuma faturayı öde".as_bytes());
        x.down = true;
        run(&vault, &mut conn, &mut x, "2026-10-06T18:00:00+03:00");
        x.down = false;
        run(&vault, &mut conn, &mut x, T2);
        assert_eq!(tasks(&conn), vec![("Dişçi".into(), Some("2026-10-07".into()), 0), ("Fatura öde".into(), Some("2026-10-09".into()), 0)]);
    }

    #[test]
    fn a_note_renamed_while_queued_is_taken_under_its_new_name() {
        // code review 2026-11-14: the UI's rename moved the queue row and the run stopped with QueryReturnedNoRows
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let mut conn = open_databases(&data).unwrap().pla;
        write(&vault, "notes/a.md", "Bir şey.".as_bytes());
        write(&vault, "notes/plan.md", DENTIST.as_bytes());
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        // the first note's model call renames the second one and its queue row, as fileops::move_note does
        struct Renaming<'a>(&'a mut Scripted, Option<Connection>, std::path::PathBuf);
        impl Extractor for Renaming<'_> {
            fn extract_raw(&mut self, reference: NaiveDate, text: &str) -> Result<String, LlmError> {
                if let Some(side) = self.1.take() {
                    std::fs::rename(self.2.join("plan.md"), self.2.join("plan2.md")).unwrap();
                    side.execute("UPDATE extraction_queue SET note_path = 'notes/plan2.md' WHERE note_path = 'notes/plan.md'", []).unwrap();
                }
                self.0.extract_raw(reference, text)
            }
        }
        let side = Connection::open(data.join("pla.db")).unwrap();
        let report =
            process_queue(&vault, &mut conn, &mut Renaming(&mut x, Some(side), vault.root.join("notes")), &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(report.model_error, None);
        assert!(queued_notes(&conn).unwrap().is_empty());
        assert_eq!(tasks(&conn).len(), 1);
        let note: String = conn.query_row("SELECT b.note_path FROM task t JOIN block b ON b.block_id = t.block_id", [], |r| r.get(0)).unwrap();
        assert_eq!(note, "notes/plan2.md");
    }

    #[test]
    fn an_old_note_is_dated_by_its_file_time() {
        // Final review I5
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/eski.md", DENTIST.as_bytes());
        let written = std::time::SystemTime::from(DateTime::parse_from_rfc3339("2025-03-01T09:00:00+03:00").unwrap());
        std::fs::File::options().write(true).open(vault.root.join("notes/eski.md")).unwrap().set_modified(written).unwrap();
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        // copied into the vault while PLA runs: the watcher queues it, old as it is
        enqueue(&conn, "notes/eski.md", at(T1)).unwrap();
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert_eq!(x.calls[0].0, d("2025-03-01"));
    }
    #[test]
    fn checked_items_never_reach_the_model() {
        // Decision 2
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/liste.md", format!("- [x] {DENTIST}\n- [ ] {DENTIST}").as_bytes());
        let mut x = Scripted::new(&[(&*format!("- [ ] {DENTIST}"), DENTIST_JSON)]);
        run(&vault, &mut conn, &mut x, T1);
        assert_eq!(x.calls.len(), 1, "only the unchecked item is sent");
        assert_eq!(tasks(&conn).len(), 1);
    }

    #[test]
    fn importing_an_old_note_creates_no_past_tasks() {
        // Decision 3
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/eski.md", DENTIST.as_bytes());
        let old = std::time::SystemTime::from(DateTime::parse_from_rfc3339("2025-03-01T09:00:00+03:00").unwrap());
        std::fs::File::options().write(true).open(vault.root.join("notes/eski.md")).unwrap().set_modified(old).unwrap();
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        enqueue(&conn, "notes/eski.md", at(T1)).unwrap(); // the watcher's way in (enqueue_all leaves it out)
        let report = process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1)).unwrap();
        assert!(tasks(&conn).is_empty());
        assert!(matches!(&report.outcomes[..], [(_, Outcome::SkippedPast)]));
    }

    #[test]
    fn a_note_renamed_outside_pla_keeps_its_tasks() {
        // Decision 4
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/plan.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        run(&vault, &mut conn, &mut x, T1);
        std::fs::rename(vault.root.join("notes/plan.md"), vault.root.join("notes/yeni ad.md")).unwrap();
        run(&vault, &mut conn, &mut x, T1);
        assert_eq!(tasks(&conn), vec![("Dişçi".into(), Some("2026-10-07".into()), 0)]);
        assert_eq!(x.calls.len(), 1, "unchanged text is not sent again");
        let note: String = conn.query_row("SELECT note_path FROM block", [], |r| r.get(0)).unwrap();
        assert_eq!(note, "notes/yeni ad.md");
    }
    #[test]
    fn write_transactions_take_the_lock_up_front() {
        // Review Focus 5: with the panel's connection, a read-then-write transaction must not fail
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join(".data");
        let mut conn = open_databases(&data).unwrap().pla;
        let other = Connection::open(data.join("pla.db")).unwrap();
        other.busy_timeout(std::time::Duration::ZERO).unwrap();
        let tx = write_tx(&mut conn).unwrap();
        assert!(other.execute_batch("BEGIN IMMEDIATE; COMMIT;").is_err(), "the write lock is held");
        drop(tx);
        other.execute_batch("BEGIN IMMEDIATE; COMMIT;").unwrap();
    }

    #[test]
    fn each_finished_note_is_reported_during_the_run() {
        // Final review I5: additions are shown per note, not only when a long run ends
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        write(&vault, "notes/a.md", DENTIST.as_bytes());
        write(&vault, "notes/b.md", DENTIST.as_bytes());
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        enqueue_all(&vault, &conn, at(T1)).unwrap();
        let mut seen: Vec<(String, usize)> = Vec::new();
        process_queue_with(&vault, &mut conn, &mut x, &PipelineSettings::default(), at(T1), &mut Vec::new, &mut |note, outcomes| {
            seen.push((note.to_owned(), outcomes.len()))
        })
        .unwrap();
        assert_eq!(seen, vec![("notes/a.md".to_owned(), 1), ("notes/b.md".to_owned(), 1)]);
    }

    #[test]
    fn an_old_vault_is_extracted_from_its_last_month_only() {
        // FR-EXT-030, M6 owner decision a: 10 000 old notes were days of model work on the reference machine
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let mut conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let aged = |rel: &str, days: u64| {
            write(&vault, rel, DENTIST.as_bytes());
            let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
            std::fs::File::options().write(true).open(vault.root.join(rel)).unwrap().set_modified(then).unwrap();
        };
        aged("notes/old.md", 45);
        aged("notes/recent.md", 10);
        let now = chrono::Local::now().fixed_offset();
        assert_eq!(enqueue_all(&vault, &conn, now).unwrap(), 1);
        assert_eq!(queued_notes(&conn).unwrap(), ["notes/recent.md"]);

        // an old note changed today is new work; an old note PLA read before is checked as always
        let mut x = Scripted::new(&[(DENTIST, DENTIST_JSON)]);
        process_queue(&vault, &mut conn, &mut x, &PipelineSettings::default(), now).unwrap();
        aged("notes/recent.md", 45);
        aged("notes/old.md", 0);
        enqueue_all(&vault, &conn, now).unwrap();
        assert_eq!(queued_notes(&conn).unwrap(), ["notes/old.md", "notes/recent.md"]);
    }
}
