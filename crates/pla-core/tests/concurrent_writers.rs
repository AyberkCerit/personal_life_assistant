//! Two workers on one pla.db (Android plan Task 1.4, review focus 1 and 2): the UI, an alarm receiver
//! and WorkManager may each reach the extraction queue, so a note is claimed before it is processed.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use chrono::{DateTime, FixedOffset, NaiveDate, TimeDelta};
use pla_core::db::open_databases;
use pla_core::llm::LlmError;
use pla_core::pipeline::{claim_next, enqueue, process_queue, queued_notes, release_claims, Extractor, PipelineSettings};
use pla_core::vault::{open_vault, Vault};
use rusqlite::Connection;

const T1: &str = "2026-10-06T10:00:00+03:00";
const LEASE: TimeDelta = TimeDelta::minutes(30);

fn at(s: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(s).unwrap()
}

fn pla(dir: &Path) -> Connection {
    open_databases(dir).unwrap().pla
}

#[test]
fn two_owners_never_claim_the_same_note() {
    let tmp = tempfile::tempdir().unwrap();
    let conn = pla(tmp.path());
    for i in 0..100 {
        enqueue(&conn, &format!("notes/{i:03}.md"), at(T1)).unwrap();
    }
    drop(conn);
    let worker = |owner: &'static str| {
        let dir = tmp.path().to_owned();
        std::thread::spawn(move || {
            let conn = pla(&dir);
            let mut mine = Vec::new();
            while let Some(note) = claim_next(&conn, owner, LEASE, at(T1)).unwrap() {
                mine.push(note);
            }
            mine
        })
    };
    let (a, b) = (worker("a"), worker("b"));
    let (a, b) = (a.join().unwrap(), b.join().unwrap());
    let (sa, sb): (HashSet<_>, HashSet<_>) = (a.iter().cloned().collect(), b.iter().cloned().collect());
    assert_eq!(sa.len(), a.len(), "a claimed a note twice");
    assert_eq!(sb.len(), b.len(), "b claimed a note twice");
    assert!(sa.is_disjoint(&sb), "both claimed {:?}", sa.intersection(&sb).collect::<Vec<_>>());
    assert_eq!(sa.len() + sb.len(), 100);
}

#[test]
fn a_claim_older_than_stale_after_can_be_taken_over() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (pla(tmp.path()), pla(tmp.path()));
    enqueue(&a, "notes/plan.md", at(T1)).unwrap();
    assert_eq!(claim_next(&a, "a", LEASE, at(T1)).unwrap().as_deref(), Some("notes/plan.md"));
    // Still held: neither B nor A itself gets it again.
    assert_eq!(claim_next(&b, "b", LEASE, at(T1) + LEASE).unwrap(), None);
    assert_eq!(claim_next(&a, "a", LEASE, at(T1)).unwrap(), None);
    assert_eq!(claim_next(&b, "b", LEASE, at(T1) + LEASE + TimeDelta::seconds(1)).unwrap().as_deref(), Some("notes/plan.md"));
    let owner: String = a.query_row("SELECT lease_owner FROM extraction_queue", [], |r| r.get(0)).unwrap();
    assert_eq!(owner, "b");
}

#[test]
fn claims_compare_by_instant_across_time_zones() {
    let tmp = tempfile::tempdir().unwrap();
    let conn = pla(tmp.path());
    enqueue(&conn, "notes/plan.md", at(T1)).unwrap();
    claim_next(&conn, "a", LEASE, at(T1)).unwrap().unwrap();
    // T1 + 20 min written in UTC sorts before "10:20+03:00" as text, but the claim still holds.
    assert_eq!(claim_next(&conn, "b", LEASE, at("2026-10-06T07:20:00+00:00")).unwrap(), None);
}

#[test]
fn release_claims_frees_only_the_owners_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let conn = pla(tmp.path());
    enqueue(&conn, "notes/a.md", at(T1)).unwrap();
    enqueue(&conn, "notes/b.md", at(T1)).unwrap();
    claim_next(&conn, "a", LEASE, at(T1)).unwrap().unwrap();
    claim_next(&conn, "b", LEASE, at(T1)).unwrap().unwrap();
    assert_eq!(release_claims(&conn, "a").unwrap(), 1);
    assert_eq!(claim_next(&conn, "c", LEASE, at(T1)).unwrap().as_deref(), Some("notes/a.md"));
    assert_eq!(claim_next(&conn, "c", LEASE, at(T1)).unwrap(), None);
}

/// Scripted model. On its first call it can run something else first (`side`): an edit, or a whole
/// second worker, standing for a model call that outlives the first worker's claim.
struct Model {
    answer: &'static str,
    calls: usize,
    side: Option<Box<dyn FnOnce()>>,
}

impl Model {
    fn new(side: Option<Box<dyn FnOnce()>>) -> Self {
        Self { answer: DENTIST, calls: 0, side }
    }
}

impl Extractor for Model {
    fn extract_raw(&mut self, _reference: NaiveDate, _text: &str) -> Result<String, LlmError> {
        if let Some(side) = self.side.take() {
            side();
        }
        self.calls += 1;
        Ok(self.answer.to_owned())
    }
}

const DENTIST: &str = r#"{"items": [{"type": "task", "title": "Dişçi", "when": {"day_offset": 1, "time": "09:00"}}]}"#;

fn write_note(vault: &Vault, rel: &str, body: &str) {
    let p = vault.root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, body).unwrap();
    // Tests simulate `now`: a file time after it counts as written now.
    let later = std::time::SystemTime::from(at("2030-01-01T00:00:00+03:00"));
    std::fs::File::options().write(true).open(&p).unwrap().set_modified(later).unwrap();
}

fn settings(owner: &'static str) -> PipelineSettings {
    PipelineSettings { queue_owner: owner, lease: LEASE, ..PipelineSettings::default() }
}

#[test]
fn an_edit_during_processing_keeps_the_note_queued() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = open_vault(tmp.path()).unwrap();
    let data = tmp.path().join(".data");
    let mut conn = pla(&data);
    write_note(&vault, "inbox/plan.md", "Yarın 9'da dişçi.\n");
    enqueue(&conn, "inbox/plan.md", at(T1)).unwrap();
    let side = pla(&data);
    let mut model = Model::new(Some(Box::new(move || enqueue(&side, "inbox/plan.md", at(T1)).unwrap())));
    process_queue(&vault, &mut conn, &mut model, &settings("a"), at(T1)).unwrap();
    assert_eq!(queued_notes(&conn).unwrap(), ["inbox/plan.md"]);
    // The claim is let go, so another worker can take the note now.
    assert_eq!(claim_next(&conn, "b", LEASE, at(T1)).unwrap().as_deref(), Some("inbox/plan.md"));
}

#[test]
fn a_note_another_worker_holds_is_left_to_it() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = open_vault(tmp.path()).unwrap();
    let mut conn = pla(&tmp.path().join(".data"));
    write_note(&vault, "inbox/plan.md", "Yarın 9'da dişçi.\n");
    enqueue(&conn, "inbox/plan.md", at(T1)).unwrap();
    claim_next(&conn, "phone-ui", LEASE, at(T1)).unwrap().unwrap();
    let mut model = Model::new(None);
    let report = process_queue(&vault, &mut conn, &mut model, &settings("a"), at(T1)).unwrap();
    assert_eq!((model.calls, report.notes_done), (0, 0));
    assert_eq!(queued_notes(&conn).unwrap(), ["inbox/plan.md"]);
}

/// Review focus 2: A's claim runs out while its model call is still going, B takes the note over and
/// extracts the same block; when A's answer lands, the block must not get a second task.
#[test]
fn a_takeover_mid_extraction_does_not_duplicate_items() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_owned();
    let vault = open_vault(&root).unwrap();
    let data = root.join(".data");
    let mut conn = pla(&data);
    write_note(&vault, "inbox/plan.md", "Yarın 9'da dişçi.\n");
    enqueue(&conn, "inbox/plan.md", at(T1)).unwrap();

    let b_calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = std::rc::Rc::clone(&b_calls);
    let b_run = move || {
        let vault = open_vault(&root).unwrap();
        let mut conn = pla(&data);
        let mut model = Model::new(None);
        let report = process_queue(&vault, &mut conn, &mut model, &settings("b"), at(T1) + LEASE + TimeDelta::seconds(1)).unwrap();
        assert_eq!(report.notes_done, 1, "B took the note over");
        seen.set(model.calls);
    };
    let mut model = Model::new(Some(Box::new(b_run)));
    process_queue(&vault, &mut conn, &mut model, &settings("a"), at(T1)).unwrap();

    assert_eq!((model.calls, b_calls.get()), (1, 1), "both workers asked the model");
    let tasks: BTreeSet<(String, i64)> = conn
        .prepare("SELECT title, count(*) FROM task GROUP BY title")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(tasks, BTreeSet::from([("Dişçi".to_owned(), 1)]));
    assert!(queued_notes(&conn).unwrap().is_empty());
}
