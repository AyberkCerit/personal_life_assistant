//! Merging one block's extraction into pla.db (FR-EXT-013…019, -021; FR-TSK-011; FR-MET-002, -007).
//! Extraction adds and updates; it never deletes, and never touches what the user changed. The one
//! exception is a routine cancelling the one-off copies it takes over (`take_over_copies`).

use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveTime, TimeDelta};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};

use crate::extraction::{validate, MetricKind, RawExtraction, RawItem, Unit, ValidItem, ValidationSettings, Weekday};
use crate::routines::{insert_routine, roll_one, RoutineDay};
use crate::util::{new_id, MAX_TITLE_CHARS};

const DEFAULT_REMINDER_TIME: (u32, u32) = (9, 0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemRef {
    Task(String),
    Metric(String),
    Routine(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Added(ItemRef),
    Updated(ItemRef),
    KeptUserVersion(ItemRef),
    Rejected { signature: String },
    SkippedPast,
    Review { review_id: String, reason: String },
    AlreadyReviewed,
}

struct Existing {
    item: ItemRef,
    signature: String,
    user_owned: bool,
    claimed: bool,
    /// From this very block, not from one of the note's that vanished.
    here: bool,
    /// A measurement's stored value, in its canonical unit.
    value: Option<f64>,
}

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Signature of a task or reminder with this title (the same as `item_signature` gives).
pub fn action_signature(title: &str) -> String {
    format!("action:{}", normalize(title))
}

/// Signature of a routine with this title (the same as `item_signature` gives).
pub fn routine_signature(title: &str) -> String {
    format!("routine:{}", normalize(title))
}

/// "The same item" within a block (SRS C.1): type plus normalized title, metric kind, or workout exercise.
pub fn item_signature(item: &ValidItem) -> String {
    match item {
        ValidItem::Action { title, .. } => action_signature(title),
        ValidItem::Routine { title, .. } => routine_signature(title),
        // The day is part of a metric (metrics final review I1): "Monday 6 h, Tuesday 7 h" in one
        // paragraph are two items, and deleting one must not hand its place to the other.
        ValidItem::Metric { kind: MetricKind::Workout, exercise, date, .. } => {
            format!("metric:workout:{date}:{}", normalize(exercise.as_deref().unwrap_or_default()))
        }
        // Water adds up: two amounts on one day are two items too.
        ValidItem::Metric { kind: MetricKind::Water, date, value, .. } => format!("metric:water:{date}:{}", value.unwrap_or_default()),
        ValidItem::Metric { kind, date, .. } => format!("metric:{}:{date}", kind.as_str()),
    }
}

/// Titles (or workout exercises) at least this similar (Jaro-Winkler) are the same item, reworded.
const SAME_ITEM_SIMILARITY: f64 = 0.8;

/// Splits a signature into its group (action, metric kind) and its label (title or exercise).
fn split_signature(signature: &str) -> (&str, &str) {
    if let Some(rest) = signature.strip_prefix("action:") {
        ("action", rest)
    } else if let Some(rest) = signature.strip_prefix("routine:") {
        ("routine", rest)
    } else if signature.starts_with("metric:workout:") {
        // metric:workout:<date>:<exercise>: the same day groups, the exercise may be reworded
        let label_at = signature.match_indices(':').nth(2).map_or(signature.len(), |(i, _)| i + 1);
        (&signature[..label_at.saturating_sub(1)], &signature[label_at..])
    } else {
        (signature, "")
    }
}

/// How alike two signatures are: 0 across groups, otherwise the similarity of their labels.
fn signature_similarity(a: &str, b: &str) -> f64 {
    let ((ga, la), (gb, lb)) = (split_signature(a), split_signature(b));
    if ga == gb {
        strsim::jaro_winkler(la, lb)
    } else {
        0.0
    }
}

/// Whether the signatures two devices gave tasks of one paragraph name the same task in other words
/// (`sync::twins`). Narrower than `SAME_ITEM_SIMILARITY` alone, which "Ali'yi ara" and "Ali'ye yaz"
/// reach too, and never wider: extracted again, either wording finds the copy that was kept.
pub(crate) fn is_the_same_task(a: &str, b: &str) -> bool {
    let ((_, la), (_, lb)) = (split_signature(a), split_signature(b));
    signature_similarity(a, b) >= SAME_ITEM_SIMILARITY && crate::extraction::is_the_same_task(la, lb)
}

pub fn apply_block_items(
    conn: &Connection,
    block_id: &str,
    reference: NaiveDate,
    extraction: &RawExtraction,
    settings: &ValidationSettings,
    skip_past_before: Option<NaiveDate>,
    now: DateTime<FixedOffset>,
) -> rusqlite::Result<Vec<Outcome>> {
    let now_s = now.to_rfc3339();
    let mut outcomes = Vec::new();
    let mut accepted: Vec<(ValidItem, String)> = Vec::new();

    for raw in &extraction.items {
        match validate(raw, reference, settings) {
            Err(reason) => outcomes.push(review(conn, block_id, raw, &reason.to_string(), &now_s)?),
            Ok(ValidItem::Action { reminder: true, date: None, .. }) => outcomes.push(review(conn, block_id, raw, "reminder without a date", &now_s)?),
            Ok(ValidItem::Action { date: Some(d), .. }) if skip_past_before.is_some_and(|today| d < today) => outcomes.push(Outcome::SkippedPast),
            Ok(item) => {
                let signature = item_signature(&item);
                accepted.push((item, signature));
            }
        }
    }

    let rejections = load_rejections(conn, block_id)?;
    let vanished_since = (now - TimeDelta::hours(super::blocks::REVIVE_WINDOW_HOURS)).to_rfc3339();
    let mut existing = load_existing(conn, block_id, &vanished_since)?;
    let mut pairing: Vec<Option<usize>> = vec![None; accepted.len()];
    let mut rejected = vec![false; accepted.len()];

    // 1. the same item as before (identical signature)
    for (i, (_, signature)) in accepted.iter().enumerate() {
        if let Some(j) = existing.iter().position(|e| !e.claimed && &e.signature == signature) {
            existing[j].claimed = true;
            pairing[i] = Some(j);
        }
    }
    // 2. what the user rejected stays rejected, even when the model words it differently (FR-EXT-019)
    for (i, (_, signature)) in accepted.iter().enumerate() {
        if pairing[i].is_none() {
            rejected[i] = rejections.iter().any(|r| r == signature || signature_similarity(r, signature) >= SAME_ITEM_SIMILARITY);
        }
    }
    // 3. reworded items: most similar pair first (FR-EXT-016)
    let mut candidates = Vec::new();
    for (i, (_, signature)) in accepted.iter().enumerate().filter(|(i, _)| pairing[*i].is_none() && !rejected[*i]) {
        for (j, e) in existing.iter().enumerate().filter(|(_, e)| !e.claimed) {
            let score = signature_similarity(signature, &e.signature);
            if score >= SAME_ITEM_SIMILARITY {
                candidates.push((score, i, j));
            }
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (_, i, j) in candidates {
        if pairing[i].is_none() && !existing[j].claimed {
            existing[j].claimed = true;
            pairing[i] = Some(j);
        }
    }
    // 4. one record of a kind left on both sides is the same one on another day: the day is part of
    // the signature, so an edited paragraph wrote its one night of sleep twice (user test finding O5).
    // Another value is another day's record, and the old one is history. Water and workouts stay
    // apart: they add up, or are named by their exercise.
    for kind in [MetricKind::Sleep, MetricKind::Steps, MetricKind::Weight] {
        let is_new = |i: &usize| pairing[*i].is_none() && !rejected[*i] && matches!(&accepted[*i].0, ValidItem::Metric { kind: k, .. } if *k == kind);
        let group = format!("metric:{}:", kind.as_str());
        let is_left = |e: &Existing| e.here && !e.claimed && !e.user_owned && e.signature.starts_with(&group);
        let new: Vec<usize> = (0..accepted.len()).filter(is_new).collect();
        let left: Vec<usize> = (0..existing.len()).filter(|j| is_left(&existing[*j])).collect();
        if let ([i], [j]) = (&new[..], &left[..]) {
            let ValidItem::Metric { value: Some(now), .. } = accepted[*i].0 else { continue };
            if existing[*j].value.is_some_and(|before| (before - now).abs() < 1e-9) {
                existing[*j].claimed = true;
                pairing[*i] = Some(*j);
            }
        }
    }

    let mut written = Vec::with_capacity(accepted.len());
    for (i, (item, signature)) in accepted.iter().enumerate() {
        written.push(match pairing[i] {
            _ if rejected[i] => Outcome::Rejected { signature: signature.clone() },
            Some(j) if existing[j].user_owned => {
                adopt(conn, &existing[j].item, block_id)?;
                Outcome::KeptUserVersion(existing[j].item.clone())
            }
            Some(j) => {
                update_item(conn, &existing[j].item, block_id, item, signature, &now_s)?;
                Outcome::Updated(existing[j].item.clone())
            }
            None => Outcome::Added(insert_item(conn, block_id, item, signature, &now_s)?),
        });
    }
    // A written routine takes over its one-off copies, then gets its occurrences (so an adopted done copy fills its day).
    let mut written_tasks: Vec<&str> = Vec::new();
    let mut routines: Vec<(&str, &str)> = Vec::new();
    for (outcome, (_, signature)) in written.iter().zip(&accepted) {
        match outcome {
            Outcome::Added(ItemRef::Task(id)) | Outcome::Updated(ItemRef::Task(id)) => written_tasks.push(id),
            Outcome::Added(ItemRef::Routine(id)) | Outcome::Updated(ItemRef::Routine(id)) => routines.push((id, split_signature(signature).1)),
            _ => {}
        }
    }
    for (routine_id, label) in routines {
        take_over_copies(conn, block_id, routine_id, label, &written_tasks, &now_s)?;
        roll_one(conn, routine_id, now.date_naive(), now)?;
    }
    outcomes.extend(written);
    Ok(outcomes)
}

/// Spec goal 9: a routine replaces the one-off copies extraction made of it in its block (before
/// routines, a weekly habit became one task per day). Untouched open copies are cancelled and marked
/// `superseded_by` the routine, so undoing the routine (`reject_item`) reopens them; they are not
/// rejections. A dated copy is taken over only on one of the routine's days. A done copy on a routine
/// day becomes that day's occurrence (one per day), keeping its status. User-edited open ones, and
/// tasks this run just wrote, stay.
fn take_over_copies(conn: &Connection, block_id: &str, routine_id: &str, routine_label: &str, keep: &[&str], now: &str) -> rusqlite::Result<()> {
    let days_json: String = conn.query_row("SELECT days_json FROM routine WHERE routine_id = ?1", [routine_id], |r| r.get(0))?;
    let weekdays: Vec<u32> = serde_json::from_str::<Vec<RoutineDay>>(&days_json).unwrap_or_default().iter().map(|d| d.day.num_days_from_monday()).collect();
    let on_routine_day = |date: &str| NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|d| weekdays.contains(&d.weekday().num_days_from_monday()));
    let copies: Vec<(String, String, String, Option<String>)> = conn
        .prepare(
            "SELECT task_id, COALESCE(item_signature, ''), status, date FROM task
             WHERE block_id = ?1 AND origin = 'extracted' AND routine_id IS NULL
               AND ((status = 'open' AND user_modified = 0) OR status = 'done')
             ORDER BY task_id",
        )?
        .query_map([block_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    for (task_id, signature, status, date) in copies {
        let (group, label) = split_signature(&signature);
        if group != "action" || keep.contains(&task_id.as_str()) || strsim::jaro_winkler(label, routine_label) < SAME_ITEM_SIMILARITY {
            continue;
        }
        match (status.as_str(), date) {
            ("open", date) if date.as_deref().is_none_or(on_routine_day) => {
                conn.execute(
                    "UPDATE task SET status = 'cancelled', superseded_by = ?1, updated_at = ?2 WHERE task_id = ?3",
                    params![routine_id, now, task_id],
                )?;
            }
            ("done", Some(date)) if on_routine_day(&date) => {
                // The day is the routine's already unless only an untouched open occurrence holds it (an earlier roll).
                let held: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM task WHERE routine_id = ?1 AND COALESCE(routine_date, date) = ?2 AND NOT (status = 'open' AND user_modified = 0)",
                        params![routine_id, date],
                        |r| r.get(0),
                    )
                    .optional()?;
                if held.is_some() {
                    continue;
                }
                conn.execute(
                    "DELETE FROM task WHERE routine_id = ?1 AND COALESCE(routine_date, date) = ?2 AND status = 'open' AND user_modified = 0",
                    params![routine_id, date],
                )?;
                conn.execute(
                    "UPDATE task SET routine_id = ?1, routine_date = ?2, updated_at = ?3 WHERE task_id = ?4",
                    params![routine_id, date, now, task_id],
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn record_unreadable_answer(conn: &Connection, block_id: &str, answer: &str, reason: &str, now: DateTime<FixedOffset>) -> rusqlite::Result<Outcome> {
    let payload = serde_json::json!({ "raw_answer": answer }).to_string();
    insert_review(conn, block_id, &payload, reason, &now.to_rfc3339())
}

/// A block the model could not handle (too long, refused, timed out): kept for the user to look at.
pub fn record_block_problem(conn: &Connection, block_id: &str, problem: &str, now: DateTime<FixedOffset>) -> rusqlite::Result<Outcome> {
    let payload = serde_json::json!({ "problem": problem }).to_string();
    insert_review(conn, block_id, &payload, problem, &now.to_rfc3339())
}

/// The user undid or deleted an extracted item: remember the rejection, then remove the item.
pub fn reject_item(conn: &Connection, item: &ItemRef, now: DateTime<FixedOffset>) -> rusqlite::Result<bool> {
    let (table, key, id) = match item {
        ItemRef::Task(id) => ("task", "task_id", id),
        ItemRef::Metric(id) => ("metric_record", "metric_id", id),
        ItemRef::Routine(id) => ("routine", "routine_id", id),
    };
    let found: Option<(Option<String>, Option<String>)> =
        conn.query_row(&format!("SELECT block_id, item_signature FROM {table} WHERE {key} = ?1"), [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((block_id, signature)) = found else { return Ok(false) };
    // One step, alone or inside a caller's transaction (architecture review M9).
    crate::db::atomically(conn, "reject_item", || {
        let remember = |block_id: &Option<String>, signature: &str| -> rusqlite::Result<()> {
            if let Some(block_id) = block_id {
                conn.execute(
                    "INSERT OR IGNORE INTO rejection (rejection_id, block_id, item_signature, rejected_at) VALUES (?1, ?2, ?3, ?4)",
                    params![new_id(), block_id, signature, now.to_rfc3339()],
                )?;
            }
            Ok(())
        };
        if let Some(signature) = &signature {
            remember(&block_id, signature)?;
        }
        if let ItemRef::Task(id) = item {
            // What another device made of the same words, linked to this one, was rejected with it.
            for (copy, block_id, signature) in crate::sync::twins::copies_of(conn, id)? {
                remember(&block_id, &signature)?;
                conn.execute("DELETE FROM task WHERE task_id = ?1", [copy])?;
            }
        }
        if let ItemRef::Routine(id) = item {
            // The one-off copies it took over come back.
            conn.execute("UPDATE task SET status = 'open', superseded_by = NULL, updated_at = ?2 WHERE superseded_by = ?1", params![id, now.to_rfc3339()])?;
            // Open occurrences go; finished and cancelled ones stay as history, without the routine.
            conn.execute("DELETE FROM task WHERE routine_id = ?1 AND status = 'open'", [id])?;
            conn.execute("UPDATE task SET routine_id = NULL WHERE routine_id = ?1", [id])?;
        }
        conn.execute(&format!("DELETE FROM {table} WHERE {key} = ?1"), [id])
    })?;
    Ok(true)
}

fn load_rejections(conn: &Connection, block_id: &str) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT item_signature FROM rejection WHERE block_id = ?1")?.query_map([block_id], |r| r.get(0))?.collect()
}

fn review(conn: &Connection, block_id: &str, raw: &RawItem, reason: &str, now: &str) -> rusqlite::Result<Outcome> {
    let payload = serde_json::to_string(raw).expect("raw items serialize");
    insert_review(conn, block_id, &payload, reason, now)
}

fn insert_review(conn: &Connection, block_id: &str, payload: &str, reason: &str, now: &str) -> rusqlite::Result<Outcome> {
    // Accepted or dismissed items stay decided (decision 3); an open identical one is reused.
    let existing: Option<(String, bool)> = conn
        .query_row(
            "SELECT review_id, resolved FROM review_item WHERE block_id = ?1 AND payload_json = ?2 ORDER BY resolved LIMIT 1",
            [block_id, payload],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let review_id = match existing {
        Some((_, true)) => return Ok(Outcome::AlreadyReviewed),
        Some((id, false)) => id,
        None => {
            let id = new_id();
            conn.execute(
                "INSERT INTO review_item (review_id, block_id, payload_json, reason, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, block_id, payload, reason, now],
            )?;
            id
        }
    };
    Ok(Outcome::Review { review_id, reason: reason.to_owned() })
}

/// This block's extracted items, plus those of blocks of the same note that disappeared since
/// `vanished_since` — so splitting or merging paragraphs moves items instead of duplicating them,
/// also when the model went away (or the app closed) between the sync and the extraction. An item
/// moves once: it then points at the new block, no longer at the vanished one.
fn load_existing(conn: &Connection, block_id: &str, vanished_since: &str) -> rusqlite::Result<Vec<Existing>> {
    // julianday: the times carry their UTC offset, which a text comparison would not respect.
    const SOURCES: &str = "(block_id = ?1 OR block_id IN (SELECT o.block_id FROM block o JOIN block b ON o.note_path = b.note_path
                           WHERE b.block_id = ?1 AND o.missing = 1 AND julianday(o.missing_since) >= julianday(?2)))";
    let mut out: Vec<Existing> = conn
        .prepare(&format!(
            "SELECT task_id, COALESCE(item_signature, ''), user_modified, status, block_id = ?1 FROM task WHERE origin = 'extracted' AND routine_id IS NULL AND {SOURCES}"
        ))?
        .query_map([block_id, vanished_since], |r| {
            let status: String = r.get(3)?;
            let user_owned = r.get::<_, bool>(2)? || status != "open";
            Ok(Existing { item: ItemRef::Task(r.get(0)?), signature: r.get(1)?, user_owned, claimed: false, here: r.get(4)?, value: None })
        })?
        .collect::<Result<_, _>>()?;
    let metrics: Vec<Existing> = conn
        .prepare(&format!(
            "SELECT metric_id, COALESCE(item_signature, ''), user_modified, block_id = ?1, json_extract(value_json, '$.value') FROM metric_record WHERE origin = 'extracted' AND {SOURCES}"
        ))?
        .query_map([block_id, vanished_since], |r| {
            Ok(Existing { item: ItemRef::Metric(r.get(0)?), signature: r.get(1)?, user_owned: r.get(2)?, claimed: false, here: r.get(3)?, value: r.get(4)? })
        })?
        .collect::<Result<_, _>>()?;
    out.extend(metrics);
    // A routine the user edited or paused is theirs.
    let routines: Vec<Existing> = conn
        .prepare(&format!(
            "SELECT routine_id, COALESCE(item_signature, ''), user_modified OR paused, block_id = ?1 FROM routine WHERE origin = 'extracted' AND {SOURCES}"
        ))?
        .query_map([block_id, vanished_since], |r| {
            Ok(Existing { item: ItemRef::Routine(r.get(0)?), signature: r.get(1)?, user_owned: r.get(2)?, claimed: false, here: r.get(3)?, value: None })
        })?
        .collect::<Result<_, _>>()?;
    out.extend(routines);
    Ok(out)
}

/// A user-owned item found in a moved block: keep it as the user left it, but follow its source.
fn adopt(conn: &Connection, item: &ItemRef, block_id: &str) -> rusqlite::Result<()> {
    match item {
        ItemRef::Task(id) => conn.execute("UPDATE task SET block_id = ?1, source_missing = 0 WHERE task_id = ?2", [block_id, id])?,
        ItemRef::Metric(id) => conn.execute("UPDATE metric_record SET block_id = ?1, source_missing = 0 WHERE metric_id = ?2", [block_id, id])?,
        ItemRef::Routine(id) => conn.execute("UPDATE routine SET block_id = ?1, source_missing = 0 WHERE routine_id = ?2", [block_id, id])?,
    };
    Ok(())
}

struct TaskFields {
    title: String,
    date: Option<String>,
    time: Option<String>,
    notify_at: Option<String>,
}

fn task_fields(reminder: bool, title: &str, date: Option<NaiveDate>, time: Option<NaiveTime>) -> TaskFields {
    let default_time = NaiveTime::from_hms_opt(DEFAULT_REMINDER_TIME.0, DEFAULT_REMINDER_TIME.1, 0).expect("valid time");
    TaskFields {
        title: title.chars().take(MAX_TITLE_CHARS).collect(),
        date: date.map(|d| d.format("%Y-%m-%d").to_string()),
        time: time.map(|t| t.format("%H:%M").to_string()),
        notify_at: match (reminder, date) {
            (true, Some(d)) => Some(format!("{}T{}", d.format("%Y-%m-%d"), time.unwrap_or(default_time).format("%H:%M"))),
            _ => None,
        },
    }
}

pub(crate) fn metric_value_json(value: Option<f64>, exercise: &Option<String>, sets: Option<i64>, reps: Option<i64>) -> String {
    let mut map = Map::new();
    if let Some(v) = value {
        map.insert("value".into(), Value::from(v));
    }
    if let Some(e) = exercise {
        map.insert("exercise".into(), Value::from(e.clone()));
    }
    if let Some(s) = sets {
        map.insert("sets".into(), Value::from(s));
    }
    if let Some(r) = reps {
        map.insert("reps".into(), Value::from(r));
    }
    Value::Object(map).to_string()
}

fn insert_item(conn: &Connection, block_id: &str, item: &ValidItem, signature: &str, now: &str) -> rusqlite::Result<ItemRef> {
    let id = new_id();
    match item {
        ValidItem::Action { reminder, title, date, time } => {
            let f = task_fields(*reminder, title, *date, *time);
            conn.execute(
                "INSERT INTO task (task_id, title, date, time, notify_at, status, origin, block_id, item_signature, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'open', 'extracted', ?6, ?7, ?8, ?8)",
                params![id, f.title, f.date, f.time, f.notify_at, block_id, signature, now],
            )?;
            Ok(ItemRef::Task(id))
        }
        ValidItem::Routine { title, days, time } => {
            Ok(ItemRef::Routine(insert_routine(conn, title, &routine_days(days, *time), Some(block_id), Some(signature), now)?))
        }
        ValidItem::Metric { kind, date, value, unit, exercise, sets, reps } => {
            conn.execute(
                "INSERT INTO metric_record (metric_id, type, value_json, unit, date, origin, block_id, item_signature, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'extracted', ?6, ?7, ?8)",
                params![
                    id,
                    kind.as_str(),
                    metric_value_json(*value, exercise, *sets, *reps),
                    unit.map(Unit::as_str),
                    date.format("%Y-%m-%d").to_string(),
                    block_id,
                    signature,
                    now
                ],
            )?;
            Ok(ItemRef::Metric(id))
        }
    }
}

fn update_item(conn: &Connection, target: &ItemRef, block_id: &str, item: &ValidItem, signature: &str, now: &str) -> rusqlite::Result<()> {
    match (target, item) {
        (ItemRef::Task(id), ValidItem::Action { reminder, title, date, time }) => {
            let f = task_fields(*reminder, title, *date, *time);
            conn.execute(
                "UPDATE task SET title = ?1, date = ?2, time = ?3, notified_at = CASE WHEN notify_at IS ?4 THEN notified_at ELSE NULL END, notify_at = ?4, item_signature = ?5, source_missing = 0, updated_at = ?6, block_id = ?8 WHERE task_id = ?7",
                params![f.title, f.date, f.time, f.notify_at, signature, now, id, block_id],
            )?;
        }
        (ItemRef::Metric(id), ValidItem::Metric { kind, date, value, unit, exercise, sets, reps }) => {
            conn.execute(
                "UPDATE metric_record SET type = ?1, value_json = ?2, unit = ?3, date = ?4, item_signature = ?5, source_missing = 0, block_id = ?7 WHERE metric_id = ?6",
                params![
                    kind.as_str(),
                    metric_value_json(*value, exercise, *sets, *reps),
                    unit.map(Unit::as_str),
                    date.format("%Y-%m-%d").to_string(),
                    signature,
                    id,
                    block_id
                ],
            )?;
        }
        // the caller rolls the occurrences afterwards
        (ItemRef::Routine(id), ValidItem::Routine { title, days, time }) => {
            conn.execute(
                "UPDATE routine SET title = ?1, days_json = ?2, item_signature = ?3, source_missing = 0, updated_at = ?4, block_id = ?5 WHERE routine_id = ?6",
                params![
                    title.chars().take(MAX_TITLE_CHARS).collect::<String>(),
                    serde_json::to_string(&routine_days(days, *time)).expect("days serialize"),
                    signature,
                    now,
                    block_id,
                    id
                ],
            )?;
        }
        _ => unreachable!("pairing only joins items of the same group"),
    }
    Ok(())
}

/// Every day of an extracted routine gets the item's one time (or none).
fn routine_days(days: &[Weekday], time: Option<NaiveTime>) -> Vec<RoutineDay> {
    let time = time.map(|t| t.format("%H:%M").to_string());
    days.iter().map(|&day| RoutineDay { day, time: time.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_databases;
    use crate::extraction::parse_extraction;

    const NOW: &str = "2026-10-06T10:00:00+03:00";
    fn now() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(NOW).unwrap()
    }
    fn reference() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, 6).unwrap()
    }
    fn setup() -> (tempfile::TempDir, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(tmp.path()).unwrap().pla;
        conn.execute(
            "INSERT INTO block (block_id, note_path, position, text, text_hash, first_seen_at, last_seen_at) VALUES ('b1', 'n.md', 0, 'x', 'h', ?1, ?1)",
            [NOW],
        )
        .unwrap();
        (tmp, conn)
    }
    fn apply(conn: &Connection, json: &str) -> Vec<Outcome> {
        let ex = parse_extraction(&format!(r#"{{"items": [{json}]}}"#)).unwrap();
        apply_block_items(conn, "b1", reference(), &ex, &ValidationSettings::default(), None, now()).unwrap()
    }
    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }
    fn task_row(conn: &Connection) -> (String, Option<String>, Option<String>, Option<String>) {
        conn.query_row("SELECT title, date, time, notify_at FROM task", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap()
    }

    const DENTIST: &str = r#"{"type":"task","title":"Dişçi","when":{"day_offset":1,"time":"09:00"}}"#;

    #[test]
    fn adds_a_dated_task_with_its_source() {
        let (_t, conn) = setup();
        let out = apply(&conn, DENTIST);
        assert!(matches!(&out[..], [Outcome::Added(ItemRef::Task(_))]));
        assert_eq!(task_row(&conn), ("Dişçi".into(), Some("2026-10-07".into()), Some("09:00".into()), None));
        let (origin, block, sig): (String, String, String) =
            conn.query_row("SELECT origin, block_id, item_signature FROM task", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((origin.as_str(), block.as_str(), sig.as_str()), ("extracted", "b1", "action:dişçi"));
    }

    #[test]
    fn a_rejection_is_kept_only_with_its_deletion() {
        // architecture review M9: remembering the rejection and deleting the item are one step
        let (_t, conn) = setup();
        apply(&conn, DENTIST);
        let id: String = conn.query_row("SELECT task_id FROM task", [], |r| r.get(0)).unwrap();
        conn.execute_batch("CREATE TRIGGER no_delete BEFORE DELETE ON task BEGIN SELECT RAISE(ABORT, 'locked'); END;").unwrap();
        assert!(reject_item(&conn, &ItemRef::Task(id.clone()), now()).is_err());
        assert_eq!((count(&conn, "rejection"), count(&conn, "task")), (0, 1), "nothing half done");
        conn.execute_batch("DROP TRIGGER no_delete;").unwrap();
        let tx = conn.unchecked_transaction().unwrap(); // inside a caller's transaction too
        assert!(reject_item(&tx, &ItemRef::Task(id), now()).unwrap());
        tx.commit().unwrap();
        assert_eq!((count(&conn, "rejection"), count(&conn, "task")), (1, 0));
    }

    #[test]
    fn reapplying_updates_instead_of_duplicating() {
        let (_t, conn) = setup();
        apply(&conn, DENTIST);
        let out = apply(&conn, DENTIST);
        assert!(matches!(&out[..], [Outcome::Updated(ItemRef::Task(_))]));
        assert_eq!(count(&conn, "task"), 1);
    }

    #[test]
    fn a_reworded_single_item_updates_the_existing_one() {
        // Review Focus 1: FR-EXT-016 when the user fixes the wording
        let (_t, conn) = setup();
        apply(&conn, DENTIST);
        apply(&conn, r#"{"type":"task","title":"Dişçi randevusu","when":{"day_offset":2,"time":"10:00"}}"#);
        assert_eq!(count(&conn, "task"), 1);
        assert_eq!(task_row(&conn), ("Dişçi randevusu".into(), Some("2026-10-08".into()), Some("10:00".into()), None));
    }

    #[test]
    fn user_edited_or_completed_items_win() {
        // Review Focus 2: FR-EXT-017
        let (_t, conn) = setup();
        apply(&conn, DENTIST);
        conn.execute("UPDATE task SET title = 'Benim başlığım', user_modified = 1", []).unwrap();
        let out = apply(&conn, r#"{"type":"task","title":"Dişçi","when":{"day_offset":3}}"#);
        assert!(matches!(&out[..], [Outcome::KeptUserVersion(_)]));
        assert_eq!(task_row(&conn).0, "Benim başlığım");

        conn.execute("UPDATE task SET user_modified = 0, status = 'done'", []).unwrap();
        let out = apply(&conn, DENTIST);
        assert!(matches!(&out[..], [Outcome::KeptUserVersion(_)]));
        assert_eq!(count(&conn, "task"), 1);
    }

    #[test]
    fn rejected_items_are_not_recreated() {
        // Review Focus 2: FR-EXT-018/019
        let (_t, conn) = setup();
        let Outcome::Added(item) = apply(&conn, DENTIST).remove(0) else { panic!("expected Added") };
        assert!(reject_item(&conn, &item, now()).unwrap());
        assert_eq!(count(&conn, "task"), 0);
        assert_eq!(count(&conn, "rejection"), 1);
        let out = apply(&conn, DENTIST);
        assert_eq!(out, vec![Outcome::Rejected { signature: "action:dişçi".into() }]);
        assert_eq!(count(&conn, "task"), 0);
        assert!(!reject_item(&conn, &item, now()).unwrap(), "unknown item");
    }

    #[test]
    fn reminders_get_a_notification_time() {
        let (_t, conn) = setup();
        apply(&conn, r#"{"type":"reminder","title":"İlaç","when":{"day_offset":0,"time":"21:30"}}"#);
        assert_eq!(task_row(&conn).3, Some("2026-10-06T21:30".into()));
        conn.execute("DELETE FROM task", []).unwrap();
        apply(&conn, r#"{"type":"reminder","title":"Fatura","when":{"weekday":"fri"}}"#);
        assert_eq!(task_row(&conn).3, Some("2026-10-09T09:00".into()), "date without time notifies at 09:00");
    }

    #[test]
    fn invalid_items_go_to_review_once() {
        let (_t, conn) = setup();
        let out = apply(&conn, r#"{"type":"metric","metric":{"kind":"sleep","value":30,"unit":"h"}}"#);
        assert!(matches!(&out[..], [Outcome::Review { reason, .. }] if reason.contains("plausible")), "{out:?}");
        let again = apply(&conn, r#"{"type":"metric","metric":{"kind":"sleep","value":30,"unit":"h"}}"#);
        assert_eq!(count(&conn, "review_item"), 1, "identical unresolved review item is reused");
        assert!(matches!((&out[0], &again[0]), (Outcome::Review { review_id: a, .. }, Outcome::Review { review_id: b, .. }) if a == b));
        let dateless = apply(&conn, r#"{"type":"reminder","title":"Ara"}"#);
        assert!(matches!(&dateless[..], [Outcome::Review { reason, .. }] if reason == "reminder without a date"));
        assert_eq!(count(&conn, "task"), 0);
    }

    #[test]
    fn metrics_are_stored_canonically_and_workouts_per_exercise() {
        let (_t, conn) = setup();
        let ex = parse_extraction(
            r#"{"items": [
                {"type":"metric","when":{"day_offset":-1},"metric":{"kind":"water","value":4,"unit":"glass"}},
                {"type":"metric","metric":{"kind":"workout","exercise":"Squat","sets":3,"reps":8,"value":80,"unit":"kg"}},
                {"type":"metric","metric":{"kind":"workout","exercise":"Bench","sets":3,"reps":10,"value":60,"unit":"kg"}}
            ]}"#,
        )
        .unwrap();
        apply_block_items(&conn, "b1", reference(), &ex, &ValidationSettings::default(), None, now()).unwrap();
        let rows: Vec<(String, String, Option<String>, String, String)> = conn
            .prepare("SELECT type, value_json, unit, date, item_signature FROM metric_record ORDER BY rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows[0], ("water".into(), r#"{"value":1000.0}"#.into(), Some("ml".into()), "2026-10-05".into(), "metric:water:2026-10-05:1000".into()));
        assert_eq!(rows[1].1, r#"{"value":80.0,"exercise":"Squat","sets":3,"reps":8}"#);
        assert_eq!(rows[1].4, format!("metric:workout:{}:squat", rows[1].3));
        assert_eq!(rows[2].4, format!("metric:workout:{}:bench", rows[2].3));
    }

    fn metric(kind: &str, day_offset: i64, value: f64) -> String {
        format!(r#"{{"type":"metric","when":{{"day_offset":{day_offset}}},"metric":{{"kind":"{kind}","value":{value}}}}}"#)
    }
    /// type, date and value of every record, oldest day first
    fn records(conn: &Connection) -> Vec<(String, String, f64)> {
        conn.prepare("SELECT type, date, json_extract(value_json, '$.value') FROM metric_record ORDER BY date, rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
    fn rec(kind: &str, date: &str, value: f64) -> (String, String, f64) {
        (kind.into(), date.into(), value)
    }

    #[test]
    fn a_record_the_edited_note_dates_differently_moves() {
        // user test finding O5: the paragraph changed and its one night stood on two days
        let (_t, conn) = setup();
        apply(&conn, &metric("sleep", 0, 7.0));
        let out = apply(&conn, &metric("sleep", -1, 7.0));
        assert!(matches!(&out[..], [Outcome::Updated(ItemRef::Metric(_))]), "{out:?}");
        assert_eq!(records(&conn), [rec("sleep", "2026-10-05", 7.0)]);
        // and is found under its new day afterwards
        assert!(matches!(&apply(&conn, &metric("sleep", -1, 7.0))[..], [Outcome::Updated(_)]));
        // each kind on its own
        apply(&conn, &format!("{},{}", metric("sleep", 0, 7.0), metric("weight", 0, 80.0)));
        apply(&conn, &format!("{},{}", metric("sleep", -1, 7.0), metric("weight", -2, 80.0)));
        assert_eq!(records(&conn), [rec("weight", "2026-10-04", 80.0), rec("sleep", "2026-10-05", 7.0)]);
    }

    #[test]
    fn another_days_record_is_not_overwritten() {
        // review of Task 2: the paragraph is rewritten with new values, and the old days are history
        let (_t, conn) = setup();
        apply(&conn, &format!("{},{}", metric("sleep", -2, 6.0), metric("sleep", -1, 7.0)));
        let out = apply(&conn, &format!("{},{}", metric("sleep", -1, 7.0), metric("sleep", 0, 8.0)));
        assert!(matches!(&out[..], [Outcome::Updated(_), Outcome::Added(_)]), "{out:?}");
        assert_eq!(records(&conn), [rec("sleep", "2026-10-04", 6.0), rec("sleep", "2026-10-05", 7.0), rec("sleep", "2026-10-06", 8.0)]);
        let (_t, conn) = setup();
        apply(&conn, &metric("weight", -7, 82.0));
        apply(&conn, &metric("weight", 0, 81.0));
        assert_eq!(records(&conn), [rec("weight", "2026-09-29", 82.0), rec("weight", "2026-10-06", 81.0)]);
        // the value is compared in the unit it is stored in
        let (_t, conn) = setup();
        apply(&conn, r#"{"type":"metric","metric":{"kind":"sleep","value":7,"unit":"h"}}"#);
        apply(&conn, r#"{"type":"metric","when":{"day_offset":-1},"metric":{"kind":"sleep","value":420,"unit":"min"}}"#);
        assert_eq!(records(&conn), [rec("sleep", "2026-10-05", 7.0)]);
    }

    #[test]
    fn two_days_of_one_kind_stay_two_records() {
        // "Pazartesi 6, salı 7 saat uyudum" (metrics final review I1)
        let (_t, conn) = setup();
        let both = format!("{},{}", metric("sleep", -2, 6.0), metric("sleep", -1, 7.0));
        apply(&conn, &both);
        apply(&conn, &both);
        assert_eq!(records(&conn), [rec("sleep", "2026-10-04", 6.0), rec("sleep", "2026-10-05", 7.0)]);
        // a third night is a new one, not one of the two moved
        let out = apply(&conn, &format!("{both},{}", metric("sleep", 0, 8.0)));
        assert!(matches!(&out[..], [Outcome::Updated(_), Outcome::Updated(_), Outcome::Added(_)]), "{out:?}");
        // two left over on either side: nobody can say which is which
        let out = apply(&conn, &format!("{},{},{}", metric("sleep", -2, 6.0), metric("sleep", -4, 7.0), metric("sleep", -5, 8.0)));
        assert!(matches!(&out[..], [Outcome::Updated(_), Outcome::Added(_), Outcome::Added(_)]), "{out:?}");
        // one night first, then two
        let (_t, conn) = setup();
        apply(&conn, &metric("sleep", -1, 7.0));
        apply(&conn, &both);
        assert_eq!(records(&conn), [rec("sleep", "2026-10-04", 6.0), rec("sleep", "2026-10-05", 7.0)]);
    }

    #[test]
    fn only_an_untouched_record_of_this_block_moves() {
        let (_t, conn) = setup();
        // water adds up, and a workout is its exercise on its day
        apply(&conn, &metric("water", 0, 500.0));
        assert!(matches!(&apply(&conn, &metric("water", -1, 500.0))[..], [Outcome::Added(_)]));
        let squat =
            |day: i64| format!(r#"{{"type":"metric","when":{{"day_offset":{day}}},"metric":{{"kind":"workout","exercise":"squat","sets":5,"reps":5}}}}"#);
        apply(&conn, &squat(0));
        assert!(matches!(&apply(&conn, &squat(-1))[..], [Outcome::Added(_)]));
        // what the user corrected stays where they put it
        apply(&conn, &metric("sleep", 0, 7.0));
        conn.execute("UPDATE metric_record SET user_modified = 1 WHERE type = 'sleep'", []).unwrap();
        assert!(matches!(&apply(&conn, &metric("sleep", -1, 7.0))[..], [Outcome::Added(_)]));
        // a paragraph that was deleted keeps its record; the new one beside it has its own
        let (_t, conn) = setup();
        apply(&conn, &metric("sleep", 0, 7.0));
        conn.execute("UPDATE block SET missing = 1, missing_since = ?1 WHERE block_id = 'b1'", [NOW]).unwrap();
        conn.execute(
            "INSERT INTO block (block_id, note_path, position, text, text_hash, first_seen_at, last_seen_at) VALUES ('b2', 'n.md', 0, 'y', 'h2', ?1, ?1)",
            [NOW],
        )
        .unwrap();
        let ex = parse_extraction(&format!(r#"{{"items": [{}]}}"#, metric("sleep", -1, 6.0))).unwrap();
        let out = apply_block_items(&conn, "b2", reference(), &ex, &ValidationSettings::default(), None, now()).unwrap();
        assert!(matches!(&out[..], [Outcome::Added(_)]), "{out:?}");
        assert_eq!(count(&conn, "metric_record"), 2);
    }

    #[test]
    fn unreadable_answers_are_kept_for_review() {
        let (_t, conn) = setup();
        let out = record_unreadable_answer(&conn, "b1", r#"{"items": [{"type": "ta"#, "EOF while parsing", now()).unwrap();
        assert!(matches!(out, Outcome::Review { .. }));
        let payload: String = conn.query_row("SELECT payload_json FROM review_item", [], |r| r.get(0)).unwrap();
        assert!(payload.contains("raw_answer"));
    }

    #[test]
    fn several_reworded_items_update_their_own_counterparts() {
        // Final review I2(a)
        let (_t, conn) = setup();
        apply(&conn, r#"{"type":"task","title":"Dişçi"},{"type":"task","title":"Market"}"#);
        apply(&conn, r#"{"type":"task","title":"Markete git"},{"type":"task","title":"Dişçiye git"}"#);
        let titles: Vec<String> =
            conn.prepare("SELECT title FROM task ORDER BY title").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(titles, vec!["Dişçiye git", "Markete git"]);
    }

    #[test]
    fn a_reworded_rejected_item_stays_rejected() {
        // Final review I2(b): FR-EXT-017/019
        let (_t, conn) = setup();
        let Outcome::Added(item) = apply(&conn, DENTIST).remove(0) else { panic!("expected Added") };
        reject_item(&conn, &item, now()).unwrap();
        let out = apply(&conn, r#"{"type":"task","title":"Dişçiye git","when":{"day_offset":1}}"#);
        assert!(matches!(&out[..], [Outcome::Rejected { .. }]), "{out:?}");
        assert_eq!(count(&conn, "task"), 0);
    }

    #[test]
    fn an_unrelated_item_is_not_taken_for_the_old_one() {
        // Final review I2(c): the user finished one appointment and reused the line for another
        let (_t, conn) = setup();
        apply(&conn, r#"{"type":"task","title":"Dişçi randevusu"}"#);
        conn.execute("UPDATE task SET status = 'done'", []).unwrap();
        let out = apply(&conn, r#"{"type":"task","title":"Kuaför randevusu"}"#);
        assert!(matches!(&out[..], [Outcome::Added(_)]), "{out:?}");
        assert_eq!(count(&conn, "task"), 2);
    }

    #[test]
    fn first_sight_skips_past_actions_but_keeps_metrics() {
        // Decision 3 (2026-10-02)
        let (_t, conn) = setup();
        let ex = parse_extraction(
            r#"{"items": [
                {"type":"task","title":"Eski iş","when":{"day_offset":-3}},
                {"type":"task","title":"Yeni iş","when":{"day_offset":2}},
                {"type":"metric","when":{"day_offset":-3},"metric":{"kind":"sleep","value":7,"unit":"h"}}
            ]}"#,
        )
        .unwrap();
        let out = apply_block_items(&conn, "b1", reference(), &ex, &ValidationSettings::default(), Some(reference()), now()).unwrap();
        assert_eq!(out[0], Outcome::SkippedPast);
        assert_eq!(count(&conn, "task"), 1);
        assert_eq!(count(&conn, "metric_record"), 1);
    }

    #[test]
    fn signatures_ignore_case_and_spacing() {
        let a = ValidItem::Action { reminder: false, title: "  Dişçi   Randevusu ".into(), date: None, time: None };
        let b = ValidItem::Action { reminder: true, title: "dişçi randevusu".into(), date: None, time: None };
        assert_eq!(item_signature(&a), item_signature(&b));
    }
    #[test]
    fn a_resolved_review_item_does_not_come_back() {
        // Review Focus 3
        let (_t, conn) = setup();
        let bad = r#"{"type":"metric","metric":{"kind":"sleep","value":30,"unit":"h"}}"#;
        apply(&conn, bad);
        conn.execute("UPDATE review_item SET resolved = 1", []).unwrap();
        assert_eq!(apply(&conn, bad), vec![Outcome::AlreadyReviewed]);
        assert_eq!(count(&conn, "review_item"), 1);
    }

    #[test]
    fn action_signature_matches_item_signature() {
        let item = ValidItem::Action { reminder: false, title: " Dişçi  Randevusu".into(), date: None, time: None };
        assert_eq!(action_signature(" Dişçi  Randevusu"), item_signature(&item));
    }
    #[test]
    fn an_extraction_update_with_a_new_time_re_arms_the_reminder() {
        // Review Focus 5
        let (_t, conn) = setup();
        apply(&conn, r#"{"type":"reminder","title":"İlaç","when":{"day_offset":0,"time":"21:30"}}"#);
        conn.execute("UPDATE task SET notified_at = '2026-10-06T21:30'", []).unwrap();
        apply(&conn, r#"{"type":"reminder","title":"İlaç","when":{"day_offset":0,"time":"21:30"}}"#);
        let kept: Option<String> = conn.query_row("SELECT notified_at FROM task", [], |r| r.get(0)).unwrap();
        assert!(kept.is_some(), "same time: stays notified");
        apply(&conn, r#"{"type":"reminder","title":"İlaç","when":{"day_offset":0,"time":"22:00"}}"#);
        let cleared: Option<String> = conn.query_row("SELECT notified_at FROM task", [], |r| r.get(0)).unwrap();
        assert!(cleared.is_none(), "new time: fires again");
    }

    #[test]
    fn a_routine_occurrence_is_not_an_existing_item_of_its_block() {
        let (_t, conn) = setup();
        let days = [crate::extraction::Weekday::Tue].map(|day| crate::routines::RoutineDay { day, time: None });
        let routine = crate::routines::insert_routine(&conn, "Spor", &days, Some("b1"), Some("routine:spor"), NOW).unwrap();
        crate::routines::roll(&conn, reference(), now()).unwrap();
        let occurrences = || -> Vec<(String, String)> {
            let mut stmt = conn.prepare("SELECT task_id, title FROM task WHERE routine_id = ?1 ORDER BY date").unwrap();
            stmt.query_map([&routine], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let before = occurrences();
        assert_eq!(before.len(), 2);
        apply(&conn, r#"{"type":"task","title":"Spor"}"#);
        assert_eq!(occurrences(), before, "the occurrences are left alone");
        assert_eq!(count(&conn, "task"), 3, "a new task was added next to them");
        assert_eq!(count(&conn, "task WHERE routine_id IS NULL"), 1);
    }

    // --- routines (spec 2026-10-18, Task 5) ---

    const SPOR: &str = r#"{"type":"task","title":"Spor","when":{"repeat":["sun","mon","wed","thu","fri"],"time":"20:00"}}"#;
    const NOTE: &str = "n.md";

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }
    fn now_on(date: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("{date}T10:00:00+03:00")).unwrap()
    }
    fn apply_at(conn: &Connection, json: &str, now: DateTime<FixedOffset>) -> Vec<Outcome> {
        let ex = parse_extraction(&format!(r#"{{"items": [{json}]}}"#)).unwrap();
        apply_block_items(conn, "b1", now.date_naive(), &ex, &ValidationSettings::default(), None, now).unwrap()
    }
    fn n(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }
    fn days_of(conn: &Connection) -> String {
        let json: String = conn.query_row("SELECT days_json FROM routine", [], |r| r.get(0)).unwrap();
        let days: Vec<crate::routines::RoutineDay> = serde_json::from_str(&json).unwrap();
        days.iter().map(|d| serde_json::to_value(d.day).unwrap().as_str().unwrap().to_owned()).collect::<Vec<_>>().join(",")
    }
    fn routine_input(title: &str, days: &[(&str, Option<&str>)]) -> crate::routines::RoutineInput {
        let days = days.iter().map(|(d, t)| serde_json::from_value(serde_json::json!({"day": d, "time": t})).unwrap()).collect();
        crate::routines::RoutineInput { title: title.into(), days }
    }
    /// The behaviour before routines: one "Spor" task per day in the block; the one on `done` is ticked.
    fn seed_five_spor_tasks(conn: &Connection, block: &str, done: &str) {
        for date in ["2026-10-25", "2026-10-26", "2026-10-28", "2026-10-29", "2026-10-30"] {
            conn.execute(
                "INSERT INTO task (task_id, title, date, time, status, origin, block_id, item_signature, created_at, updated_at)
                 VALUES (?1, 'Spor', ?2, '20:00', CASE WHEN ?2 = ?3 THEN 'done' ELSE 'open' END, 'extracted', ?4, 'action:spor', ?5, ?5)",
                params![new_id(), date, done, block, NOW],
            )
            .unwrap();
        }
    }

    #[test]
    fn a_repeat_becomes_one_routine_with_its_occurrences() {
        let (_t, conn) = setup();
        let out = apply_at(&conn, SPOR, now_on("2026-10-26"));
        assert!(matches!(out[0], Outcome::Added(ItemRef::Routine(_))), "{out:?}");
        assert_eq!(n(&conn, "SELECT count(*) FROM routine"), 1);
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE routine_id IS NOT NULL AND status = 'open'"), 2);
        let (block, sig): (String, String) = conn.query_row("SELECT block_id, item_signature FROM routine", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((block.as_str(), sig.as_str()), ("b1", "routine:spor"));
        assert_eq!(days_of(&conn), "mon,wed,thu,fri,sun");
        let notify: String = conn.query_row("SELECT notify_at FROM task WHERE date = '2026-10-26'", [], |r| r.get(0)).unwrap();
        assert_eq!(notify, "2026-10-26T20:00", "every day gets the item's time");
    }

    #[test]
    fn the_routine_takes_over_the_one_off_copies_of_its_block() {
        let (_t, conn) = setup();
        // the behaviour before: five "Spor" tasks in the same block, one done
        seed_five_spor_tasks(&conn, "b1", "2026-10-26");
        apply_at(&conn, SPOR, now_on("2026-10-26"));
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE routine_id IS NULL AND status = 'open'"), 0);
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE status = 'done' AND superseded_by IS NULL"), 1, "the user's tick stays");
        let rid: String = conn.query_row("SELECT routine_id FROM routine", [], |r| r.get(0)).unwrap();
        let superseded: i64 =
            conn.query_row("SELECT count(*) FROM task WHERE routine_id IS NULL AND status = 'cancelled' AND superseded_by = ?1", [&rid], |r| r.get(0)).unwrap();
        assert_eq!(superseded, 4, "the open copies are cancelled, not deleted");
        assert_eq!(n(&conn, "SELECT count(*) FROM rejection"), 0);
    }

    #[test]
    fn the_routine_adopts_a_done_copy_as_that_days_occurrence() {
        let (_t, conn) = setup();
        // 2026-10-26 is a Monday, a routine day. The user ticked it (set_done marks it theirs), and a second done copy shares its date.
        seed_five_spor_tasks(&conn, "b1", "2026-10-26");
        conn.execute("UPDATE task SET user_modified = 1 WHERE status = 'done'", []).unwrap();
        conn.execute(
            "INSERT INTO task (task_id, title, date, status, origin, block_id, item_signature, created_at, updated_at)
             VALUES ('twin', 'Spor', '2026-10-26', 'done', 'extracted', 'b1', 'action:spor', ?1, ?1)",
            [NOW],
        )
        .unwrap();
        apply_at(&conn, SPOR, now_on("2026-10-26"));
        let rid: String = conn.query_row("SELECT routine_id FROM routine", [], |r| r.get(0)).unwrap();
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE date = '2026-10-26' AND status = 'open'"), 0, "no second occurrence for today");
        let adopted: Vec<(String, String, bool, Option<String>)> = conn
            .prepare("SELECT status, routine_date, user_modified, superseded_by FROM task WHERE routine_id = ?1 AND date = '2026-10-26'")
            .unwrap()
            .query_map([&rid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(adopted.len(), 1, "one done copy per day becomes the occurrence");
        assert_eq!(adopted[0].0, "done");
        assert_eq!(adopted[0].1, "2026-10-26");
        assert_eq!(adopted[0].3, None);
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE status = 'done'"), 2, "nothing is unticked");
        let view = &crate::routines::list_routines(&conn, d("2026-10-26")).unwrap()[0];
        assert_eq!(view.week_done, 1);
    }

    #[test]
    fn the_takeover_spares_a_similar_task_on_a_day_the_routine_skips() {
        let (_t, conn) = setup();
        // 2026-10-27 is a Tuesday; the routine runs mon, wed, thu, fri, sun
        conn.execute(
            "INSERT INTO task (task_id, title, date, status, origin, block_id, item_signature, created_at, updated_at)
             VALUES ('bag', 'Spor çantası al', '2026-10-27', 'open', 'extracted', 'b1', 'action:spor çantası al', ?1, ?1)",
            [NOW],
        )
        .unwrap();
        apply_at(&conn, SPOR, now_on("2026-10-26"));
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE task_id = 'bag' AND status = 'open' AND superseded_by IS NULL"), 1);
    }

    #[test]
    fn deleting_a_routine_does_not_reopen_the_copies_it_took_over() {
        let (_t, conn) = setup();
        seed_five_spor_tasks(&conn, "b1", "2026-10-26");
        apply_at(&conn, SPOR, now_on("2026-10-26"));
        let rid: String = conn.query_row("SELECT routine_id FROM routine", [], |r| r.get(0)).unwrap();
        crate::routines::delete_routine(&conn, &rid, now_on("2026-11-16")).unwrap();
        assert_eq!(n(&conn, "SELECT count(*) FROM routine"), 0);
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE status = 'open'"), 0, "old copies do not come back overdue");
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE status = 'cancelled' AND superseded_by IS NULL AND routine_id IS NULL"), 4);
    }

    #[test]
    fn undoing_a_new_routine_brings_back_the_copies_it_took_over() {
        let (_t, conn) = setup();
        seed_five_spor_tasks(&conn, "b1", "2026-10-26");
        let Outcome::Added(item) = apply_at(&conn, SPOR, now_on("2026-10-26")).remove(0) else { panic!("expected Added") };
        reject_item(&conn, &item, now()).unwrap();
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE status = 'open' AND superseded_by IS NULL AND routine_id IS NULL"), 4);
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE status = 'done' AND date = '2026-10-26'"), 1);
        assert_eq!(n(&conn, "SELECT count(*) FROM task"), 5, "the routine's occurrences are gone, the copies are back");
        assert_eq!(n(&conn, "SELECT count(*) FROM routine"), 0);
        assert!(matches!(apply_at(&conn, SPOR, now_on("2026-10-26"))[0], Outcome::Rejected { .. }));
    }

    #[test]
    fn the_takeover_leaves_touched_unrelated_and_other_blocks_tasks_alone() {
        let (_t, conn) = setup();
        conn.execute(
            "INSERT INTO block (block_id, note_path, position, text, text_hash, first_seen_at, last_seen_at) VALUES ('b2', 'n.md', 1, 'y', 'h2', ?1, ?1)",
            [NOW],
        )
        .unwrap();
        seed_five_spor_tasks(&conn, "b1", "none");
        seed_five_spor_tasks(&conn, "b2", "none");
        conn.execute("UPDATE task SET user_modified = 1 WHERE block_id = 'b1' AND date = '2026-10-28'", []).unwrap();
        conn.execute(
            "INSERT INTO task (task_id, title, status, origin, block_id, item_signature, created_at, updated_at)
             VALUES ('other', 'Market', 'open', 'extracted', 'b1', 'action:market', ?1, ?1)",
            [NOW],
        )
        .unwrap();
        // "Spor çantası al" is like "Spor", but it is this run's own task
        let out = apply_at(&conn, &format!(r#"{SPOR},{{"type":"task","title":"Spor çantası al"}}"#), now_on("2026-10-26"));
        assert!(matches!(&out[..], [Outcome::Added(ItemRef::Routine(_)), Outcome::Updated(ItemRef::Task(_))]), "{out:?}");
        let left: Vec<String> = conn
            .prepare("SELECT title FROM task WHERE routine_id IS NULL AND block_id = 'b1' AND superseded_by IS NULL AND status = 'open' ORDER BY title")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(left, ["Market", "Spor", "Spor çantası al"], "the user-edited copy, the unrelated task and this run's task stay");
        assert_eq!(n(&conn, "SELECT count(*) FROM task WHERE user_modified = 1 AND block_id = 'b1'"), 1);
        assert_eq!(
            n(&conn, "SELECT count(*) FROM task WHERE block_id = 'b1' AND status = 'cancelled' AND superseded_by IS NOT NULL"),
            3,
            "only the untouched copies"
        );
        assert_eq!(
            n(&conn, "SELECT count(*) FROM task WHERE block_id = 'b2' AND routine_id IS NULL AND status = 'open' AND superseded_by IS NULL"),
            5,
            "another block's copies stay"
        );
    }

    #[test]
    fn a_changed_note_updates_the_routine_unless_the_user_edited_it() {
        let (_t, conn) = setup();
        apply_at(&conn, SPOR, now_on("2026-10-26"));
        let out = apply_at(&conn, &SPOR.replace(r#","fri""#, ""), now_on("2026-10-26"));
        assert!(matches!(out[0], Outcome::Updated(ItemRef::Routine(_))), "{out:?}");
        assert_eq!(days_of(&conn), "mon,wed,thu,sun");
        let rid: String = conn.query_row("SELECT routine_id FROM routine", [], |r| r.get(0)).unwrap();
        crate::routines::edit_routine(&conn, &rid, &routine_input("Spor", &[("mon", Some("21:00"))]), d("2026-10-26"), now_on("2026-10-26")).unwrap();
        let out = apply_at(&conn, SPOR, now_on("2026-10-26"));
        assert!(matches!(out[0], Outcome::KeptUserVersion(_)), "{out:?}");
        assert_eq!(days_of(&conn), "mon");
        assert_eq!(n(&conn, "SELECT count(*) FROM routine"), 1);
    }

    #[test]
    fn an_update_rolls_the_occurrences() {
        let (_t, conn) = setup();
        apply_at(&conn, SPOR, now_on("2026-10-26"));
        apply_at(&conn, &SPOR.replace("20:00", "21:00"), now_on("2026-10-26"));
        let times: Vec<String> = conn
            .prepare("SELECT time FROM task WHERE status = 'open' ORDER BY date")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(times, ["21:00", "21:00"]);
    }

    #[test]
    fn an_undone_routine_does_not_come_back() {
        let (_t, conn) = setup();
        let Outcome::Added(item) = apply_at(&conn, SPOR, now_on("2026-10-26")).remove(0) else { panic!("expected Added") };
        reject_item(&conn, &item, now()).unwrap();
        assert!(matches!(apply_at(&conn, SPOR, now_on("2026-10-26"))[0], Outcome::Rejected { .. }));
        let reworded = SPOR.replace(r#""Spor""#, r#""Spora git""#);
        assert!(matches!(apply_at(&conn, &reworded, now_on("2026-10-26"))[0], Outcome::Rejected { .. }), "reworded too");
        assert_eq!(n(&conn, "SELECT count(*) FROM routine"), 0);
    }

    #[test]
    fn a_routine_whose_note_is_gone_is_marked_but_keeps_running() {
        let (_t, conn) = setup();
        apply_at(&conn, SPOR, now_on("2026-10-26"));
        crate::pipeline::blocks::mark_note_missing(&conn, NOTE, now()).unwrap();
        assert_eq!(n(&conn, "SELECT count(*) FROM routine WHERE source_missing = 1"), 1);
        crate::routines::roll(&conn, d("2026-10-28"), now_on("2026-10-28")).unwrap();
        assert!(n(&conn, "SELECT count(*) FROM task WHERE routine_id IS NOT NULL AND status = 'open'") > 0);
    }

    #[test]
    fn one_task_in_the_words_of_two_devices() {
        let same = |a: &str, b: &str| is_the_same_task(&action_signature(a), &action_signature(b));
        assert!(same("Fatura ödemesi", "Faturayı öde") && same("Berber randevusu", "Berberden randevu al"));
        assert!(!same("Ali'yi ara", "Ali'ye yaz"));
        assert!(!is_the_same_task(&action_signature("Spor"), &routine_signature("Spor yap")), "a routine is no task");
    }

    #[test]
    fn routine_signature_matches_item_signature() {
        let item = ValidItem::Routine { title: " Sabah  Yürüyüşü".into(), days: vec![crate::extraction::Weekday::Mon], time: None };
        assert_eq!(routine_signature(" Sabah  Yürüyüşü"), item_signature(&item));
        assert_eq!(split_signature("routine:sabah yürüyüşü"), ("routine", "sabah yürüyüşü"));
    }
}
