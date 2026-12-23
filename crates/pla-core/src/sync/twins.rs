//! One task, extracted by two devices (MOB-SYN-003): the copies are linked and one stays open.
//!
//! Each device's model words a paragraph its own way ("Fatura ödemesi", "Faturayı öde": user test
//! finding B-05), so after every round each device looks through the tasks extraction made of one
//! paragraph. Of a pair that is one task, the copy with the greater id is cancelled and its item
//! signature becomes a link to the one that stays; a copy the user edited or finished stays whatever
//! its id, and two such copies both stay. A doubtful pair is left alone: a task lost is worse than one
//! shown twice.
//!
//! Why every device ends with the same tasks: a link is an ordinary change of the row, logged and
//! settled field by field by the clock like any other, so once every log is read all devices hold the
//! same rows and `links` finds nothing more to do on any of them. Links made at the same time by
//! devices that knew different things cannot hide a task either: a linked copy comes back when the
//! user or an extraction changed it meanwhile, or when its links do not end at a task that is there
//! (`comes_back`), and that is read from the same rows too. A link only goes from an untouched copy to
//! a touched one or to a smaller id, so linking and coming back cannot follow each other for ever.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};

use super::apply::settle_completion;
use super::hlc::Hlc;
use super::log::DELETED_FIELD;
use super::outbox::with_muted;
use crate::pipeline::items::is_the_same_task;

/// A linked copy's signature: `twin|<the task that stays>|<date>|<time>|<its own signature>`, with
/// the day and the hour it had when it was linked.
const LINK: &str = "twin|";

struct Link<'a> {
    to: &'a str,
    date: &'a str,
    time: &'a str,
    own: &'a str,
}

fn link_of(signature: &str) -> Option<Link<'_>> {
    let mut parts = signature.strip_prefix(LINK)?.splitn(4, '|');
    Some(Link { to: parts.next()?, date: parts.next()?, time: parts.next()?, own: parts.next()? })
}

/// The signature extraction gave the item, also of a linked copy.
pub(crate) fn own_signature(signature: &str) -> &str {
    link_of(signature).map_or(signature, |l| l.own)
}

/// The copies linked to the task `id`, directly or through another: (task id, block, own signature).
/// They are the same task to the user, so they go with it (`pipeline::items::reject_item`).
pub(crate) fn copies_of(conn: &Connection, id: &str) -> rusqlite::Result<Vec<(String, Option<String>, String)>> {
    let mut found: Vec<(String, Option<String>, String)> = Vec::new();
    let mut st = conn.prepare_cached("SELECT task_id, block_id, item_signature FROM task WHERE substr(item_signature, 1, length(?1)) = ?1")?;
    let mut next = vec![id.to_owned()];
    while let Some(to) = next.pop() {
        for row in st.query_map([format!("{LINK}{to}|")], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))? {
            let (copy, block, signature): (String, Option<String>, String) = row?;
            if copy != id && !found.iter().any(|(f, ..)| *f == copy) {
                next.push(copy.clone());
                found.push((copy, block, own_signature(&signature).to_owned()));
            }
        }
    }
    Ok(found)
}

/// One task extraction made, not of a routine.
struct Row {
    id: String,
    block: Option<String>,
    signature: String,
    date: Option<String>,
    time: Option<String>,
    status: String,
    /// The user edited, snoozed or finished it: it is theirs.
    touched: bool,
    completed: bool,
    notify_at: Option<String>,
    created_at: String,
    /// The device whose extraction made it, from the clock of its creation.
    device: Option<String>,
    /// An extraction that did not know the link yet wrote its signature after the link cancelled it.
    /// (A routine's copies are cancelled long after their signature, `take_over_copies`.)
    rewritten: bool,
}

impl Row {
    fn own(&self) -> &str {
        own_signature(&self.signature)
    }
    fn is_shown(&self) -> bool {
        self.status != "cancelled" && link_of(&self.signature).is_none()
    }
}

/// The linked copies, and every paragraph's tasks where it has more than one.
fn rows(conn: &Connection) -> rusqlite::Result<Vec<Row>> {
    const EXTRACTED: &str = "origin = 'extracted' AND routine_id IS NULL AND routine_date IS NULL AND item_signature IS NOT NULL";
    let clock = |field: &str| format!("(SELECT hlc FROM sync_field_clock WHERE tbl = 'task' AND row_id = task_id AND field = '{field}')");
    conn.prepare(&format!(
        "SELECT task_id, block_id, item_signature, date, time, status, user_modified, completed_at IS NOT NULL, notify_at, created_at, {},
                superseded_by IS NULL AND {} > {}
         FROM task WHERE {EXTRACTED} AND (substr(item_signature, 1, length(?1)) = ?1
            OR block_id IN (SELECT block_id FROM task WHERE {EXTRACTED} GROUP BY block_id HAVING COUNT(*) > 1))
         ORDER BY task_id",
        clock("created_at"),
        clock("item_signature"),
        clock("status"),
    ))?
    .query_map([LINK], |r| {
        let status: String = r.get(5)?;
        Ok(Row {
            id: r.get(0)?,
            block: r.get(1)?,
            signature: r.get(2)?,
            date: r.get(3)?,
            time: r.get(4)?,
            touched: r.get::<_, bool>(6)? || status == "done",
            rewritten: status == "cancelled" && r.get::<_, Option<bool>>(11)?.unwrap_or(false),
            status,
            completed: r.get(7)?,
            notify_at: r.get(8)?,
            created_at: r.get(9)?,
            device: r.get::<_, Option<String>>(10)?.and_then(|c| Hlc::decode(&c)).map(|c| c.device),
        })
    })?
    .collect()
}

/// Links what two devices extracted twice and brings back what a link must not hide. Runs after a
/// round's entries are applied, not muted: the changes go to this device's log. Returns the tasks
/// linked now, whose alarms go (MOB-SYN-003: a single reminder).
pub(crate) fn settle(conn: &Connection, now: &str) -> rusqlite::Result<Vec<String>> {
    let mut rows = rows(conn)?;
    let back: Vec<usize> = {
        let links: HashMap<&str, &str> = rows.iter().filter_map(|r| Some((r.id.as_str(), link_of(&r.signature)?.to))).collect();
        let mut back = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            if comes_back(conn, row, &links)? {
                back.push(i);
            }
        }
        back
    };
    for &i in &back {
        let row = &mut rows[i];
        row.signature = row.own().to_owned();
        if row.status == "cancelled" {
            row.status = if row.completed { "done" } else { "open" }.to_owned();
            row.touched |= row.completed;
        }
    }
    let links = links(&rows);
    if back.is_empty() && links.is_empty() {
        return Ok(Vec::new());
    }
    crate::db::atomically(conn, "sync_twins", || {
        for row in back.iter().map(|&i| &rows[i]) {
            conn.execute(
                "UPDATE task SET status = ?1, item_signature = ?2, updated_at = ?3 WHERE task_id = ?4",
                params![row.status, row.signature, now, row.id],
            )?;
            with_muted(conn, || settle_completion(conn, &row.id))?;
        }
        let mut linked = Vec::new();
        for (copy, stays) in links {
            let link = format!("{LINK}{}|{}|{}|{}", stays.id, copy.date.as_deref().unwrap_or(""), copy.time.as_deref().unwrap_or(""), copy.signature);
            // Only as it was read: the user may have finished it in the meantime.
            let changed = conn.execute(
                "UPDATE task SET status = 'cancelled', item_signature = ?1, updated_at = ?2
                 WHERE task_id = ?3 AND status = 'open' AND user_modified = 0 AND item_signature = ?4",
                params![link, now, copy.id, copy.signature],
            )?;
            if changed == 0 {
                continue;
            }
            linked.push(copy.id.clone());
            // A reminder only the copy had moves to the one that stays, unless that is the user's.
            if copy.notify_at.is_some() && (stays.time.is_none() || stays.time == copy.time) {
                conn.execute(
                    "UPDATE task SET time = COALESCE(time, ?1), notify_at = ?2, notified_at = (SELECT notified_at FROM task WHERE task_id = ?3), updated_at = ?4
                     WHERE task_id = ?5 AND status = 'open' AND user_modified = 0 AND notify_at IS NULL",
                    params![copy.time, copy.notify_at, copy.id, now, stays.id],
                )?;
            }
        }
        Ok(linked)
    })
}

/// Whether a linked copy must be shown again.
fn comes_back(conn: &Connection, row: &Row, links: &HashMap<&str, &str>) -> rusqlite::Result<bool> {
    let Some(link) = link_of(&row.signature) else { return Ok(row.rewritten) };
    // The user, or an extraction of the edited note, changed it on a device that had not read the link.
    let moved = (link.date, link.time) != (row.date.as_deref().unwrap_or(""), row.time.as_deref().unwrap_or(""));
    if row.touched || moved || row.status != "cancelled" {
        return Ok(true);
    }
    let mut seen = HashSet::from([row.id.as_str()]);
    let mut at = link.to;
    while let Some(next) = links.get(at) {
        // two devices linked the two copies to each other
        if !seen.insert(at) {
            return Ok(true);
        }
        at = next;
    }
    // Deleted by a device that had not read the link: it did not mean this copy. (One that had, deleted
    // the copies too.) A task that has not arrived yet leaves no tombstone.
    let gone = "SELECT NOT EXISTS (SELECT 1 FROM task WHERE task_id = ?1)
                   AND EXISTS (SELECT 1 FROM sync_field_clock WHERE tbl = 'task' AND row_id = ?1 AND field = ?2)";
    conn.query_row(gone, [at, DELETED_FIELD], |r| r.get(0)).optional().map(|g| g.unwrap_or(false))
}

/// The pairs to link: (the copy that goes, the one that stays).
fn links(rows: &[Row]) -> Vec<(&Row, &Row)> {
    let mut paragraphs: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    for row in rows {
        if let Some(block) = &row.block {
            paragraphs.entry(block).or_default().push(row);
        }
    }
    let mut found: Vec<(&Row, &Row)> = Vec::new();
    for rows in paragraphs.values() {
        let mut shown: Vec<&Row> = rows.iter().copied().filter(|r| r.is_shown()).collect();
        // The same title first: it says more than an alike one.
        for reworded in [false, true] {
            while let Some((copy, stays)) = next_pair(&shown, rows, reworded) {
                shown.retain(|r| r.id != copy.id);
                found.push((copy, stays));
            }
        }
    }
    found
}

/// The first pair of `shown` that is one task, as in `links`. Two copies the user touched stay.
fn next_pair<'a>(shown: &[&'a Row], rows: &[&Row], reworded: bool) -> Option<(&'a Row, &'a Row)> {
    let pairs = shown.iter().enumerate().flat_map(|(i, x)| shown[i + 1..].iter().map(move |y| (*x, *y)));
    pairs
        .filter(|(x, y)| !(x.touched && y.touched) && are_twins(x, y, rows, reworded))
        // ordered by id: x has the smaller one
        .map(|(x, y)| if y.touched { (x, y) } else { (y, x) })
        .next()
}

/// Whether two devices made `x` and `y` of the same words of a paragraph (`rows`: all its tasks). With
/// the same title and day: also when only one of them found the hour, unless a device has that title
/// twice ("İlaç al" at 9 and at 21), where the hour tells which is which. In other words: on the same
/// day and hour, and only when each of the two devices made one task for it, so there is nothing to
/// choose between.
fn are_twins(x: &Row, y: &Row, rows: &[&Row], reworded: bool) -> bool {
    // One device's extraction never makes a task twice; the tasks of one run have one time of creation.
    if x.device.is_none() || y.device.is_none() || x.device == y.device || x.created_at == y.created_at || x.date != y.date {
        return false;
    }
    let one_each =
        |alike: &dyn Fn(&Row) -> bool| [x, y].iter().all(|r| rows.iter().filter(|o| o.device == r.device && o.date == r.date && alike(o)).count() == 1);
    if reworded {
        return x.time == y.time && is_the_same_task(x.own(), y.own()) && one_each(&|o| o.time == x.time);
    }
    x.own() == y.own() && (one_each(&|o| o.own() == x.own()) || x.time == y.time && one_each(&|o| o.own() == x.own() && o.time == x.time))
}

#[cfg(test)]
mod tests {
    use crate::db::open_databases;
    use crate::sync::cycle::run_once;
    use crate::sync::join::enable;
    use crate::tasks::{delete_task, edit_task, set_done, TaskInput};
    use chrono::{DateTime, FixedOffset, NaiveDate};
    use rusqlite::{params, Connection, OptionalExtension};
    use std::path::Path;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const C: &str = "cccccccccccccccccccccccccccccccc";
    const T0: u64 = 1_766_300_000_000;

    struct Dev {
        _data: tempfile::TempDir,
        id: &'static str,
        conn: Connection,
    }

    /// A device that knows the paragraph and has sync still off.
    fn device(id: &'static str) -> Dev {
        let data = tempfile::tempdir().unwrap();
        let conn = open_databases(data.path()).unwrap().pla;
        conn.execute(
            "INSERT INTO block (block_id, note_path, position, text_hash, text, first_seen_at, last_seen_at) VALUES ('blk', 'n.md', 0, 'h', '', 'x', 'x')",
            [],
        )
        .unwrap();
        Dev { _data: data, id, conn }
    }

    impl Dev {
        /// What this device's own extraction made of the paragraph.
        fn extracted(&self, id: &str, title: &str, date: Option<&str>, time: Option<&str>) {
            let made = format!("run of {}", self.id);
            self.conn
                .execute(
                    "INSERT INTO task (task_id, title, date, time, notify_at, status, origin, block_id, item_signature, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?3 || 'T' || COALESCE(?4, '09:00'), 'open', 'extracted', 'blk', ?5, ?6, ?6)",
                    params![id, title, date, time, crate::pipeline::items::action_signature(title), made],
                )
                .unwrap();
        }
        /// The paragraph was edited here and extracted again.
        fn reads_the_note_again(&self, title: &str, date: &str) {
            let answer = format!(r#"{{"items":[{{"type":"task","title":"{title}","when":{{"date":"{date}"}}}}]}}"#);
            let edited = crate::extraction::parse_extraction(&answer).unwrap();
            let day = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
            crate::pipeline::items::apply_block_items(&self.conn, "blk", day, &edited, &Default::default(), None, now()).unwrap();
        }
        fn sync(&self, vault: &Path, minute: u64) -> Vec<String> {
            run_once(&self.conn, vault, self.id, T0 + minute * 60_000).unwrap().applied.cancelled_reminders
        }
        /// The tasks the user sees, with their status, by id.
        fn shown(&self) -> Vec<(String, String)> {
            let mut st = self.conn.prepare("SELECT task_id, status FROM task WHERE status <> 'cancelled' ORDER BY task_id").unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
        }
        fn open(&self) -> Vec<String> {
            self.shown().into_iter().filter(|(_, s)| s == "open").map(|(id, _)| id).collect()
        }
        fn field(&self, id: &str, field: &str) -> Option<String> {
            self.conn.query_row(&format!("SELECT {field} FROM task WHERE task_id = ?1"), [id], |r| r.get(0)).optional().unwrap().flatten()
        }
    }

    const DAY: Option<&str> = Some("2026-12-25");

    fn now() -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339("2026-12-23T10:00:00+03:00").unwrap()
    }

    /// Two devices with sync on that have not read each other yet, each with its own tasks.
    fn two(a: &[(&str, &str, Option<&str>, Option<&str>)], b: &[(&str, &str, Option<&str>, Option<&str>)]) -> (tempfile::TempDir, Dev, Dev) {
        let pair = (tempfile::tempdir().unwrap(), device(A), device(B));
        for (d, tasks) in [(&pair.1, a), (&pair.2, b)] {
            for (id, title, date, time) in tasks {
                d.extracted(id, title, *date, *time);
            }
            enable(&d.conn).unwrap();
        }
        pair
    }

    /// Both orders of the first round: each time a new pair, what both show in the end.
    fn shown_by_both(a: &[(&str, &str, Option<&str>, Option<&str>)], b: &[(&str, &str, Option<&str>, Option<&str>)]) -> Vec<String> {
        let ends: Vec<Vec<String>> = [false, true]
            .into_iter()
            .flat_map(|b_first| {
                let (vault, x, y) = two(a, b);
                let order = if b_first { [&y, &x] } else { [&x, &y] };
                settle(vault.path(), &order, 0);
                [x.open(), y.open()]
            })
            .collect();
        assert!(ends.iter().all(|e| *e == ends[0]), "the devices or the orders differ: {ends:?}");
        ends[0].clone()
    }

    /// Rounds until everybody has read everybody, `order` first to last.
    fn settle(vault: &Path, order: &[&Dev], from: u64) {
        for round in 0..4 {
            for (i, d) in order.iter().enumerate() {
                d.sync(vault, from + round * 10 + i as u64);
            }
        }
    }

    #[test]
    fn a_device_that_extracted_before_it_joined_leaves_one_task() {
        // User test finding B-05: the third device had its own "Fatura ödemesi" when it turned sync on.
        for c_first in [false, true] {
            let vault = tempfile::tempdir().unwrap();
            let (a, b, c) = (device(A), device(B), device(C));
            a.extracted("t1", "Fatura ödemesi", DAY, None);
            enable(&a.conn).unwrap();
            enable(&b.conn).unwrap();
            settle(vault.path(), &[&a, &b], 0);
            c.extracted("t2", "Faturayı öde", DAY, None);
            enable(&c.conn).unwrap();
            let order = if c_first { [&c, &b, &a] } else { [&a, &b, &c] };
            settle(vault.path(), &order, 100);
            for d in [&a, &b, &c] {
                assert_eq!(d.open(), ["t1"], "device {} (c first: {c_first})", &d.id[..1]);
            }
        }
    }
    #[test]
    fn the_same_title_leaves_one_task_and_one_reminder() {
        let (vault, a, b) = two(&[("t1", "Dişçi", DAY, Some("09:00"))], &[("t2", "Dişçi", DAY, Some("09:00"))]);
        a.sync(vault.path(), 0);
        assert_eq!(b.sync(vault.path(), 1), ["t2"], "B's own reminder for its copy goes");
        assert!(a.sync(vault.path(), 2).iter().all(|id| id == "t2"));
        assert_eq!((a.open(), b.open()), (vec!["t1".into()], vec!["t1".into()]), "both keep the copy with the smaller id");
        assert_eq!(b.field("t2", "status").as_deref(), Some("cancelled"), "linked, not deleted");
        // One found the hour, the other did not: as before, one task.
        assert_eq!(shown_by_both(&[("t1", "Dişçi", DAY, None)], &[("t2", "Dişçi", DAY, Some("15:00"))]), ["t1"]);
    }

    #[test]
    fn different_tasks_of_one_day_stay() {
        assert_eq!(shown_by_both(&[("t1", "Ali'yi ara", DAY, None)], &[("t2", "Ali'ye yaz", DAY, None)]), ["t1", "t2"]);
        assert_eq!(shown_by_both(&[("t1", "Dişçi", DAY, None)], &[("t2", "Dişçi", Some("2026-12-29"), None)]), ["t1", "t2"]);
        assert_eq!(shown_by_both(&[("t1", "Fatura ödemesi", DAY, Some("09:00"))], &[("t2", "Faturayı öde", DAY, Some("18:00"))]), ["t1", "t2"]);
    }

    #[test]
    fn a_device_with_two_tasks_for_the_day_is_not_guessed_about() {
        let one = [("t1", "Fatura ödemesi", DAY, None)];
        assert_eq!(shown_by_both(&one, &[("t2", "Faturayı öde", DAY, None), ("t3", "Faturaları öde", DAY, None)]), ["t1", "t2", "t3"]);
        // The same title is no guess: only the reworded pair is left alone.
        let two = [("t1", "Ali'yi ara", DAY, None), ("t2", "Faturayı öde", DAY, None)];
        assert_eq!(shown_by_both(&two, &[("t3", "Ali'yi ara", DAY, None), ("t4", "Fatura ödemesi", DAY, None)]), ["t1", "t2", "t4"]);
    }

    #[test]
    fn one_title_at_two_hours_stays_two_tasks_on_every_device() {
        let at = |x: &'static str, y: &'static str| [(x, "İlaç al", DAY, Some("09:00")), (y, "İlaç al", DAY, Some("21:00"))];
        assert_eq!(shown_by_both(&at("t1", "t2"), &[]), ["t1", "t2"]);
        assert_eq!(shown_by_both(&at("t1", "t4"), &at("t3", "t2")), ["t1", "t2"], "the hour tells which is which");
    }

    #[test]
    fn a_reminder_only_the_copy_has_is_kept() {
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        a.conn.execute("UPDATE task SET notify_at = NULL", []).unwrap();
        settle(vault.path(), &[&a, &b], 0);
        for d in [&a, &b] {
            assert_eq!(d.open(), ["t1"]);
            assert_eq!(d.field("t1", "notify_at").as_deref(), Some("2026-12-25T09:00"));
        }
    }

    #[test]
    fn the_copy_the_user_finished_or_edited_stays() {
        // Finished on the phone before sync was on: it does not come back as open.
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        set_done(&b.conn, "t2", true, now()).unwrap();
        settle(vault.path(), &[&a, &b], 0);
        for d in [&a, &b] {
            assert_eq!(d.shown(), [("t2".to_owned(), "done".to_owned())]);
        }
        // Edited on both: both are the user's.
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        for (d, id) in [(&a, "t1"), (&b, "t2")] {
            let input = TaskInput { title: format!("Benim {id}"), date: DAY.map(str::to_owned), ..Default::default() };
            edit_task(&d.conn, id, &input, now()).unwrap();
        }
        settle(vault.path(), &[&b, &a], 0);
        assert_eq!((a.open().len(), b.open().len()), (2, 2));
    }

    #[test]
    fn a_change_made_while_another_device_linked_the_copy_is_not_lost() {
        type Change = fn(&Dev);
        let done: Change = |d| set_done(&d.conn, "t2", true, now()).unwrap();
        let edited: Change = |d| {
            let input = TaskInput { title: "Elektrik faturası, 500 TL".into(), date: DAY.map(str::to_owned), ..Default::default() };
            edit_task(&d.conn, "t2", &input, now()).unwrap();
        };
        // B's clock is behind or ahead of A's: its change is older or newer than A's link.
        for (change, status) in [(done, "done"), (edited, "open")] {
            for b_at in [1, 9] {
                let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
                b.sync(vault.path(), 0); // B publishes t2 and goes offline
                a.sync(vault.path(), 5);
                a.sync(vault.path(), 6);
                assert_eq!(a.open(), ["t1"]);
                change(&b);
                settle(vault.path(), &[&b, &a], b_at);
                for d in [&a, &b] {
                    assert_eq!(d.shown(), [("t2".to_owned(), status.to_owned())], "device {}, B at {b_at}", &d.id[..1]);
                }
            }
        }
    }

    #[test]
    fn copies_linked_to_each_other_do_not_both_vanish() {
        // As two devices leave them that knew different things about which copy was the user's.
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        settle(vault.path(), &[&a, &b], 0);
        a.conn.execute("UPDATE task SET status = 'cancelled', item_signature = 'twin|t2|2026-12-25||' || item_signature WHERE task_id = 't1'", []).unwrap();
        settle(vault.path(), &[&a, &b], 100);
        assert_eq!((a.open(), b.open()), (vec!["t1".into()], vec!["t1".into()]));
        assert_eq!(a.field("t1", "item_signature").as_deref(), Some("action:fatura ödemesi"));
    }

    #[test]
    fn deleting_the_task_deletes_its_copies_everywhere() {
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        let c = device(C);
        c.extracted("t3", "Fatura öde", DAY, None);
        enable(&c.conn).unwrap();
        settle(vault.path(), &[&a, &b, &c], 0);
        assert_eq!(c.open(), ["t1"]);
        delete_task(&b.conn, "t1", now()).unwrap();
        settle(vault.path(), &[&a, &b, &c], 100);
        for d in [&a, &b, &c] {
            let left: i64 = d.conn.query_row("SELECT count(*) FROM task", [], |r| r.get(0)).unwrap();
            let rejected: i64 = d.conn.query_row("SELECT count(*) FROM rejection", [], |r| r.get(0)).unwrap();
            assert_eq!((left, rejected), (0, 3), "device {}: no wording comes back", &d.id[..1]);
        }
    }

    #[test]
    fn deleting_one_of_two_shown_copies_keeps_the_other() {
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        b.sync(vault.path(), 0);
        a.sync(vault.path(), 1);
        // An older PLA on B shows both; the user deletes one there while A links them.
        let read = crate::sync::log::read_new(&b.conn, vault.path(), B).unwrap();
        let mut clock = crate::sync::log::load_clock(&b.conn, B).unwrap();
        crate::sync::apply::apply(&b.conn, &mut clock, &read.entries, T0).unwrap();
        assert_eq!((a.open(), b.open()), (vec!["t1".into()], vec!["t1".into(), "t2".into()]));
        delete_task(&b.conn, "t1", now()).unwrap();
        settle(vault.path(), &[&b, &a], 3);
        assert_eq!((a.open(), b.open()), (vec!["t2".into()], vec!["t2".into()]));
    }

    #[test]
    fn an_edited_note_updates_the_copy_that_stayed() {
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        settle(vault.path(), &[&a, &b], 0);
        b.reads_the_note_again("Faturayı öde", "2026-12-28");
        settle(vault.path(), &[&a, &b], 100);
        for d in [&a, &b] {
            assert_eq!(d.open(), ["t1"]);
            assert_eq!(d.field("t1", "date").as_deref(), Some("2026-12-28"));
        }
    }

    #[test]
    fn a_note_edited_while_its_task_was_linked_keeps_the_new_day() {
        // The same title leaves the signature alone, another one writes it, before or after the link does.
        for (b_at, title) in [(1, "Faturayı öde"), (9, "Faturayı öde"), (1, "Faturaları öde"), (9, "Faturaları öde")] {
            let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
            b.sync(vault.path(), 0);
            a.sync(vault.path(), 5);
            a.sync(vault.path(), 6);
            b.reads_the_note_again(title, "2026-12-28");
            settle(vault.path(), &[&b, &a], b_at);
            for d in [&a, &b] {
                assert!(d.open().contains(&"t2".to_owned()), "device {}, B at {b_at}, {title}", &d.id[..1]);
                assert_eq!(d.field("t2", "date").as_deref(), Some("2026-12-28"));
            }
        }
    }

    #[test]
    fn nothing_more_is_written_once_all_is_linked() {
        let (vault, a, b) = two(&[("t1", "Fatura ödemesi", DAY, None)], &[("t2", "Faturayı öde", DAY, None)]);
        settle(vault.path(), &[&a, &b], 0);
        for minute in 50..54 {
            for d in [&a, &b] {
                let report = run_once(&d.conn, vault.path(), d.id, T0 + minute * 60_000).unwrap();
                assert_eq!((report.written, report.changed_data()), (0, false));
            }
        }
    }
}
