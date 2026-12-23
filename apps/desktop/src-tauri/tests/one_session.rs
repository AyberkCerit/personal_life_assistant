//! MOB-PLT-007, -008 (mobile plan Task 2.14): the phone's entry points at the same moment (the
//! alarm's receiver, a Done from the notification, a background worker, the rearm after a change,
//! the Today widget drawn and tapped)
//! share one session: no task is made twice, no reminder is shown twice, and no model starts.
//!
//! Its own test binary, since it sets `APPDATA` for the whole process, as Android's `setup` does.

use std::path::Path;
use std::sync::{Arc, Barrier};

use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDate, TimeDelta, TimeZone};
use pla_desktop_lib::headless::{
    gate_next_alarms, gate_reminder_action, gate_run_pending_jobs, gate_take_due, gate_widget_set_task, gate_widget_today, ReminderAction,
};
use pla_desktop_lib::session;
use pla_desktop_lib::worker::ModelState;

/// `day` at `hh:mm:ss` on this machine's clock.
fn at(day: NaiveDate, hh: u32, mm: u32, ss: u32) -> DateTime<FixedOffset> {
    Local.from_local_datetime(&day.and_hms_opt(hh, mm, ss).unwrap()).earliest().unwrap().fixed_offset()
}

/// A synthetic vault and PLA's own folder, as the phone has them after the first start.
fn phone(dir: &Path) {
    let app_data = dir.join("app-data");
    std::env::set_var("APPDATA", &app_data);
    std::env::set_var("LOCALAPPDATA", &app_data);
    // no test shows a notification on the desktop of whoever runs it
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let app_root = pla_core::vault::default_app_root().unwrap();
    let settings = pla_core::settings::AppSettings { vault_path: Some(vault), ..Default::default() };
    pla_core::settings::save_settings(&app_root, &settings).unwrap();
}

#[test]
fn concurrent_entry_points_share_one_session() {
    let dir = tempfile::tempdir().unwrap();
    phone(dir.path());
    // Tomorrow, on the real clock the session's own scheduler ticks on. Its first tick rolls the
    // routines for today and may land at any point of the test (a busy database moves it to the
    // next tick): an occurrence it does not expect, such as one years ahead, it deletes, and one in
    // the past it cancels. Tomorrow is the occurrence it expects next, and 09:00 tomorrow is not
    // due for it yet, so it neither removes the task nor shows its reminder.
    let day = Local::now().date_naive() + TimeDelta::days(1);
    let date = day.format("%Y-%m-%d").to_string();
    let morning = at(day, 8, 0, 0);
    gate_next_alarms(TimeDelta::hours(48), morning).unwrap(); // the first gate opens the session
    let ids: Vec<String> = {
        let guard = session::shared().lock().unwrap();
        let s = guard.as_ref().expect("the gate opened the session");
        let db = s.db.lock().unwrap();
        let days = format!(r#"[{{"day":"{}","time":"09:00"}}]"#, day.weekday().to_string().to_lowercase());
        db.execute(
            "INSERT INTO routine (routine_id, title, days_json, origin, created_at, updated_at) VALUES ('r1', 'Spor', ?1, 'extracted', ?2, ?2)",
            rusqlite::params![days, morning.to_rfc3339()],
        )
        .unwrap();
        ["İlaç", "Su", "Fatura"]
            .iter()
            .map(|title| {
                let input = pla_core::tasks::TaskInput {
                    title: (*title).into(),
                    date: Some(date.clone()),
                    time: Some("09:00".into()),
                    remind: Some(true),
                    ..Default::default()
                };
                pla_core::tasks::add_task(&db, &input, morning).unwrap()
            })
            .collect()
    };

    // the day-change alarm, a boot rearm, the reminder alarm twice, a Done, a worker, the widget
    // drawn and the same Done from it: all at once
    let nine = at(day, 9, 0, 10);
    let barrier = Arc::new(Barrier::new(12));
    let mut threads = Vec::new();
    for i in 0..12 {
        let (barrier, done_id) = (Arc::clone(&barrier), ids[2].clone());
        threads.push(std::thread::spawn(move || -> Vec<String> {
            barrier.wait();
            match i % 6 {
                0 => {
                    gate_next_alarms(TimeDelta::hours(48), morning).unwrap();
                    Vec::new()
                }
                1 => gate_take_due(nine).unwrap().reminders.into_iter().map(|r| r.task_id).collect(),
                2 => {
                    gate_run_pending_jobs(nine).unwrap();
                    Vec::new()
                }
                3 => {
                    gate_widget_today(5, nine).unwrap();
                    Vec::new()
                }
                4 => {
                    gate_widget_set_task(&done_id, true, nine).unwrap();
                    Vec::new()
                }
                _ => {
                    // Done may come before or after the alarm marked it shown: either is fine
                    let _ = gate_reminder_action(&done_id, ReminderAction::Done, nine);
                    Vec::new()
                }
            }
        }));
    }
    let mut shown: Vec<String> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
    // the next alarm: whatever the burst left (a routine task rolled after both rang) comes now
    shown.extend(gate_take_due(nine).unwrap().reminders.into_iter().map(|r| r.task_id));
    let widget = gate_widget_today(5, nine).unwrap().today;
    let mut open: Vec<&str> = widget.tasks.iter().filter(|t| !t.done).map(|t| t.title.as_str()).collect();
    open.sort_unstable();
    assert_eq!(open, vec!["Spor", "Su", "İlaç"], "each open task once on the widget");
    assert_eq!(widget.tasks.last().map(|t| (t.task_id.as_str(), t.done)), Some((ids[2].as_str(), true)));

    let guard = session::shared().lock().unwrap();
    let s = guard.as_ref().unwrap();
    let db = s.db.lock().unwrap();
    let routine_tasks: i64 = db.query_row("SELECT COUNT(*) FROM task WHERE routine_id = 'r1' AND date = ?1", [&date], |r| r.get(0)).unwrap();
    assert_eq!(routine_tasks, 1, "the day's routine task is made once");
    for id in ids
        .iter()
        .take(2)
        .cloned()
        .chain(std::iter::once(db.query_row("SELECT task_id FROM task WHERE routine_id = 'r1' AND date = ?1", [&date], |r| r.get(0)).unwrap()))
    {
        assert_eq!(shown.iter().filter(|s| **s == id).count(), 1, "{id} shown once: {shown:?}");
    }
    assert!(shown.iter().filter(|s| **s == ids[2]).count() <= 1, "the one marked done is shown at most once");
    let done: String = db.query_row("SELECT status FROM task WHERE task_id = ?1", [&ids[2]], |r| r.get(0)).unwrap();
    assert_eq!(done, "done");
    assert_ne!(s.status.lock().unwrap().model, ModelState::Running, "no model in the background (İK-19)");
}
