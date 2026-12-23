//! The phone's "Today" home screen widget (mobile M6 Task 6.3, MOB-WDG-001, -002): which tasks it
//! shows and what a tap on a check does. Plain functions on a `pla.db` connection, compiled and
//! tested on every platform; `headless.rs` has the gates Android's `TodayWidget` calls, without the
//! web view and without a model.

use chrono::{DateTime, Days, FixedOffset};
use pla_core::pipeline::write_tx;
use pla_core::tasks::{self, TaskList};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::errors::ue;
use crate::task_cmds::task_code;

/// The most rows the widget draws; a smaller one asks for fewer.
pub const WIDGET_ROWS_MAX: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WidgetTask {
    pub task_id: String,
    pub title: String,
    pub time: Option<String>,
    /// Open since before today.
    pub overdue: bool,
    pub done: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WidgetToday {
    /// The user chose notes only on this device (MOB-VLT-006): no tasks here, which is not an empty day.
    pub notes_only: bool,
    /// Today's and overdue open tasks, shown or not.
    pub open: usize,
    /// How many of them did not fit.
    pub more: usize,
    pub tasks: Vec<WidgetTask>,
}

/// What the widget shows in `rows` rows (1 to `WIDGET_ROWS_MAX`): the open tasks in the app's order.
/// Once something was done today the last row is kept for the task done last, so a second tap
/// reopens it, and rows left free show those done before it; a single row is an open task's as long
/// as there is one. Today's routine tasks are made first: the app may not have been opened today.
/// `WidgetPlan.fit` (Kotlin) cuts an answer to fewer rows by the same rule: change both together.
pub fn today(conn: &mut Connection, now: DateTime<FixedOffset>, rows: usize) -> Result<WidgetToday, String> {
    let rows = rows.clamp(1, WIDGET_ROWS_MAX);
    let date = now.date_naive();
    let tx = write_tx(conn).map_err(ue)?;
    pla_core::routines::roll(&tx, date, now).map_err(ue)?;
    tx.commit().map_err(ue)?;

    let open = tasks::list_tasks(conn, TaskList::Today, date).map_err(task_code)?;
    let done = done_today(conn, now).map_err(ue)?;
    let kept_for_done = usize::from(rows > 1 && !done.is_empty());
    let shown = open.len().min(rows - kept_for_done);
    let (count, today) = (open.len(), date.to_string());
    let mut tasks: Vec<WidgetTask> = open
        .into_iter()
        .take(shown)
        .map(|t| WidgetTask { overdue: t.date.is_some_and(|d| d < today), task_id: t.task_id, title: t.title, time: t.time, done: false })
        .collect();
    let earlier = done.len().saturating_sub(rows - shown);
    tasks.extend(done.into_iter().skip(earlier));
    Ok(WidgetToday { notes_only: false, open: count, more: count - shown, tasks })
}

/// The tasks completed on `now`'s local day, the last one at the end.
fn done_today(conn: &Connection, now: DateTime<FixedOffset>) -> rusqlite::Result<Vec<WidgetTask>> {
    // `completed_at` may carry another device's offset: the text only narrows the search
    let from = (now.date_naive() - Days::new(1)).to_string();
    let mut done: Vec<(DateTime<FixedOffset>, WidgetTask)> = conn
        .prepare("SELECT completed_at, task_id, title, time FROM task WHERE status = 'done' AND completed_at >= ?1")?
        .query_map([from], |r| Ok((r.get::<_, String>(0)?, WidgetTask { task_id: r.get(1)?, title: r.get(2)?, time: r.get(3)?, overdue: false, done: true })))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|(at, task)| Some((DateTime::parse_from_rfc3339(&at).ok()?, task)))
        .filter(|(at, _)| at.with_timezone(now.offset()).date_naive() == now.date_naive())
        .collect();
    done.sort_by_key(|(at, _)| *at);
    Ok(done.into_iter().map(|(_, task)| task).collect())
}

/// A tap on a task's check. The widget says which state it wants instead of asking for the other
/// one, so a second tap before it was drawn again changes nothing: not even when the task was done,
/// which a widget left from yesterday would move to today.
pub fn set_task(conn: &mut Connection, task_id: &str, done: bool, now: DateTime<FixedOffset>) -> Result<(), String> {
    let tx = write_tx(conn).map_err(ue)?;
    let status: Option<String> = tx.query_row("SELECT status FROM task WHERE task_id = ?1", [task_id], |r| r.get(0)).optional().map_err(ue)?;
    if status.as_deref() == Some(if done { "done" } else { "open" }) {
        return Ok(());
    }
    tasks::set_done(&tx, task_id, done, now).map_err(task_code)?;
    tx.commit().map_err(ue)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pla_core::db::open_databases;
    use pla_core::extraction::Weekday;
    use pla_core::routines::RoutineDay;
    use pla_core::tasks::{add_task, TaskInput};
    use rusqlite::params;

    /// Wednesday morning.
    const NOW: &str = "2026-12-09T10:00:00+03:00";

    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn setup() -> (tempfile::TempDir, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(tmp.path()).unwrap().pla;
        (tmp, conn)
    }

    fn task(conn: &Connection, title: &str, date: &str, time: Option<&str>) -> String {
        let input = TaskInput { title: title.into(), date: Some(date.into()), time: time.map(Into::into), ..Default::default() };
        add_task(conn, &input, at("2026-12-08T08:00:00+03:00")).unwrap()
    }

    /// Today's tasks `T1`…`Tn`, an hour apart.
    fn tasks_of_today(conn: &Connection, n: usize) -> Vec<String> {
        (1..=n).map(|i| task(conn, &format!("T{i}"), "2026-12-09", Some(&format!("{:02}:00", 10 + i)))).collect()
    }

    fn titles(w: &WidgetToday) -> Vec<&str> {
        w.tasks.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn overdue_and_todays_open_tasks_come_first() {
        let (_t, mut conn) = setup();
        task(&conn, "Saatsiz", "2026-12-09", None);
        task(&conn, "Sabah", "2026-12-09", Some("09:00"));
        task(&conn, "Dün", "2026-12-08", None);
        task(&conn, "Yarın", "2026-12-10", None);
        let w = today(&mut conn, at(NOW), 5).unwrap();
        assert_eq!(titles(&w), vec!["Dün", "Sabah", "Saatsiz"]);
        assert_eq!(w.tasks.iter().map(|t| t.overdue).collect::<Vec<_>>(), vec![true, false, false]);
        assert_eq!(w.tasks[1].time.as_deref(), Some("09:00"));
        assert_eq!((w.open, w.more, w.notes_only), (3, 0, false));
    }

    #[test]
    fn only_five_rows_and_the_rest_counted() {
        let (_t, mut conn) = setup();
        tasks_of_today(&conn, 8);
        for asked in [5, 50] {
            let w = today(&mut conn, at(NOW), asked).unwrap();
            assert_eq!(titles(&w), vec!["T1", "T2", "T3", "T4", "T5"]);
            assert_eq!((w.open, w.more), (8, 3));
        }
        assert_eq!(titles(&today(&mut conn, at(NOW), 0).unwrap()), vec!["T1"], "at least one row");
    }

    #[test]
    fn the_last_done_task_keeps_a_row_when_many_are_open() {
        let (_t, mut conn) = setup();
        let ids = tasks_of_today(&conn, 8);
        set_task(&mut conn, &ids[0], true, at(NOW)).unwrap();
        let w = today(&mut conn, at(NOW), 5).unwrap();
        assert_eq!(titles(&w), vec!["T2", "T3", "T4", "T5", "T1"]);
        assert_eq!(w.tasks.iter().map(|t| t.done).collect::<Vec<_>>(), vec![false, false, false, false, true]);
        assert_eq!((w.open, w.more), (7, 3));
    }

    #[test]
    fn free_rows_go_to_tasks_done_earlier_today() {
        let (_t, mut conn) = setup();
        let ids = tasks_of_today(&conn, 5);
        for (i, id) in ids[..4].iter().enumerate() {
            set_task(&mut conn, id, true, at(&format!("2026-12-09T10:0{i}:00+03:00"))).unwrap();
        }
        let w = today(&mut conn, at(NOW), 4).unwrap();
        assert_eq!(titles(&w), vec!["T5", "T2", "T3", "T4"], "the last one done stays in the last row");
        assert_eq!((w.open, w.more), (1, 0));
    }

    #[test]
    fn the_only_row_is_for_an_open_task_while_there_is_one() {
        let (_t, mut conn) = setup();
        let ids = tasks_of_today(&conn, 2);
        set_task(&mut conn, &ids[0], true, at(NOW)).unwrap();
        assert_eq!(titles(&today(&mut conn, at(NOW), 1).unwrap()), vec!["T2"]);
        set_task(&mut conn, &ids[1], true, at("2026-12-09T10:05:00+03:00")).unwrap();
        let w = today(&mut conn, at("2026-12-09T10:06:00+03:00"), 1).unwrap();
        assert_eq!((titles(&w), w.tasks[0].done, w.open), (vec!["T2"], true, 0));
    }

    #[test]
    fn yesterdays_done_task_is_not_there() {
        let (_t, mut conn) = setup();
        let id = task(&conn, "Dün biten", "2026-12-08", None);
        set_task(&mut conn, &id, true, at("2026-12-08T23:59:00+03:00")).unwrap();
        assert_eq!(today(&mut conn, at("2026-12-09T00:05:00+03:00"), 5).unwrap(), WidgetToday::default());
        // done on a device in another zone: 22:30 UTC on the 8th is already the 9th here
        let elsewhere = task(&conn, "Başka dilimde biten", "2026-12-08", None);
        set_task(&mut conn, &elsewhere, true, at("2026-12-08T22:30:00+00:00")).unwrap();
        assert_eq!(titles(&today(&mut conn, at(NOW), 5).unwrap()), vec!["Başka dilimde biten"]);
    }

    #[test]
    fn the_widget_sends_the_state_it_wants_not_a_flip() {
        // Review Focus 1: two quick taps, the second before the widget was drawn again
        let (_t, mut conn) = setup();
        let id = task(&conn, "İlaç", "2026-12-09", None);
        let state = |conn: &Connection| -> (String, Option<String>) {
            conn.query_row("SELECT status, completed_at FROM task WHERE task_id = ?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        };
        set_task(&mut conn, &id, true, at(NOW)).unwrap();
        // the next day, from a widget not drawn since: the completion keeps its day
        set_task(&mut conn, &id, true, at("2026-12-10T00:02:00+03:00")).unwrap();
        assert_eq!(state(&conn), ("done".to_owned(), Some(NOW.to_owned())));
        set_task(&mut conn, &id, false, at(NOW)).unwrap();
        assert_eq!(state(&conn), ("open".to_owned(), None));
        assert!(set_task(&mut conn, "gone", true, at(NOW)).is_err(), "a task deleted meanwhile is an error, not a crash");
    }

    #[test]
    fn a_routine_of_today_is_there_before_the_app_was_opened() {
        let (_t, mut conn) = setup();
        let days = serde_json::to_string(&[RoutineDay { day: Weekday::Wed, time: Some("19:00".into()) }]).unwrap();
        conn.execute(
            "INSERT INTO routine (routine_id, title, days_json, origin, created_at, updated_at) VALUES ('r1', 'Spor', ?1, 'extracted', ?2, ?2)",
            params![days, "2026-12-01T08:00:00+03:00"],
        )
        .unwrap();
        let w = today(&mut conn, at("2026-12-09T00:05:00+03:00"), 5).unwrap();
        assert_eq!((titles(&w), w.tasks[0].time.as_deref()), (vec!["Spor"], Some("19:00")));
    }
}
