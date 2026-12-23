//! What the Today widget's gate answers (mobile M6 Task 6.3): the shape `TodayWidget.kt` reads, and
//! notes only (MOB-VLT-006).
//!
//! Its own test binary, since it sets `APPDATA` for the whole process, as Android's `setup` does.

use chrono::Local;
use pla_core::settings::{save_settings, AppSettings};
use pla_core::tasks::{add_task, TaskInput};
use pla_desktop_lib::headless::gate_widget_today;
use pla_desktop_lib::session;
use serde_json::json;

#[test]
fn the_widget_gets_its_tasks_and_texts_and_none_in_notes_only() {
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("APPDATA", dir.path().join("app-data"));
    std::env::set_var("LOCALAPPDATA", dir.path().join("app-data"));
    // no test shows a notification on the desktop of whoever runs it
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
    let vault = dir.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let app_root = pla_core::vault::default_app_root().unwrap();
    let mut settings = AppSettings { vault_path: Some(vault), language: Some("tr".into()), ..Default::default() };
    save_settings(&app_root, &settings).unwrap();
    let texts = json!({
        "title": "Bugün",
        "empty": "Bugün için görev yok.",
        "notes_only": "Bu cihazda yalnız notlar açık.",
        "more": "+{n} daha",
        "todo": "Yapılacak",
        "overdue": "Gecikmiş",
        "done": "Tamamlandı",
    });

    let now = Local::now().fixed_offset();
    let empty = serde_json::to_value(gate_widget_today(5, now).unwrap()).unwrap(); // opens the session
    assert_eq!(empty, json!({ "today": { "notes_only": false, "open": 0, "more": 0, "tasks": [] }, "texts": texts }));

    let add = |title: &str, time: Option<&str>| {
        let guard = session::shared().lock().unwrap();
        let db = guard.as_ref().unwrap().db.lock().unwrap();
        let input = TaskInput { title: title.into(), date: Some(now.date_naive().to_string()), time: time.map(Into::into), ..Default::default() };
        add_task(&db, &input, now).unwrap()
    };
    let first = add("İlaç", Some("09:00"));
    add("Su", None);
    let one = serde_json::to_value(gate_widget_today(1, now).unwrap()).unwrap();
    assert_eq!(
        one["today"],
        json!({
            "notes_only": false, "open": 2, "more": 1,
            "tasks": [{ "task_id": first, "title": "İlaç", "time": "09:00", "overdue": false, "done": false }],
        })
    );

    settings.notes_only = true;
    save_settings(&app_root, &settings).unwrap();
    let notes_only = serde_json::to_value(gate_widget_today(5, now).unwrap()).unwrap();
    assert_eq!(notes_only, json!({ "today": { "notes_only": true, "open": 0, "more": 0, "tasks": [] }, "texts": texts }), "not an empty day");
}
