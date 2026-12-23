//! What a device that is not the writer learned from the conversation (MOB-MEM-001). It does not
//! touch the memory files: it adds its changes to `memory_inbox`, which travels through the sync
//! log; the writer device (`sync::writer`) writes them into the files and deletes the row, and the
//! deletion travels back. The turns whose memory step has not run yet wait in `memory_turn`, which
//! stays on its device.

use chrono::{DateTime, FixedOffset, SecondsFormat, TimeDelta, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use crate::lang::Lang;
use crate::vault::Vault;

use super::apply::{apply_said, reconcile, rejected, Change, RecallError};
use super::extract::not_rejected;
use super::format::{Entry, Kind};

/// The `device::SYNC_LEVEL` from which a writer reads `memory_inbox`.
///
/// Known limit: only the writer's level is asked. A device with an older PLA that is not the writer
/// also marks the row as applied; if it is updated and becomes the writer before the row was
/// written, it never sees it. Turning sync off and on again on the device that proposed it sends
/// the row once more (`sync::join::enable`).
pub const READS_INBOX: u32 = 2;
/// The most changes one proposal holds, and the most characters of each text in it. A proposal
/// comes from a log, which anyone with the vault can write: one beyond these is not applied.
const MAX_CHANGES: usize = 20;
const MAX_CHARS: usize = 300;
/// Turns waiting to be remembered beyond this many: the oldest go (the model stayed off for long).
pub const REMEMBER_BACKLOG: usize = 20;
/// How often a turn's memory step is tried when it fails.
const MAX_ATTEMPTS: i64 = 3;

/// Hands `changes` to the writer device; returns the proposal's new id. Texts longer than a
/// proposal may hold are cut, so the writer does not refuse the rest with them. For words said just
/// now; a queued turn goes with the time it was said (`propose_turn`).
pub fn propose(conn: &Connection, changes: &[Change], now: DateTime<FixedOffset>) -> rusqlite::Result<String> {
    crate::db::atomically(conn, "memory_propose", || {
        let said_at = said_now(conn, now)?;
        insert(conn, changes, said_at)
    })
}

/// `created_at` is when the user said it: the writer lets what was said later win.
fn insert(conn: &Connection, changes: &[Change], said_at: DateTime<FixedOffset>) -> rusqlite::Result<String> {
    let id = crate::util::new_id();
    let changes: Vec<Change> = changes.iter().take(MAX_CHANGES).map(cut).collect();
    let json = serde_json::to_string(&changes).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute("INSERT INTO memory_inbox (proposal_id, changes_json, created_at) VALUES (?1, ?2, ?3)", params![id, json, time_text(said_at)])?;
    Ok(id)
}

fn time_text(at: DateTime<FixedOffset>) -> String {
    at.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// The time of something said now: `now`, but always after what was said on this device before,
/// also within one millisecond or when the clock was set back. A latest time more than a day ahead
/// comes from a clock that was wrong then and is not followed.
fn said_now(conn: &Connection, now: DateTime<FixedOffset>) -> rusqlite::Result<DateTime<FixedOffset>> {
    // one statement, so two connections of this device cannot take the same time
    let ms: i64 = conn.query_row(
        "INSERT INTO sync_state (key, value) VALUES ('memory_said_ms', CAST(?1 AS TEXT))
         ON CONFLICT (key) DO UPDATE SET value =
           CAST(CASE WHEN CAST(value AS INTEGER) BETWEEN ?1 AND ?1 + ?2 THEN CAST(value AS INTEGER) + 1 ELSE ?1 END AS TEXT)
         RETURNING CAST(value AS INTEGER)",
        params![now.timestamp_millis(), TimeDelta::days(1).num_milliseconds()],
        |r| r.get(0),
    )?;
    Ok(DateTime::from_timestamp_millis(ms).map_or(now, |t| t.with_timezone(now.offset())))
}

fn cut(change: &Change) -> Change {
    match change {
        Change::Add(p) => {
            let mut p = p.clone();
            (p.text, p.topic, p.person) = (cut_text(&p.text), cut_text(&p.topic), p.person.as_deref().map(cut_text));
            Change::Add(p)
        }
        Change::Forget { topic, reason } => Change::Forget { topic: cut_text(topic), reason: cut_text(reason) },
    }
}

/// `text` within `MAX_CHARS`, cut at a space when there is one.
fn cut_text(text: &str) -> String {
    let Some((end, _)) = text.char_indices().nth(MAX_CHARS) else { return text.to_owned() };
    let head = &text[..end];
    head.rfind(char::is_whitespace).map_or(head, |space| &head[..space]).trim_end().to_owned()
}

/// A proposal that waits for the writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: String,
    /// When the user said it, by the clock of the device it was said on.
    pub said_at: DateTime<FixedOffset>,
    pub changes: Vec<Change>,
}

/// The proposals that wait for the writer, the earliest said first.
pub fn waiting(conn: &Connection) -> rusqlite::Result<Vec<Waiting>> {
    let mut found: Vec<Waiting> = rows(conn)?.into_iter().filter_map(|(id, read)| read.map(|(said_at, changes)| Waiting { id, said_at, changes })).collect();
    found.sort_by(|a, b| (a.said_at, &a.id).cmp(&(b.said_at, &b.id)));
    Ok(found)
}

/// The ids of the proposals that break the rules (`read`): `drain` deletes them unapplied.
pub fn invalid(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    Ok(rows(conn)?.into_iter().filter(|(_, changes)| changes.is_none()).map(|(id, _)| id).collect())
}

type Read = (DateTime<FixedOffset>, Vec<Change>);

fn rows(conn: &Connection) -> rusqlite::Result<Vec<(String, Option<Read>)>> {
    let mut st = conn.prepare("SELECT proposal_id, changes_json, created_at FROM memory_inbox")?;
    let rows = st.query_map([], |r| {
        let (json, at): (String, String) = (r.get(1)?, r.get(2)?);
        Ok((r.get(0)?, read(&json, &at)))
    })?;
    rows.collect()
}

/// A proposal as it may be applied: said lines (never a hand-written one, an inference or a line
/// with a source) and forgets, within the limits. `None` for anything else.
fn read(json: &str, created_at: &str) -> Option<Read> {
    let at = DateTime::parse_from_rfc3339(created_at).ok()?;
    let changes: Vec<Change> = serde_json::from_str(json).ok()?;
    let short = |s: &str| s.chars().count() <= MAX_CHARS;
    let allowed = |c: &Change| match c {
        Change::Add(p) => p.kind == Kind::Said && p.source.is_none() && short(&p.text) && short(&p.topic) && p.person.as_deref().is_none_or(short),
        Change::Forget { topic, reason } => short(topic) && short(reason),
    };
    (changes.len() <= MAX_CHANGES && changes.iter().all(allowed)).then_some((at, changes))
}

/// Whether no proposal is here, valid or not.
pub fn is_empty(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM memory_inbox)", [], |r| r.get(0))
}

/// Writes the waiting proposals into the memory files, the earliest first, and deletes them; for
/// the writer device only. What was said later on a topic wins, also over a proposal that arrives
/// after it (`apply_said`). Returns the lines written that are still active. A line the user deleted
/// or turned down is not brought back. When a file cannot be written the proposals from there on
/// stay for the next call; it is an error only when nothing was written before.
///
/// PLA may die after the files are written and before the row is deleted: the same proposal applied
/// again finds its own line and leaves it as it is (`apply`).
pub fn drain(vault: &Vault, conn: &Connection, now: DateTime<FixedOffset>, lang: Lang, wrote: &dyn Fn(&str)) -> Result<Vec<Entry>, RecallError> {
    for id in invalid(conn)? {
        delete(conn, &id)?;
    }
    let waiting = waiting(conn)?;
    if waiting.is_empty() {
        return Ok(Vec::new());
    }
    reconcile(vault, conn)?;
    // An edit noticed just now may carry this moment: it must not lie after `now`, or it counts for nothing.
    let now = now.max(chrono::Local::now().with_timezone(now.offset()));
    let mut written: Vec<Entry> = Vec::new();
    for Waiting { id, said_at, changes } in waiting {
        let step = || {
            // A sync round runs beside this: another device may have written and deleted it meanwhile.
            if !is_waiting(conn, &id)? {
                return Ok(());
            }
            // read again each time: an earlier proposal may have been a forget
            let changes = not_rejected(changes, &rejected(conn));
            written.extend(apply_said(vault, conn, &changes, said_at, now, lang, wrote)?);
            Ok(delete(conn, &id)?)
        };
        match step() {
            Ok(()) => {}
            Err(e) if written.is_empty() => return Err(e),
            Err(_) => break, // what was written is still announced; the next call meets the error again
        }
    }
    // a later proposal may have replaced or forgotten a line of an earlier one
    written.retain(|e| is_active(conn, &e.id).unwrap_or(true));
    Ok(written)
}

fn delete(conn: &Connection, id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM memory_inbox WHERE proposal_id = ?1", [id]).map(drop)
}

fn is_waiting(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM memory_inbox WHERE proposal_id = ?1)", [id], |r| r.get(0))
}

fn is_active(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS (SELECT 1 FROM memory_entry WHERE id = ?1 AND state = 'active')", [id], |r| r.get(0))
}

/// A turn whose memory step has not run yet: the user's message, and their previous one when the
/// message points back at it ("bunu hatırla"). Never the assistant's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingTurn {
    pub turn_id: String,
    pub message: String,
    pub previous: Option<String>,
    /// When the user said it.
    pub said_at: DateTime<FixedOffset>,
}

/// Queues a saved turn (`qa::save_turn`), said `now`, for the memory step; beyond
/// `REMEMBER_BACKLOG` the oldest go.
pub fn queue_turn(conn: &Connection, turn_id: &str, previous_id: Option<&str>, now: DateTime<FixedOffset>) -> rusqlite::Result<()> {
    crate::db::atomically(conn, "memory_turn_queue", || {
        let said_at = said_now(conn, now)?;
        conn.execute(
            "INSERT OR IGNORE INTO memory_turn (turn_id, previous_id, queued_at) VALUES (?1, ?2, ?3)",
            params![turn_id, previous_id, time_text(said_at)],
        )?;
        conn.execute("DELETE FROM memory_turn WHERE rowid NOT IN (SELECT rowid FROM memory_turn ORDER BY rowid DESC LIMIT ?1)", [REMEMBER_BACKLOG as i64])?;
        Ok(())
    })
}

/// The oldest waiting turn. Turns the user cleared from the history since are dropped.
pub fn next_turn(conn: &Connection) -> rusqlite::Result<Option<WaitingTurn>> {
    let gone = "FROM memory_turn WHERE NOT EXISTS (SELECT 1 FROM qa_turn q WHERE q.turn_id = memory_turn.turn_id)";
    if conn.query_row(&format!("SELECT EXISTS (SELECT 1 {gone})"), [], |r| r.get(0))? {
        conn.execute(&format!("DELETE {gone}"), [])?;
    }
    conn.query_row(
        "SELECT m.turn_id, q.question, p.question, m.queued_at FROM memory_turn m JOIN qa_turn q ON q.turn_id = m.turn_id
         LEFT JOIN qa_turn p ON p.turn_id = m.previous_id ORDER BY m.rowid LIMIT 1",
        [],
        |r| {
            // written by `queue_turn`; an unreadable one counts as said before everything else
            let said_at = DateTime::parse_from_rfc3339(&r.get::<_, String>(3)?).unwrap_or_default();
            Ok(WaitingTurn { turn_id: r.get(0)?, message: r.get(1)?, previous: r.get(2)?, said_at })
        },
    )
    .optional()
}

/// The memory step of `turn_id` is over.
pub fn turn_done(conn: &Connection, turn_id: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM memory_turn WHERE turn_id = ?1", [turn_id]).map(drop)
}

/// The memory step of `turn_id` failed; it stays first in line for `MAX_ATTEMPTS` tries in all, so
/// it never blocks the turns behind it for good. Returns whether it was let go.
pub fn turn_failed(conn: &Connection, turn_id: &str) -> rusqlite::Result<bool> {
    crate::db::atomically(conn, "memory_turn_failed", || {
        conn.execute("UPDATE memory_turn SET attempts = attempts + 1 WHERE turn_id = ?1", [turn_id])?;
        Ok(conn.execute("DELETE FROM memory_turn WHERE turn_id = ?1 AND attempts >= ?2", params![turn_id, MAX_ATTEMPTS])? > 0)
    })
}

/// Proposes what was learned from `turn` and ends its memory step, as one: a crash leaves both
/// or neither, so a turn is never proposed twice.
pub fn propose_turn(conn: &Connection, turn: &WaitingTurn, changes: &[Change]) -> rusqlite::Result<String> {
    crate::db::atomically(conn, "memory_turn_propose", || {
        let id = insert(conn, changes, turn.said_at)?;
        turn_done(conn, &turn.turn_id)?;
        Ok(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::device::{write_heartbeat, Device};
    use crate::qa::{clear_history, save_turn, Turn};
    use crate::recall::{apply, parse, Proposal, Role};
    use crate::sync::cycle::run_once;
    use crate::sync::{join, writer};
    use crate::vault::open_vault;

    fn now() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-12-23T10:00:00+03:00").unwrap()
    }

    fn at(minute: i64) -> DateTime<FixedOffset> {
        now() + TimeDelta::minutes(minute)
    }

    fn db(dir: &std::path::Path) -> Connection {
        open_databases(dir).unwrap().pla
    }

    /// The phone and the desktop that writes, on one vault.
    struct Pair {
        _tmp: tempfile::TempDir,
        vault: Vault,
        phone: Connection,
        desk: Connection,
    }

    const PHONE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DESK: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn phone_device() -> Device {
        Device { id: PHONE.into(), name: "Telefon".into(), platform: "android".into() }
    }

    fn pair() -> Pair {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("kasa")).unwrap();
        let vault = open_vault(&tmp.path().join("kasa")).unwrap();
        let (phone, desk) = (db(&tmp.path().join("phone")), db(&tmp.path().join("desk")));
        for conn in [&phone, &desk] {
            join::enable(conn).unwrap();
        }
        let desk_device = Device { id: DESK.into(), name: "PC".into(), platform: "linux".into() };
        write_heartbeat(&vault.root, &phone_device(), now()).unwrap();
        write_heartbeat(&vault.root, &desk_device, now()).unwrap();
        Pair { _tmp: tmp, vault, phone, desk }
    }

    impl Pair {
        fn sync(&self, conn: &Connection, id: &str, when: DateTime<FixedOffset>) {
            run_once(conn, &self.vault.root, id, when.timestamp_millis() as u64).unwrap();
        }
        fn phone_to_desk(&self, minute: i64) {
            self.sync(&self.phone, PHONE, at(minute));
            self.sync(&self.desk, DESK, at(minute));
        }
        fn desk_to_phone(&self, minute: i64) {
            self.sync(&self.desk, DESK, at(minute));
            self.sync(&self.phone, PHONE, at(minute));
        }
        fn drain(&self, conn: &Connection, minute: i64) -> Vec<Entry> {
            drain(&self.vault, conn, at(minute), Lang::Tr, &|_| {}).unwrap()
        }
        fn path(&self, role: Role) -> std::path::PathBuf {
            self.vault.root.join(&self.vault.config.folders.memory).join(role.file_name(Lang::Tr))
        }
        fn lines(&self, role: Role) -> Vec<String> {
            let text = std::fs::read_to_string(self.path(role)).unwrap_or_default();
            parse(role, &text).into_iter().map(|e| e.text).collect()
        }
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM memory_inbox", [], |r| r.get(0)).unwrap()
    }

    fn said(topic: &str, text: &str) -> Change {
        Change::Add(Proposal { text: text.into(), topic: topic.into(), role: Role::About, person: None, kind: Kind::Said, source: None })
    }

    fn forget(topic: &str) -> Change {
        Change::Forget { topic: topic.into(), reason: "bunu unut".into() }
    }

    fn put(conn: &Connection, id: &str, json: &str, created_at: &str) {
        conn.execute("INSERT INTO memory_inbox (proposal_id, changes_json, created_at) VALUES (?1, ?2, ?3)", [id, json, created_at]).unwrap();
    }

    #[test]
    fn what_the_phone_heard_reaches_the_memory_file_once() {
        let p = pair();
        propose(&p.phone, &[said("kahve", "Kahveyi sütsüz içer.")], now()).unwrap();
        assert!(!p.path(Role::About).exists(), "the phone writes no file");
        p.phone_to_desk(1);
        assert_eq!(count(&p.desk), 1);
        let wrote = std::cell::RefCell::new(Vec::new());
        let lines = drain(&p.vault, &p.desk, at(1), Lang::Tr, &|rel| wrote.borrow_mut().push(rel.to_owned())).unwrap();
        assert_eq!(lines.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["Kahveyi sütsüz içer."]);
        assert_eq!(*wrote.borrow(), ["memory/Hakkımda.md"], "the watcher hears of PLA's own write");
        assert_eq!(p.lines(Role::About), ["Kahveyi sütsüz içer."]);
        p.desk_to_phone(2);
        assert_eq!((count(&p.phone), count(&p.desk)), (0, 0));
        // nothing comes back in later rounds
        p.phone_to_desk(3);
        assert!(p.drain(&p.desk, 3).is_empty());
        assert_eq!(p.lines(Role::About), ["Kahveyi sütsüz içer."]);
        assert_eq!((count(&p.phone), count(&p.desk)), (0, 0));
    }

    #[test]
    fn a_proposal_applied_twice_leaves_one_line() {
        // PLA died after the file was written, before the row was deleted
        let p = pair();
        propose(&p.desk, &[said("kahve", "Kahveyi sütsüz içer."), forget("tez")], now()).unwrap();
        let w = waiting(&p.desk).unwrap().remove(0);
        let first = apply_said(&p.vault, &p.desk, &w.changes, w.said_at, now(), Lang::Tr, &|_| {}).unwrap();
        assert!(p.drain(&p.desk, 24 * 60).is_empty(), "nothing new to announce");
        assert_eq!(p.lines(Role::About), ["Kahveyi sütsüz içer."]);
        assert!(p.lines(Role::Archive).is_empty(), "nor a copy in the archive");
        assert_eq!(count(&p.desk), 0);
        let text = std::fs::read_to_string(p.path(Role::About)).unwrap();
        assert!(text.contains(&format!("pla:id={}", first[0].id)), "the same line: {text}");
        // PLA died earlier still: the file is there, `memory_entry` does not know its line
        propose(&p.desk, &[said("kahve", "Kahveyi sütsüz içer.")], at(1)).unwrap();
        p.desk.execute("DELETE FROM memory_entry", []).unwrap();
        assert!(p.drain(&p.desk, 24 * 60 + 1).is_empty());
        assert_eq!(p.lines(Role::About), ["Kahveyi sütsüz içer."]);
    }

    #[test]
    fn a_line_the_user_deleted_is_not_brought_back_by_a_proposal() {
        let p = pair();
        apply(&p.vault, &p.desk, &[said("kahve", "Kahveyi sütsüz içer.")], now(), Lang::Tr, &|_| {}).unwrap();
        // deleted in Obsidian; PLA has not looked since
        std::fs::write(p.path(Role::About), "# Hakkımda\n").unwrap();
        propose(&p.phone, &[said("kahve-tercihi", "Kahveyi sütsüz içer."), said("spor", "Sabahları koşar.")], now()).unwrap();
        p.phone_to_desk(1);
        let lines = p.drain(&p.desk, 1);
        assert_eq!(lines.len(), 1);
        assert_eq!(p.lines(Role::About), ["Sabahları koşar."], "the rest of the proposal is written");
        assert_eq!(count(&p.desk), 0);
    }

    #[test]
    fn a_line_forgotten_by_one_proposal_is_not_brought_back_by_the_next() {
        let p = pair();
        apply(&p.vault, &p.desk, &[said("kahve", "Kahveyi sütsüz içer.")], now(), Lang::Tr, &|_| {}).unwrap();
        propose(&p.phone, &[forget("kahve")], now()).unwrap();
        propose(&p.phone, &[said("icecek", "Kahveyi sütsüz içer.")], now()).unwrap();
        p.phone_to_desk(1);
        assert!(p.drain(&p.desk, 1).is_empty());
        assert!(p.lines(Role::About).is_empty());
        assert_eq!(p.lines(Role::Archive), ["Kahveyi sütsüz içer."]);
    }

    #[test]
    fn two_proposals_on_one_topic_end_with_the_later_one() {
        let p = pair();
        // the same instant, then a clock set back an hour: said later is later
        for (text, minute) in [("Kahveyi sütlü içer.", 0), ("Kahveyi sütsüz içer.", 0), ("Kahve içmeyi bıraktı.", -60)] {
            propose(&p.phone, &[said("kahve", text)], at(minute)).unwrap();
        }
        p.phone_to_desk(1);
        let lines = p.drain(&p.desk, 1);
        assert_eq!(lines.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["Kahve içmeyi bıraktı."], "a replaced line is not announced");
        assert_eq!(p.lines(Role::About), ["Kahve içmeyi bıraktı."]);
    }

    #[test]
    fn every_proposal_is_later_than_the_one_before() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = db(tmp.path());
        let ids: Vec<String> = (0..1100).map(|n| propose(&conn, &[said("t", &format!("{n}"))], now()).unwrap()).collect();
        assert_eq!(waiting(&conn).unwrap().into_iter().map(|w| w.id).collect::<Vec<_>>(), ids, "across a full second");
        let distinct: i64 = conn.query_row("SELECT count(DISTINCT created_at) FROM memory_inbox", [], |r| r.get(0)).unwrap();
        assert_eq!(distinct, 1100);
    }

    #[test]
    fn an_oversized_or_manual_proposal_is_dropped() {
        let p = pair();
        let json = |changes: &[Change]| serde_json::to_string(changes).unwrap();
        let with = |f: &dyn Fn(&mut Proposal)| {
            let Change::Add(mut a) = said("kahve", "Kahveyi sütsüz içer.") else { unreachable!() };
            f(&mut a);
            json(&[Change::Add(a)])
        };
        let long = "a".repeat(MAX_CHARS + 1);
        let bad = [
            with(&|a| a.kind = Kind::Manual),
            with(&|a| a.kind = Kind::Inferred),
            with(&|a| a.source = Some("not.md#b -->\n- elle yazılmış".into())),
            with(&|a| a.text = long.clone()),
            with(&|a| a.topic = long.clone()),
            with(&|a| a.person = Some(long.clone())),
            json(&[Change::Forget { topic: "kahve".into(), reason: long.clone() }]),
            json(&vec![said("kahve", "Kahveyi sütsüz içer."); MAX_CHANGES + 1]),
            r#"[{"add":{"text":"x"}}]"#.to_owned(),
            "bozuk".to_owned(),
        ];
        for (n, b) in bad.iter().enumerate() {
            put(&p.phone, &format!("bad{n}"), b, "2026-12-23T07:00:00.000Z");
        }
        put(&p.phone, "bad-time", &json(&[said("kahve", "Kahveyi sütsüz içer.")]), "dün");
        propose(&p.phone, &[said("spor", "Sabahları koşar.")], now()).unwrap();
        p.phone_to_desk(1);
        assert_eq!(invalid(&p.desk).unwrap().len(), bad.len() + 1);
        assert_eq!(waiting(&p.desk).unwrap().len(), 1);
        p.drain(&p.desk, 1);
        assert_eq!(p.lines(Role::About), ["Sabahları koşar."], "only the valid one is written");
        p.desk_to_phone(2);
        assert_eq!((count(&p.phone), count(&p.desk)), (0, 0), "the bad ones are gone everywhere");
    }

    #[test]
    fn a_long_text_is_cut_not_refused_by_the_writer() {
        let p = pair();
        let long = "Sabahları uzun uzun koşar ".repeat(20);
        propose(&p.phone, &[said("spor", &long), Change::Forget { topic: "tez".into(), reason: long.clone() }], now()).unwrap();
        assert!(invalid(&p.phone).unwrap().is_empty());
        let changes = waiting(&p.phone).unwrap().remove(0).changes;
        let Change::Add(a) = &changes[0] else { panic!("{changes:?}") };
        assert!(a.text.chars().count() <= MAX_CHARS && long.starts_with(&a.text) && a.text.ends_with(char::is_alphabetic), "{}", a.text);
        assert_eq!(cut_text(&"ç".repeat(MAX_CHARS + 5)), "ç".repeat(MAX_CHARS), "one long word");
        assert_eq!(cut_text("kısa"), "kısa");
    }

    #[test]
    fn the_form_in_the_log_stays_the_same() {
        // other versions of PLA read it: a change here needs a new SYNC_LEVEL
        let json = serde_json::to_string(&[said("kahve", "Sütsüz."), forget("tez")]).unwrap();
        assert_eq!(
            json,
            r#"[{"add":{"text":"Sütsüz.","topic":"kahve","role":"about","person":null,"kind":"said","source":null}},{"forget":{"topic":"tez","reason":"bunu unut"}}]"#
        );
    }

    #[test]
    fn an_unreadable_memory_file_keeps_the_proposal() {
        let p = pair();
        propose(&p.desk, &[said("kahve", "Kahveyi sütsüz içer.")], now()).unwrap();
        std::fs::create_dir_all(p.path(Role::Rules).parent().unwrap()).unwrap();
        std::fs::write(p.path(Role::Rules), [0xff, 0xfe, 0x00]).unwrap();
        assert!(matches!(drain(&p.vault, &p.desk, at(1), Lang::Tr, &|_| {}), Err(RecallError::Unreadable { .. })));
        assert_eq!(count(&p.desk), 1);
        assert!(p.lines(Role::About).is_empty());
        std::fs::remove_file(p.path(Role::Rules)).unwrap();
        assert_eq!(p.drain(&p.desk, 2).len(), 1, "tried again");
        assert_eq!(count(&p.desk), 0);
    }

    #[test]
    fn turning_sync_off_writes_what_was_waiting() {
        let p = pair();
        let writes = |minute| writer::is_writer(&p.phone, &p.vault.root, &phone_device(), at(minute)).unwrap();
        propose(&p.phone, &[said("kahve", "Kahveyi sütsüz içer.")], now()).unwrap();
        assert!(!writes(1), "the desktop writes");
        join::disable(&p.phone).unwrap();
        assert!(writes(2), "on its own now");
        assert_eq!(p.drain(&p.phone, 2).len(), 1);
        assert_eq!(p.lines(Role::About), ["Kahveyi sütsüz içer."]);
        // The proposal had not left the phone. The user changed their mind since; with sync on again
        // the old words must not be written over the new ones.
        apply(&p.vault, &p.phone, &[said("kahve", "Kahve içmeyi bıraktı.")], at(3), Lang::Tr, &|_| {}).unwrap();
        join::enable(&p.phone).unwrap();
        p.phone_to_desk(4);
        assert!(p.drain(&p.desk, 4).is_empty());
        assert_eq!(p.lines(Role::About), ["Kahve içmeyi bıraktı."]);
        assert_eq!((count(&p.phone), count(&p.desk)), (0, 0));
    }

    #[test]
    fn a_device_joining_later_gets_what_still_waits() {
        // join::enable publishes the rows a device already has
        let p = pair();
        join::disable(&p.phone).unwrap();
        propose(&p.phone, &[said("kahve", "Kahveyi sütsüz içer.")], now()).unwrap();
        join::enable(&p.phone).unwrap();
        p.phone_to_desk(1);
        assert_eq!(waiting(&p.desk).unwrap(), waiting(&p.phone).unwrap());
        assert_eq!(count(&p.desk), 1);
    }

    fn turn(conn: &Connection, id: &str, question: &str) {
        let t = Turn {
            turn_id: id.into(),
            question: question.into(),
            answer: "Tamam.".into(),
            tools: Vec::new(),
            created_at: now().to_rfc3339(),
            status: "done".into(),
            new_topic: false,
        };
        save_turn(conn, &t).unwrap();
    }

    #[test]
    fn waiting_turns_keep_their_order_and_only_the_newest_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = db(tmp.path());
        for n in 0..REMEMBER_BACKLOG + 2 {
            turn(&conn, &format!("t{n}"), &format!("soru {n}"));
            let previous = n.checked_sub(1).map(|p| format!("t{p}"));
            queue_turn(&conn, &format!("t{n}"), previous.as_deref(), now()).unwrap();
        }
        let next = next_turn(&conn).unwrap().unwrap();
        assert_eq!(next, WaitingTurn { turn_id: "t2".into(), message: "soru 2".into(), previous: Some("soru 1".into()), said_at: next.said_at });
        turn_done(&conn, "t2").unwrap();
        assert_eq!(next_turn(&conn).unwrap().unwrap().turn_id, "t3");
    }

    #[test]
    fn a_turn_cleared_from_the_history_is_not_remembered() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = db(tmp.path());
        turn(&conn, "t1", "Kahveyi sütsüz içerim.");
        queue_turn(&conn, "t1", None, now()).unwrap();
        clear_history(&conn).unwrap();
        turn(&conn, "t2", "Sabahları koşarım.");
        queue_turn(&conn, "t2", Some("t1"), now()).unwrap();
        let next = next_turn(&conn).unwrap().unwrap();
        assert_eq!((next.turn_id.as_str(), next.message.as_str(), next.previous), ("t2", "Sabahları koşarım.", None));
        let left: i64 = conn.query_row("SELECT count(*) FROM memory_turn", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 1, "dropped, not tried for ever");
    }

    #[test]
    fn a_turn_is_proposed_and_done_together() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = db(tmp.path());
        turn(&conn, "t1", "Kahveyi sütsüz içerim.");
        queue_turn(&conn, "t1", None, now()).unwrap();
        let t1 = next_turn(&conn).unwrap().unwrap();
        // the second half fails: the first is undone too
        conn.execute_batch("CREATE TEMP TRIGGER stop BEFORE DELETE ON memory_turn BEGIN SELECT RAISE(ABORT, 'stop'); END").unwrap();
        assert!(propose_turn(&conn, &t1, &[said("kahve", "Kahveyi sütsüz içer.")]).is_err());
        assert_eq!(count(&conn), 0);
        conn.execute_batch("DROP TRIGGER stop").unwrap();
        propose_turn(&conn, &t1, &[said("kahve", "Kahveyi sütsüz içer.")]).unwrap();
        assert_eq!((count(&conn), next_turn(&conn).unwrap()), (1, None));
    }

    #[test]
    fn what_was_said_later_wins_when_the_log_arrives_late() {
        let p = pair();
        propose(&p.phone, &[said("kahve", "Kahveyi sütsüz içer.")], at(0)).unwrap();
        propose(&p.phone, &[forget("spor")], at(1)).unwrap();
        // a day later on the desktop, before the phone's log is there
        let day = 24 * 60;
        for (topic, text) in [("kahve", "Kahveyi sütlü içer."), ("spor", "Sabahları koşar.")] {
            apply_said(&p.vault, &p.desk, &[said(topic, text)], at(day), at(day), Lang::Tr, &|_| {}).unwrap();
        }
        p.phone_to_desk(2 * day);
        assert!(p.drain(&p.desk, 2 * day).is_empty());
        assert_eq!(p.lines(Role::About), ["Kahveyi sütlü içer.", "Sabahları koşar."]);
        assert_eq!(p.lines(Role::Archive), ["Kahveyi sütsüz içer."]);
        assert!(rejected(&p.desk).is_empty());
        assert_eq!(count(&p.desk), 0);
    }

    #[test]
    fn two_late_proposals_on_one_topic_end_with_the_later_one_and_its_day() {
        let p = pair();
        propose(&p.phone, &[said("kahve", "Kahveyi sütlü içer.")], at(0)).unwrap();
        propose(&p.phone, &[said("kahve", "Kahveyi sütsüz içer.")], at(24 * 60)).unwrap();
        p.phone_to_desk(5 * 24 * 60);
        assert_eq!(p.drain(&p.desk, 5 * 24 * 60).len(), 1);
        assert_eq!(p.lines(Role::About), ["Kahveyi sütsüz içer."]);
        let text = std::fs::read_to_string(p.path(Role::About)).unwrap();
        assert!(text.contains("tarih=2026-12-24"), "{text}");
    }

    #[test]
    fn another_devices_clock_does_not_move_a_proposals_time() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = db(tmp.path());
        let json = serde_json::to_string(&[said("x", "x")]).unwrap();
        for (id, when) in [("far", "2036-01-01T00:00:00.000Z"), ("near", "2026-12-23T09:00:00.000Z")] {
            put(&conn, id, &json, when);
        }
        let id = propose(&conn, &[said("kahve", "Sütsüz.")], now()).unwrap();
        let said_at = |id: &str| waiting(&conn).unwrap().into_iter().find(|w| w.id == id).unwrap().said_at;
        assert_eq!(said_at(&id), now());
        // this device's own clock was two days ahead for a while
        propose(&conn, &[said("kahve", "Sütlü.")], at(2 * 24 * 60)).unwrap();
        let id = propose(&conn, &[said("kahve", "Bıraktı.")], at(1)).unwrap();
        assert_eq!(said_at(&id), at(1));
    }

    #[test]
    fn a_turn_keeps_the_time_it_was_said() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = db(tmp.path());
        for id in ["t1", "t2"] {
            turn(&conn, id, "Kahveyi sütsüz içerim.");
            queue_turn(&conn, id, None, now()).unwrap();
        }
        let first = next_turn(&conn).unwrap().unwrap();
        assert_eq!(first.said_at, now());
        // the user turned something down before the turn's memory step ran
        let undo = propose(&conn, &[forget("kahve")], at(5)).unwrap();
        let turn1 = propose_turn(&conn, &first, &[said("kahve", "Kahveyi sütsüz içer.")]).unwrap();
        let second = next_turn(&conn).unwrap().unwrap();
        assert!(second.said_at > first.said_at, "in the same instant, still the later one");
        let turn2 = propose_turn(&conn, &second, &[said("kahve", "Kahveyi sütlü içer.")]).unwrap();
        assert_eq!(waiting(&conn).unwrap().into_iter().map(|w| w.id).collect::<Vec<_>>(), [turn1, turn2, undo]);
        assert_eq!(waiting(&conn).unwrap()[0].said_at, now());
    }

    #[test]
    fn a_turn_that_keeps_failing_is_let_go_after_three_tries() {
        let tmp = tempfile::tempdir().unwrap();
        let conn = db(tmp.path());
        for id in ["t1", "t2"] {
            turn(&conn, id, "Kahveyi sütsüz içerim.");
            queue_turn(&conn, id, None, now()).unwrap();
        }
        assert_eq!([turn_failed(&conn, "t1").unwrap(), turn_failed(&conn, "t1").unwrap()], [false, false]);
        assert_eq!(next_turn(&conn).unwrap().unwrap().turn_id, "t1", "still first");
        assert!(turn_failed(&conn, "t1").unwrap());
        assert_eq!(next_turn(&conn).unwrap().unwrap().turn_id, "t2", "it no longer blocks the queue");
    }

    #[test]
    fn a_proposal_another_device_deleted_meanwhile_is_not_written() {
        // a sync round on another connection, while this device writes the first proposal
        let p = pair();
        let other = crate::db::connect(std::path::Path::new(p.desk.path().unwrap())).unwrap();
        propose(&p.desk, &[said("kahve", "Kahveyi sütsüz içer.")], at(0)).unwrap();
        let gone = propose(&p.desk, &[said("spor", "Sabahları koşar.")], at(1)).unwrap();
        let round = |_: &str| {
            other.execute("DELETE FROM memory_inbox WHERE proposal_id = ?1", [&gone]).unwrap();
        };
        let lines = drain(&p.vault, &p.desk, at(2), Lang::Tr, &round).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(p.lines(Role::About), ["Kahveyi sütsüz içer."]);
    }

    #[test]
    fn a_proposal_is_weighed_against_when_the_user_edited_the_line() {
        // the edit is noticed by the drain itself; a clock ahead on the other device's file counts as now
        let real = chrono::Local::now().fixed_offset();
        let ago = |h: i64| real - TimeDelta::hours(h);
        for (edited, said_ago, wins) in [(24, 48, false), (24, 1, true), (-24, 48, false)] {
            let p = pair();
            apply_said(&p.vault, &p.desk, &[said("kahve", "Kahveyi sütsüz içer.")], ago(72), ago(72), Lang::Tr, &|_| {}).unwrap();
            let file = p.path(Role::About);
            std::fs::write(&file, std::fs::read_to_string(&file).unwrap().replace("sütsüz", "şekersiz")).unwrap();
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(ago(edited).into()).unwrap();
            propose(&p.desk, &[said("kahve", "Kahve içmeyi bıraktı.")], ago(said_ago)).unwrap();
            drain(&p.vault, &p.desk, real, Lang::Tr, &|_| {}).unwrap();
            let expected = if wins { "Kahve içmeyi bıraktı." } else { "Kahveyi şekersiz içer." };
            assert_eq!(p.lines(Role::About), [expected], "edited {edited} h ago, said {said_ago} h ago");
        }
    }
}
