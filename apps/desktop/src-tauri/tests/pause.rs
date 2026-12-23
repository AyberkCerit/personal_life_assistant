//! FR-SCH-014, user test O4: the user's pause of background AI lasts over a restart. A start without
//! the window (`session::open_if_needed`) goes through the same `start_session` as one with it.
//!
//! Its own test binary, since it sets `APPDATA` for the whole process, as Android's `setup` does.

use std::path::Path;

use chrono::{Local, NaiveDate};
use pla_core::settings::{load_settings, save_settings, AppSettings, Theme};
use pla_desktop_lib::session::{self, Session, SessionPaths};

/// Starts PLA on `vault`, asks the session, and quits.
fn start<T>(app_root: &Path, vault: &Path, ask: impl FnOnce(&Session) -> T) -> T {
    let paths = SessionPaths { app_root: app_root.to_path_buf(), vault: vault.to_path_buf() };
    session::open_if_needed(&paths, Local::now().fixed_offset()).unwrap();
    let running = session::shared().lock().unwrap().take().unwrap();
    ask(&running)
}

/// Whether background AI is paused, once the worker has said its first word.
fn paused(s: &Session) -> bool {
    let memory = s.memory_pause.load(std::sync::atomic::Ordering::SeqCst);
    let worker = s.status.lock().unwrap().paused;
    assert_eq!(memory, worker, "the worker and the search index agree");
    worker
}

fn wait(s: &Session, expected: bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while s.status.lock().unwrap().paused != expected {
        assert!(std::time::Instant::now() < until, "the worker never said paused = {expected}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn the_users_pause_lasts_over_a_restart_and_an_offers_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let app_data = dir.path().join("app-data");
    std::env::set_var("APPDATA", &app_data);
    std::env::set_var("LOCALAPPDATA", &app_data);
    // no test shows a notification on the desktop of whoever runs it
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus");
    let app_root = pla_core::vault::default_app_root().unwrap();
    let vault = dir.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();

    // a settings file from before
    std::fs::create_dir_all(&app_root).unwrap();
    std::fs::write(app_root.join("settings.json"), r#"{"theme":"dark","setup_complete":true}"#).unwrap();
    assert!(!start(&app_root, &vault, paused));

    let settings = AppSettings { theme: Theme::Dark, setup_complete: true, ..Default::default() };
    save_settings(&app_root, &AppSettings { ai_paused: true, ..settings.clone() }).unwrap();
    assert!(start(&app_root, &vault, paused), "paused, and PLA started again");
    assert!(start(&app_root, &vault, paused), "and again");
    save_settings(&app_root, &settings).unwrap();
    assert!(!start(&app_root, &vault, paused), "resumed");

    // a vault from another computer: its backup is offered, and background AI waits for the answer
    let copied = dir.path().join("copied");
    let old = pla_core::db::open_databases(&dir.path().join("old computer")).unwrap().pla;
    pla_core::jobs::backup(&old, &copied, NaiveDate::from_ymd_opt(2026, 10, 5).unwrap(), None).unwrap();
    start(&app_root, &copied, |s| {
        assert!(s.restore_offer.lock().unwrap().is_some() && paused(s));
        session::pause(s, false); // the tray's check, taken away while the question is open
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(paused(s), "nothing is read into data about to be replaced");
        *s.restore_offer.lock().unwrap() = None; // as `keep_empty` does
        pla_core::recovery::answered(&s.data_dir);
        session::pause(s, false);
        wait(s, false);
    });
    assert_eq!(load_settings(&app_root).unwrap().settings, settings, "the offer's pause is not the user's");
    assert!(!start(&app_root, &copied, paused));
}
