//! One session per process, shared by every entry point (mobile spec §5.2, MOB-PLT-007, -009).
//!
//! On Android the activity, the alarm receivers and the workers run in one Linux process; two
//! sessions there would mean two `pla.db` writers, two schedulers (a reminder shown twice) and two
//! model servers. So the session lives here, not in Tauri's managed state: the Tauri commands
//! reach it through `AppState.session` (the same `Mutex`), the background components through
//! `open_if_needed`, and whichever comes first opens it. Nothing in it needs the window: events go
//! through `emit`, which says nothing until a window attached (`attach_ui`). On the desktop there is
//! one process and the window always attaches first, so it behaves as before.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{DateTime, FixedOffset};
use tauri::{AppHandle, Emitter};

pub use crate::commands::Session;
use crate::watcher::SelfWrites;

static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static SELF_WRITES: OnceLock<Arc<SelfWrites>> = OnceLock::new();
static UI: OnceLock<AppHandle> = OnceLock::new();
/// Set while the window has the session closed on purpose (a restore, a vault switch).
static HELD_CLOSED: AtomicBool = AtomicBool::new(false);

/// The process's one session; `None` while no vault is open.
pub fn shared() -> &'static Mutex<Option<Session>> {
    &SESSION
}

/// PLA's own saves, which the watcher must not take for outside edits: one record for the whole
/// process, so a save from the window is known to a watcher a background component started.
pub fn self_writes() -> Arc<SelfWrites> {
    Arc::clone(SELF_WRITES.get_or_init(|| Arc::new(SelfWrites::new())))
}

/// The window came up: from now on the session's events reach the page.
pub fn attach_ui(app: &AppHandle) {
    let _ = UI.set(app.clone());
}

/// The window's handle, once it attached; background components start without one.
pub fn ui() -> Option<&'static AppHandle> {
    UI.get()
}

/// Sends `event` to the page, or nowhere while no window has attached.
pub fn emit<S: serde::Serialize + Clone>(event: &str, payload: S) {
    if let Some(app) = ui() {
        let _ = app.emit(event, payload);
    }
}

/// Opens `slot` with `open` unless it is already open, and says whether this call opened it.
/// `open` runs under the lock: a second entry point waits and then finds the session open, so the
/// recovery checks in `open` (`recovery::before_open`) run once per opening and never while a
/// connection to `pla.db` is open (MOB-PLT-009).
pub fn open_in<S>(slot: &Mutex<Option<S>>, open: impl FnOnce() -> Result<S, String>) -> Result<bool, String> {
    let mut guard = slot.lock().expect("session lock");
    if guard.is_some() {
        return Ok(false);
    }
    *guard = Some(open()?);
    Ok(true)
}

/// Keeps background components from opening a session while the window has it closed on purpose:
/// a restore swaps `pla.db` (MOB-PLT-009), a vault switch opens another vault. Open again on drop.
pub struct HeldClosed(());

impl Drop for HeldClosed {
    fn drop(&mut self) {
        HELD_CLOSED.store(false, Ordering::SeqCst);
    }
}

/// Take the session out only after this: an entry point that finds the slot empty then waits for
/// the next one instead of opening `pla.db` in the gap.
pub fn hold_closed() -> HeldClosed {
    HELD_CLOSED.store(true, Ordering::SeqCst);
    HeldClosed(())
}

/// Where a background component finds the user's data without the window (Android: the app's
/// `SharedPreferences`, mobile plan Task 2.12).
pub struct SessionPaths {
    /// PLA's own folder (settings, databases): what `APPDATA` names once the window is up.
    pub app_root: PathBuf,
    pub vault: PathBuf,
}

/// The session for a background component: the open one, or one opened here on `paths.vault`.
/// The user's pause of background AI holds here too (FR-SCH-014).
pub fn open_if_needed(paths: &SessionPaths, now: DateTime<FixedOffset>) -> Result<(), String> {
    let phone = crate::mobile_storage::phone_now();
    open_in(shared(), || {
        if HELD_CLOSED.load(Ordering::SeqCst) {
            return Err("session_busy".to_owned()); // the component tries again on its next run
        }
        let settings = pla_core::settings::load_settings(&paths.app_root).map_err(crate::errors::ue)?.settings;
        crate::commands::start_session(&paths.app_root, &paths.vault, &settings, self_writes(), now, phone)
    })
    .map(|_| ())
}

/// The user paused or resumed background AI (FR-SCH-014). While a restore offer waits for its answer
/// the session stays paused either way: its work would go into data about to be replaced.
pub fn pause(session: &Session, paused: bool) {
    let paused = paused || session.restore_offer.lock().expect("offer lock").is_some();
    session.worker.set_paused(paused);
    session.memory_pause.store(paused, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Barrier;
    use std::time::Duration;

    /// Stands in for a session: counts how often one was opened, and how often the recovery
    /// checks ran, the way `start_session` runs `before_open` before the databases open.
    struct Fake;

    #[test]
    fn two_openers_share_one_session() {
        let slot: Arc<Mutex<Option<Fake>>> = Arc::new(Mutex::new(None));
        let opened = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(2));
        let threads: Vec<_> = (0..2)
            .map(|_| {
                let (slot, opened, barrier) = (Arc::clone(&slot), Arc::clone(&opened), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    barrier.wait(); // an alarm and the window at the same moment
                    open_in(&slot, || {
                        opened.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(50)); // opening takes a while
                        Ok(Fake)
                    })
                    .unwrap()
                })
            })
            .collect();
        let firsts: Vec<bool> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(opened.load(Ordering::SeqCst), 1, "one session, so one pla.db writer");
        assert_eq!(firsts.iter().filter(|f| **f).count(), 1, "exactly one entry point opened it");
        assert!(slot.lock().unwrap().is_some());
    }

    #[test]
    fn before_open_runs_once_per_process() {
        let slot: Mutex<Option<Fake>> = Mutex::new(None);
        let checks = AtomicUsize::new(0);
        let open = || {
            checks.fetch_add(1, Ordering::SeqCst); // before_open
            Ok(Fake)
        };
        assert!(open_in(&slot, open).unwrap());
        for _ in 0..3 {
            assert!(!open_in(&slot, open).unwrap(), "the window, an alarm, a worker: all find it open");
        }
        assert_eq!(checks.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn open_while_a_session_exists_does_not_restore_pla_db() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("pla.db");
        std::fs::write(&db, b"live data").unwrap();
        let slot: Mutex<Option<Fake>> = Mutex::new(Some(Fake)); // a connection to pla.db is open
        let restored = open_in(&slot, || {
            std::fs::write(&db, b"backup").unwrap(); // what a restore in before_open would do
            Ok(Fake)
        })
        .unwrap();
        assert!(!restored);
        assert_eq!(std::fs::read(&db).unwrap(), b"live data");
    }

    #[test]
    fn a_failed_open_leaves_the_slot_empty_for_the_next_entry_point() {
        let slot: Mutex<Option<Fake>> = Mutex::new(None);
        assert!(open_in(&slot, || Err::<Fake, _>("no_vault".to_owned())).is_err());
        assert!(slot.lock().unwrap().is_none());
        assert!(open_in(&slot, || Ok(Fake)).unwrap(), "the next one tries again");
    }

    #[test]
    fn no_background_open_while_the_window_holds_the_session_closed() {
        let dir = tempfile::tempdir().unwrap();
        // a vault that is not there: the open after the restore fails, but for its own reason
        let paths = SessionPaths { app_root: dir.path().join("app"), vault: dir.path().join("missing") };
        let now = chrono::Local::now().fixed_offset();
        {
            let _restoring = hold_closed();
            assert_eq!(open_if_needed(&paths, now).unwrap_err(), "session_busy");
        }
        assert_ne!(open_if_needed(&paths, now).unwrap_err(), "session_busy", "open again once the restore ended");
        assert!(shared().lock().unwrap().is_none());
    }

    #[test]
    fn self_writes_are_one_record_for_the_process() {
        assert!(Arc::ptr_eq(&self_writes(), &self_writes()));
    }

    #[test]
    fn emit_without_a_window_says_nothing() {
        emit("tree-changed", ()); // a background component before the window: no panic, no page
    }
}
