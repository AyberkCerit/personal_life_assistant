//! MOB-PLT-007, -008 (mobile plan Task 2.14): the phone's entry points at the same moment (the
//! alarm's receiver, a Done from the notification, a background worker, the rearm after a change)
//! share one session: no task is made twice, no reminder is shown twice, and no model starts.
//!
//! Its own test binary, since it sets `APPDATA` for the whole process, as Android's `setup` does.

use std::path::Path;
use std::sync::{Arc, Barrier};

use chrono::{DateTime, FixedOffset, TimeDelta};
use pla_desktop_lib::headless::{gate_next_alarms, gate_reminder_action, gate_run_pending_jobs, gate_take_due, ReminderAction};
use pla_desktop_lib::session;
use pla_desktop_lib::worker::ModelState;

fn at(s: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(s).unwrap()
}

/// A synthetic vault and PLA's own folder, as the phone has them after the first start.
fn phone(dir: &Path) {
    let app_data = dir.join("app-data");
    std::env::set_var("APPDATA", &app_data);
    std::env::set_var("LOCALAPPDATA", &app_data);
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
    // Wednesday 2030-01-02, far from the real clock the session's own scheduler ticks on
    let morning = at("2030-01-02T08:00:00+03:00");
    gate_next_alarms(TimeDelta::hours(48), morning).unwrap(); // the first gate opens the session
    let ids: Vec<String> = {
        let guard = session::shared().lock().unwrap();
        let s = guard.as_ref().expect("the gate opened the session");
        let db = s.db.lock().unwrap();
        let days = serde_json::to_string(&[pla_core::routines::RoutineDay { day: pla_core::extraction::Weekday::Wed, time: Some("09:00".into()) }]).unwrap();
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
                    date: Some("2030-01-02".into()),
                    time: Some("09:00".into()),
                    remind: Some(true),
                    ..Default::default()
                };
                pla_core::tasks::add_task(&db, &input, morning).unwrap()
            })
            .collect()
    };

    // the day-change alarm, a boot rearm, the reminder alarm twice, a Done, a worker: all at once
    let nine = at("2030-01-02T09:00:10+03:00");
    let barrier = Arc::new(Barrier::new(8));
    let mut threads = Vec::new();
    for i in 0..8 {
        let (barrier, done_id) = (Arc::clone(&barrier), ids[2].clone());
        threads.push(std::thread::spawn(move || -> Vec<String> {
            barrier.wait();
            match i % 4 {
                0 => {
                    gate_next_alarms(TimeDelta::hours(48), morning).unwrap();
                    Vec::new()
                }
                1 => gate_take_due(nine).unwrap().reminders.into_iter().map(|r| r.task_id).collect(),
                2 => {
                    gate_run_pending_jobs(nine).unwrap();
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

    let guard = session::shared().lock().unwrap();
    let s = guard.as_ref().unwrap();
    let db = s.db.lock().unwrap();
    let routine_tasks: i64 = db.query_row("SELECT COUNT(*) FROM task WHERE routine_id = 'r1' AND date = '2030-01-02'", [], |r| r.get(0)).unwrap();
    assert_eq!(routine_tasks, 1, "the day's routine task is made once");
    for id in ids
        .iter()
        .take(2)
        .cloned()
        .chain(std::iter::once(db.query_row("SELECT task_id FROM task WHERE routine_id = 'r1' AND date = '2030-01-02'", [], |r| r.get(0)).unwrap()))
    {
        assert_eq!(shown.iter().filter(|s| **s == id).count(), 1, "{id} shown once: {shown:?}");
    }
    assert!(shown.iter().filter(|s| **s == ids[2]).count() <= 1, "the one marked done is shown at most once");
    let done: String = db.query_row("SELECT status FROM task WHERE task_id = ?1", [&ids[2]], |r| r.get(0)).unwrap();
    assert_eq!(done, "done");
    assert_ne!(s.status.lock().unwrap().model, ModelState::Running, "no model in the background (İK-19)");
}
