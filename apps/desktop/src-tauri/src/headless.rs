//! Headless entry points (mobile spec §5.2-4, MOB-PLT-003, -004): what Android's alarm receivers
//! and workers call without the web view. Each opens the process's one session if it is not open
//! (`session::open_if_needed`) and works on it; the window, if it comes, joins the same session.
//!
//! The work itself is in plain functions on a `pla.db` connection, compiled and tested on every
//! platform; only the JNI wrappers at the end are Android's. No gate starts a model (İK-19): in M2
//! extraction waits in the queue for the app to be in front.

use chrono::{DateTime, FixedOffset, TimeDelta};
use pla_core::pipeline::write_tx;
use pla_core::reminders::{local_minute, DueReminder};
use rusqlite::Connection;
use serde::Serialize;

use crate::errors::ue;
use crate::scheduler::Maintenance;
use crate::session::{self, SessionPaths};
use crate::widget::WidgetToday;

/// A reminder the phone should ring for. `at` is the local wall-clock minute (`YYYY-MM-DDTHH:MM`),
/// as PLA stores it: Android turns it into an instant in the zone it is in when it sets the alarm,
/// so a time-zone change only needs the alarms set again (MOB-NTF-004).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Alarm {
    pub task_id: String,
    pub at: String,
    pub title: String,
}

/// The reminder's buttons (MOB-NTF-002).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReminderAction {
    Done,
    Snooze10,
}

impl ReminderAction {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "done" => Some(Self::Done),
            "snooze" => Some(Self::Snooze10),
            _ => None,
        }
    }
}

/// What a background run did.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JobsReport {
    /// The daily maintenance: `done`, `held` (a restore offer waits), `failed` or `not_due`.
    pub maintenance: &'static str,
    /// Notes waiting for extraction, which needs the model: left for the app in front (İK-19).
    pub extraction_waiting: usize,
}

/// Today's routine tasks first (MOB-NTF-008: the app may not have been opened today), then every
/// open reminder not shown yet up to `now + horizon`; one already due comes too, so the phone
/// rings for it at once. Rolling is idempotent: a routine's task id comes from its date.
pub fn next_alarms(conn: &mut Connection, horizon: TimeDelta, now: DateTime<FixedOffset>) -> rusqlite::Result<Vec<Alarm>> {
    let tx = write_tx(conn)?;
    pla_core::routines::roll(&tx, now.date_naive(), now)?;
    tx.commit()?;
    upcoming(conn, horizon, now)
}

/// The reminders `next_alarms` returns, without rolling: what the scheduler compares on each tick.
pub fn upcoming(conn: &Connection, horizon: TimeDelta, now: DateTime<FixedOffset>) -> rusqlite::Result<Vec<Alarm>> {
    conn.prepare(
        "SELECT task_id, notify_at, title FROM task
         WHERE status = 'open' AND notify_at IS NOT NULL AND notified_at IS NULL AND notify_at <= ?1
         ORDER BY notify_at, created_at",
    )?
    .query_map([local_minute(now + horizon)], |r| Ok(Alarm { task_id: r.get(0)?, at: r.get(1)?, title: r.get(2)? }))?
    .collect()
}

/// The alarm rang: the reminders due now, each marked shown so it is shown once (MOB-NTF-007)
/// and the in-app list knows it. An alarm for a task done, moved or deleted since finds nothing.
pub fn take_due(conn: &mut Connection, now: DateTime<FixedOffset>) -> rusqlite::Result<Vec<DueReminder>> {
    let tx = write_tx(conn)?;
    let due = pla_core::reminders::due_reminders(&tx, now)?;
    for r in &due {
        pla_core::reminders::mark_notified(&tx, &r.task_id, &r.notify_at, now)?;
    }
    tx.commit()?;
    Ok(due)
}

/// A sync round before a rung alarm is shown or the alarms are set again (NFR-MOB-SYN-002: a
/// reminder answered on another device is cancelled at the next alarm). A failure is logged and the
/// reminders go on as they are: a late sync must never cost a reminder.
pub fn sync_before_alarms(conn: &Connection, vault_root: &std::path::Path, device_id: &str, now: DateTime<FixedOffset>) {
    if let Err(e) = pla_core::sync::cycle::run_once(conn, vault_root, device_id, now.timestamp_millis().max(0) as u64) {
        crate::applog::error(&format!("sync before the alarms failed: {e}"));
    }
}

/// `sync_before_alarms` on an open session, with this device's id.
fn sync_session(session: &crate::commands::Session, now: DateTime<FixedOffset>) {
    let Ok(root) = crate::commands::app_root() else { return };
    let Ok(device) = pla_core::device::Device::load_or_create(&root) else { return };
    sync_before_alarms(&session.db.lock().expect("db lock"), &session.vault.root, &device.id, now);
}

/// Done or Snooze from the notification, with the app closed (MOB-NTF-002).
pub fn reminder_action(conn: &mut Connection, task_id: &str, action: ReminderAction, now: DateTime<FixedOffset>) -> Result<(), String> {
    let tx = write_tx(conn).map_err(ue)?;
    match action {
        ReminderAction::Done => pla_core::reminders::complete(&tx, task_id, now),
        ReminderAction::Snooze10 => pla_core::reminders::snooze(&tx, task_id, now),
    }
    .map_err(crate::task_cmds::task_code)?;
    tx.commit().map_err(ue)
}

/// The model-free jobs of a background run (İK-19): the daily maintenance when it is due. A job a
/// killed process left half done is taken over through the queue's claim (migration 011).
pub fn run_pending_jobs(
    conn: &Connection,
    vault_root: &std::path::Path,
    device: Option<&pla_core::device::Device>,
    now: DateTime<FixedOffset>,
) -> rusqlite::Result<JobsReport> {
    let maintenance = if pla_core::jobs::maintenance_due(conn, now.date_naive())? {
        match crate::scheduler::maintain(conn, vault_root, device, now) {
            Maintenance::Done => "done",
            Maintenance::Held => "held",
            Maintenance::Failed { .. } => "failed",
        }
    } else {
        "not_due"
    };
    let extraction_waiting: i64 = conn.query_row("SELECT COUNT(*) FROM extraction_queue", [], |r| r.get(0))?;
    Ok(JobsReport { maintenance, extraction_waiting: extraction_waiting as usize })
}

/// Opens the session on the vault in PLA's settings, unless it is open.
fn open(now: DateTime<FixedOffset>) -> Result<(), String> {
    if session::shared().lock().expect("session lock").is_some() {
        return Ok(());
    }
    let app_root = crate::commands::app_root()?;
    let settings = pla_core::settings::load_settings(&app_root).map_err(ue)?.settings;
    // without the window `setup` did not set the language the notifications speak
    crate::notify::set_ui_language(settings.language.as_deref());
    let vault = settings.vault_path.ok_or_else(|| "no_vault".to_owned())?;
    session::open_if_needed(&SessionPaths { app_root, vault }, now)
}

/// The settings of this process's PLA, for the gates that follow them.
fn settings() -> Result<pla_core::settings::AppSettings, String> {
    Ok(pla_core::settings::load_settings(&crate::commands::app_root()?).map_err(ue)?.settings)
}

/// `next_alarms` on the process's session. None while the user chose notes only on a vault
/// another device also uses (MOB-VLT-006).
pub fn gate_next_alarms(horizon: TimeDelta, now: DateTime<FixedOffset>) -> Result<Vec<Alarm>, String> {
    if settings()?.notes_only {
        return Ok(Vec::new());
    }
    open(now)?;
    let guard = session::shared().lock().expect("session lock");
    let session = guard.as_ref().ok_or("no_vault")?;
    sync_session(session, now);
    let alarms = next_alarms(&mut session.db.lock().expect("db lock"), horizon, now).map_err(ue)?;
    session::emit("tasks-changed", ()); // a routine task may have come
    Ok(alarms)
}

/// What the phone shows for a rung alarm, in PLA's language (FR-SET-012).
#[derive(Debug, Serialize)]
pub struct DueNow {
    pub reminders: Vec<DueReminder>,
    /// The notification channel's name and the two buttons.
    pub channel: &'static str,
    pub done: &'static str,
    pub snooze: &'static str,
}

/// `take_due` on the process's session.
pub fn gate_take_due(now: DateTime<FixedOffset>) -> Result<DueNow, String> {
    let reminders = if settings()?.notes_only {
        Vec::new()
    } else {
        open(now)?;
        let guard = session::shared().lock().expect("session lock");
        let session = guard.as_ref().ok_or("no_vault")?;
        sync_session(session, now);
        let due = take_due(&mut session.db.lock().expect("db lock"), now).map_err(ue)?;
        session::emit("tasks-changed", ());
        due
    };
    let s = crate::notify::strings();
    Ok(DueNow { reminders, channel: s.reminder, done: s.done, snooze: s.snooze })
}

/// `reminder_action` on the process's session.
pub fn gate_reminder_action(task_id: &str, action: ReminderAction, now: DateTime<FixedOffset>) -> Result<(), String> {
    open(now)?;
    let guard = session::shared().lock().expect("session lock");
    let session = guard.as_ref().ok_or("no_vault")?;
    reminder_action(&mut session.db.lock().expect("db lock"), task_id, action, now)?;
    session::emit("tasks-changed", ());
    Ok(())
}

/// The "Today" widget's texts, in PLA's language (FR-SET-012). In `more`, `{n}` is the number of
/// tasks that did not fit: the widget fills it in, as its landscape and portrait views differ. The
/// last three say a task's state to a screen reader.
#[derive(Debug, Serialize)]
pub struct WidgetTexts {
    pub title: &'static str,
    pub empty: &'static str,
    pub notes_only: &'static str,
    pub more: &'static str,
    pub todo: &'static str,
    pub overdue: &'static str,
    pub done: &'static str,
}

/// What the widget draws.
#[derive(Debug, Serialize)]
pub struct WidgetNow {
    pub today: WidgetToday,
    pub texts: WidgetTexts,
}

/// `widget::today` on the process's session. No tasks while the user chose notes only (MOB-VLT-006).
pub fn gate_widget_today(rows: usize, now: DateTime<FixedOffset>) -> Result<WidgetNow, String> {
    open(now)?;
    let today = if settings()?.notes_only {
        WidgetToday { notes_only: true, ..Default::default() }
    } else {
        let guard = session::shared().lock().expect("session lock");
        let session = guard.as_ref().ok_or("no_vault")?;
        sync_session(session, now);
        let today = crate::widget::today(&mut session.db.lock().expect("db lock"), now, rows)?;
        session::emit("tasks-changed", ()); // a routine task or another device's change may have come
        today
    };
    let s = crate::notify::strings();
    let texts = WidgetTexts {
        title: s.widget_title,
        empty: s.widget_empty,
        notes_only: s.widget_notes_only,
        more: s.widget_more,
        todo: s.widget_todo,
        overdue: s.widget_overdue,
        done: s.done,
    };
    Ok(WidgetNow { today, texts })
}

/// `widget::set_task` on the process's session.
pub fn gate_widget_set_task(task_id: &str, done: bool, now: DateTime<FixedOffset>) -> Result<(), String> {
    open(now)?;
    let guard = session::shared().lock().expect("session lock");
    let session = guard.as_ref().ok_or("no_vault")?;
    sync_session(session, now);
    crate::widget::set_task(&mut session.db.lock().expect("db lock"), task_id, done, now)?;
    session::emit("tasks-changed", ());
    Ok(())
}

/// `run_pending_jobs` on the process's session.
pub fn gate_run_pending_jobs(now: DateTime<FixedOffset>) -> Result<JobsReport, String> {
    open(now)?;
    let device = pla_core::device::Device::load_or_create(&crate::commands::app_root()?).ok();
    let guard = session::shared().lock().expect("session lock");
    let session = guard.as_ref().ok_or("no_vault")?;
    let report = run_pending_jobs(&session.db.lock().expect("db lock"), &session.vault.root, device.as_ref(), now).map_err(ue)?;
    if report.maintenance != "not_due" {
        session::emit("backup-changed", ());
    }
    Ok(report)
}

/// The texts of the foreground service's notification, in PLA's language (FR-SET-012).
#[derive(Debug, Serialize)]
pub struct RuntimeTexts {
    pub channel: &'static str,
    pub title: &'static str,
    pub stop: &'static str,
}

/// A reading's answer: what to do and the notification's title and line.
#[derive(Debug, Serialize)]
pub struct RuntimeAnswer {
    pub progress: crate::runtime::RuntimeProgress,
    pub title: &'static str,
    pub text: String,
}

/// `PlaRuntimeService` is in the foreground (mobile M3 plan, Task 3.5): model work may go on in
/// the background; the worker takes the queue up again.
pub fn gate_runtime_started(now: DateTime<FixedOffset>) -> Result<RuntimeTexts, String> {
    open(now)?;
    let permit = crate::permit::shared();
    crate::runtime::shared().lock().expect("runtime lock").started(&permit, std::time::Instant::now());
    let mut asking = false;
    if let Some(session) = session::shared().lock().expect("session lock").as_ref() {
        asking = session.worker.asking();
        session.worker.send(crate::worker::Command::Wake);
    }
    let s = crate::notify::strings();
    Ok(RuntimeTexts { channel: s.runtime_channel, title: runtime_title(asking), stop: s.runtime_stop })
}

/// The service's title: what it works on now.
fn runtime_title(asking: bool) -> &'static str {
    let s = crate::notify::strings();
    if asking {
        s.runtime_answering
    } else {
        s.runtime_title
    }
}

/// A reading of the phone (every few seconds): the runtime policy on the permit, and whether the
/// service is done. Without a session there is nothing to do.
pub fn gate_runtime_state(state: &crate::runtime_policy::DeviceState) -> Result<RuntimeAnswer, String> {
    let work = match session::shared().lock().expect("session lock").as_ref() {
        Some(session) => {
            let status = session.status.lock().expect("status lock");
            crate::runtime::Work { queued: status.queued, busy: status.busy, asking: session.worker.asking() }
        }
        None => crate::runtime::Work::default(),
    };
    let settings = settings()?;
    let prefs = crate::runtime_policy::Prefs { only_while_charging: settings.model_only_while_charging, try_anyway: settings.ai_try_anyway };
    let class = pla_core::models::device_class::this_device();
    let permit = crate::permit::shared();
    let progress = crate::runtime::shared().lock().expect("runtime lock").reading(&permit, state, class, prefs, work, std::time::Instant::now());
    if let Some(why) = progress.paused {
        interrupt_model_work(why.for_the_log());
    }
    let text = if work.asking { String::new() } else { crate::notify::strings().runtime_queued.replace("{n}", &progress.queued_notes.to_string()) };
    Ok(RuntimeAnswer { progress, title: runtime_title(work.asking), text })
}

/// The service is stopping: `user` (its Stop button), `timeout` (MOB-BG-007) or `done`.
pub fn gate_runtime_stop(reason: &str) -> Result<(), String> {
    let why = crate::runtime::StopReason::parse(reason).ok_or("bad_arguments")?;
    let permit = crate::permit::shared();
    crate::runtime::shared().lock().expect("runtime lock").stopped(&permit, why);
    if !permit.present() {
        // the question it carried ends too: behind without the service, Android ends PLA for it
        if let Some(session) = session::shared().lock().expect("session lock").as_ref() {
            session.worker.stop_question();
        }
    }
    if !permit.allows() {
        // Stop means stop: not after the block being read (MOB-BG-003)
        interrupt_model_work(match why {
            crate::runtime::StopReason::User => crate::runtime_policy::PauseReason::UserStopped.for_the_log(),
            crate::runtime::StopReason::Timeout => "Android's time for background work is used up",
            crate::runtime::StopReason::Done => "the background service ended",
        });
    }
    Ok(())
}

/// `onTrimMemory` (mobile M3 Task 3.6): the worker stops a model that has nothing to do. Without
/// an open session there is no model to stop.
pub fn gate_trim_memory(level: i32) -> Result<(), String> {
    let Some(level) = crate::worker::TrimLevel::from_android(level) else { return Ok(()) };
    if let Some(session) = session::shared().lock().expect("session lock").as_ref() {
        session.worker.send(crate::worker::Command::Trim(level));
    }
    Ok(())
}

/// The model's request in flight ends at its next token; the worker keeps the note queued.
fn interrupt_model_work(why: &'static str) {
    if let Some(session) = session::shared().lock().expect("session lock").as_ref() {
        session.worker.interrupt_run(why);
    }
}

/// The JNI side: `dev.ayberkcerit.pla.Headless` (gen/android). Answers are JSON:
/// `{"ok": ...}` or `{"error": "<code>"}`.
#[cfg(target_os = "android")]
mod jni_gates {
    use super::*;
    use jni::objects::{JClass, JString};
    use jni::sys::{jboolean, jint, jlong, jstring};
    use jni::JNIEnv;

    /// Without the window `setup` never ran: PLA's folders go to the app's data folder, exactly
    /// where `setup` puts them (Tauri's `app_data_dir` is `Context.getDataDir()`). The session asks
    /// Android about the storage access through this call's runtime (`mobile_storage::phone_now`).
    fn ensure_app_data(env: &mut JNIEnv, data_dir: &JString) {
        crate::mobile_storage::remember_jvm(env);
        if std::env::var_os("APPDATA").is_some() {
            return;
        }
        if let Ok(dir) = env.get_string(data_dir) {
            let dir: String = dir.into();
            std::env::set_var("APPDATA", &dir);
            std::env::set_var("LOCALAPPDATA", &dir);
        }
    }

    fn answer<T: Serialize>(env: &mut JNIEnv, result: Result<T, String>) -> jstring {
        let json = match result {
            Ok(value) => serde_json::json!({ "ok": value }),
            Err(error) => {
                crate::applog::error(&format!("headless: {error}"));
                serde_json::json!({ "error": error })
            }
        };
        env.new_string(json.to_string()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }

    fn now() -> DateTime<FixedOffset> {
        chrono::Local::now().fixed_offset()
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_nextAlarms(mut env: JNIEnv, _class: JClass, data_dir: JString, horizon_minutes: jlong) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let result = gate_next_alarms(TimeDelta::minutes(horizon_minutes), now());
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_takeDueReminders(mut env: JNIEnv, _class: JClass, data_dir: JString) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let result = gate_take_due(now());
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_reminderAction(
        mut env: JNIEnv,
        _class: JClass,
        data_dir: JString,
        task_id: JString,
        action: JString,
    ) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let task_id: Option<String> = env.get_string(&task_id).ok().map(Into::into);
        let action: Option<String> = env.get_string(&action).ok().map(Into::into);
        let result = match (task_id, action.as_deref().and_then(ReminderAction::parse)) {
            (Some(id), Some(action)) => gate_reminder_action(&id, action, now()),
            _ => Err("bad_arguments".to_owned()),
        };
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_runtimeStarted(mut env: JNIEnv, _class: JClass, data_dir: JString) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let result = gate_runtime_started(now());
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_runtimeState(mut env: JNIEnv, _class: JClass, data_dir: JString, state: JString) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let state: Option<String> = env.get_string(&state).ok().map(Into::into);
        let result = match state.as_deref().map(serde_json::from_str::<crate::runtime_policy::DeviceState>) {
            Some(Ok(state)) => gate_runtime_state(&state),
            _ => Err("bad_arguments".to_owned()),
        };
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_runtimeStop(mut env: JNIEnv, _class: JClass, data_dir: JString, reason: JString) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let reason: Option<String> = env.get_string(&reason).ok().map(Into::into);
        let result = gate_runtime_stop(reason.as_deref().unwrap_or(""));
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_trimMemory(mut env: JNIEnv, _class: JClass, level: jint) -> jstring {
        let result = gate_trim_memory(level);
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_widgetToday(mut env: JNIEnv, _class: JClass, data_dir: JString, rows: jint) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let result = gate_widget_today(usize::try_from(rows).unwrap_or(0), now());
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_widgetSetTask(
        mut env: JNIEnv,
        _class: JClass,
        data_dir: JString,
        task_id: JString,
        done: jboolean,
    ) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let task_id: Option<String> = env.get_string(&task_id).ok().map(Into::into);
        let result = match task_id {
            Some(id) => gate_widget_set_task(&id, done != 0, now()),
            None => Err("bad_arguments".to_owned()),
        };
        answer(&mut env, result)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_ayberkcerit_pla_Headless_runPendingJobs(mut env: JNIEnv, _class: JClass, data_dir: JString) -> jstring {
        ensure_app_data(&mut env, &data_dir);
        let result = gate_run_pending_jobs(now());
        answer(&mut env, result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pla_core::db::open_databases;
    use pla_core::extraction::Weekday;
    use pla_core::routines::RoutineDay;
    use pla_core::tasks::{add_task, TaskInput};
    use rusqlite::params;

    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn setup() -> (tempfile::TempDir, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(tmp.path()).unwrap().pla;
        (tmp, conn)
    }

    /// A routine every Wednesday at 09:00, the way the pipeline stores one.
    fn wednesday_routine(conn: &Connection) {
        let days = serde_json::to_string(&[RoutineDay { day: Weekday::Wed, time: Some("09:00".into()) }]).unwrap();
        conn.execute(
            "INSERT INTO routine (routine_id, title, days_json, origin, created_at, updated_at) VALUES ('r1', 'Spor', ?1, 'extracted', ?2, ?2)",
            params![days, "2026-12-01T08:00:00+03:00"],
        )
        .unwrap();
    }

    fn reminder(conn: &Connection, title: &str, date: &str, time: &str) -> String {
        let input = TaskInput { title: title.into(), date: Some(date.into()), time: Some(time.into()), remind: Some(true), ..Default::default() };
        add_task(conn, &input, at("2026-12-09T08:00:00+03:00")).unwrap()
    }

    fn routine_tasks(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM task WHERE routine_id = 'r1'", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_rung_alarm_for_a_task_completed_elsewhere_shows_nothing() {
        // MOB-SYN-005, NFR-MOB-SYN-002: the alarm receiver syncs before it shows
        let vault = tempfile::tempdir().unwrap();
        let (_t, mut phone) = setup();
        let (_u, desktop) = setup();
        for c in [&phone, &desktop] {
            pla_core::sync::outbox::set_enabled(c, true).unwrap();
        }
        let (p, d) = ("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        let id = reminder(&desktop, "İlaç", "2026-12-09", "10:00");
        sync_before_alarms(&desktop, vault.path(), d, at("2026-12-09T08:00:00+03:00"));
        sync_before_alarms(&phone, vault.path(), p, at("2026-12-09T08:00:00+03:00"));
        assert_eq!(upcoming(&phone, TimeDelta::hours(24), at("2026-12-09T08:00:00+03:00")).unwrap().len(), 1, "the phone set the alarm");
        pla_core::tasks::set_done(&desktop, &id, true, at("2026-12-09T09:30:00+03:00")).unwrap();
        sync_before_alarms(&desktop, vault.path(), d, at("2026-12-09T09:30:00+03:00"));
        // The alarm rings before the phone's app ran again.
        sync_before_alarms(&phone, vault.path(), p, at("2026-12-09T10:00:00+03:00"));
        assert!(take_due(&mut phone, at("2026-12-09T10:00:00+03:00")).unwrap().is_empty());
    }

    #[test]
    fn a_failing_sync_does_not_cost_a_reminder() {
        let (_t, mut conn) = setup();
        pla_core::sync::outbox::set_enabled(&conn, true).unwrap();
        reminder(&conn, "İlaç", "2026-12-09", "10:00");
        let file = tempfile::NamedTempFile::new().unwrap(); // a file where the vault should be: writing the log fails
        sync_before_alarms(&conn, file.path(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", at("2026-12-09T10:00:00+03:00"));
        assert_eq!(take_due(&mut conn, at("2026-12-09T10:00:00+03:00")).unwrap().len(), 1);
    }

    #[test]
    fn the_services_reading_parses_with_and_without_headroom() {
        let hot: crate::runtime_policy::DeviceState =
            serde_json::from_str(r#"{"headroom": 0.97, "thermal_status": 1, "battery_pct": 54, "charging": true}"#).unwrap();
        assert_eq!((hot.headroom, hot.battery_pct, hot.charging), (Some(0.97), 54, true));
        let nan: crate::runtime_policy::DeviceState =
            serde_json::from_str(r#"{"headroom": null, "thermal_status": 0, "battery_pct": 80, "charging": false}"#).unwrap();
        assert_eq!(nan.headroom, None, "NaN goes over as null");
    }

    #[test]
    fn a_stop_with_an_unknown_reason_changes_nothing() {
        assert_eq!(gate_runtime_stop("later").unwrap_err(), "bad_arguments");
    }

    #[test]
    fn next_alarms_rolls_routines_first() {
        let (_t, mut conn) = setup();
        wednesday_routine(&conn);
        assert_eq!(routine_tasks(&conn), 0, "the app was not opened today");
        // Wednesday 2026-12-09, 00:05: the day-change alarm
        let alarms = next_alarms(&mut conn, TimeDelta::hours(24), at("2026-12-09T00:05:00+03:00")).unwrap();
        assert!(routine_tasks(&conn) >= 1);
        assert_eq!(alarms.len(), 1);
        assert_eq!((alarms[0].at.as_str(), alarms[0].title.as_str()), ("2026-12-09T09:00", "Spor"));
    }

    #[test]
    fn next_alarms_twice_on_the_same_day_creates_routine_tasks_once() {
        // Review Focus 4: the day-change alarm and a boot on the same day
        let (_t, mut conn) = setup();
        wednesday_routine(&conn);
        let first = next_alarms(&mut conn, TimeDelta::hours(24), at("2026-12-09T00:05:00+03:00")).unwrap();
        let tasks = routine_tasks(&conn);
        let second = next_alarms(&mut conn, TimeDelta::hours(24), at("2026-12-09T00:06:00+03:00")).unwrap();
        assert_eq!(routine_tasks(&conn), tasks);
        assert_eq!(first, second, "the same alarms, each once");
    }

    #[test]
    fn next_alarms_stop_at_the_horizon_and_skip_shown_ones() {
        let (_t, mut conn) = setup();
        let soon = reminder(&conn, "İlaç", "2026-12-09", "10:00");
        let shown = reminder(&conn, "Su", "2026-12-09", "09:00");
        reminder(&conn, "Fatura", "2026-12-12", "10:00");
        pla_core::reminders::mark_notified(&conn, &shown, "2026-12-09T09:00", at("2026-12-09T09:00:00+03:00")).unwrap();
        let alarms = next_alarms(&mut conn, TimeDelta::hours(24), at("2026-12-09T09:30:00+03:00")).unwrap();
        assert_eq!(alarms.iter().map(|a| a.task_id.clone()).collect::<Vec<_>>(), vec![soon]);
    }

    #[test]
    fn a_rung_alarm_shows_each_due_reminder_once() {
        // Review Focus 4: two reminders in the same minute, and the alarm rings twice
        let (_t, mut conn) = setup();
        let a = reminder(&conn, "İlaç", "2026-12-09", "10:00");
        let b = reminder(&conn, "Su", "2026-12-09", "10:00");
        reminder(&conn, "Fatura", "2026-12-09", "11:00");
        let due = take_due(&mut conn, at("2026-12-09T10:00:05+03:00")).unwrap();
        assert_eq!(due.iter().map(|d| d.task_id.clone()).collect::<Vec<_>>(), vec![a, b]);
        assert!(take_due(&mut conn, at("2026-12-09T10:00:30+03:00")).unwrap().is_empty());
        let next = next_alarms(&mut conn, TimeDelta::hours(2), at("2026-12-09T10:01:00+03:00")).unwrap();
        assert_eq!(next.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), vec!["Fatura"]);
    }

    #[test]
    fn an_alarm_for_a_task_done_meanwhile_shows_nothing() {
        let (_t, mut conn) = setup();
        let id = reminder(&conn, "İlaç", "2026-12-09", "10:00");
        pla_core::reminders::complete(&conn, &id, at("2026-12-09T09:00:00+03:00")).unwrap();
        assert!(take_due(&mut conn, at("2026-12-09T10:00:00+03:00")).unwrap().is_empty());
    }

    #[test]
    fn reminder_done_marks_the_task_without_ui() {
        let (_t, mut conn) = setup();
        let id = reminder(&conn, "İlaç", "2026-12-09", "10:00");
        reminder_action(&mut conn, &id, ReminderAction::Done, at("2026-12-09T10:01:00+03:00")).unwrap();
        let status: String = conn.query_row("SELECT status FROM task WHERE task_id = ?1", [&id], |r| r.get(0)).unwrap();
        assert_eq!(status, "done");
        assert!(next_alarms(&mut conn, TimeDelta::hours(24), at("2026-12-09T10:02:00+03:00")).unwrap().is_empty());
    }

    #[test]
    fn snooze_moves_notify_at_by_ten_minutes() {
        let (_t, mut conn) = setup();
        let id = reminder(&conn, "İlaç", "2026-12-09", "10:00");
        pla_core::reminders::mark_notified(&conn, &id, "2026-12-09T10:00", at("2026-12-09T10:00:00+03:00")).unwrap();
        reminder_action(&mut conn, &id, ReminderAction::Snooze10, at("2026-12-09T10:03:00+03:00")).unwrap();
        let alarms = next_alarms(&mut conn, TimeDelta::hours(1), at("2026-12-09T10:03:00+03:00")).unwrap();
        assert_eq!(alarms, vec![Alarm { task_id: id, at: "2026-12-09T10:13".into(), title: "İlaç".into() }]);
    }

    #[test]
    fn an_unknown_task_is_an_error_not_a_crash() {
        let (_t, mut conn) = setup();
        assert!(reminder_action(&mut conn, "gone", ReminderAction::Snooze10, at("2026-12-09T10:03:00+03:00")).is_err());
        assert_eq!(ReminderAction::parse("later"), None);
    }

    #[test]
    fn run_pending_jobs_without_model_leaves_extraction_queued() {
        let vault = tempfile::tempdir().unwrap();
        let data = vault.path().join(".data");
        std::fs::create_dir_all(&data).unwrap();
        let conn = open_databases(&data).unwrap().pla;
        pla_core::pipeline::enqueue(&conn, "Inbox/a.md", at("2026-12-09T08:00:00+03:00")).unwrap();
        let report = run_pending_jobs(&conn, vault.path(), None, at("2026-12-09T03:00:00+03:00")).unwrap();
        assert_eq!(report.extraction_waiting, 1, "no model in the background: the note waits");
        assert_eq!(report.maintenance, "done");
        let again = run_pending_jobs(&conn, vault.path(), None, at("2026-12-09T04:00:00+03:00")).unwrap();
        assert_eq!(again.maintenance, "not_due", "once a day");
    }

    #[test]
    fn a_job_killed_midway_resumes_without_duplicate_items() {
        // MOB-PLT-004: a worker that died holding a note leaves its claim; the next one takes the
        // note over once the claim ran out, and nobody takes it twice meanwhile
        let (_t, conn) = setup();
        pla_core::pipeline::enqueue(&conn, "Inbox/a.md", at("2026-12-09T08:00:00+03:00")).unwrap();
        let lease = TimeDelta::minutes(10);
        let dead = pla_core::pipeline::claim_next(&conn, "worker-1", lease, at("2026-12-09T08:00:00+03:00")).unwrap();
        assert_eq!(dead.as_deref(), Some("Inbox/a.md"));
        assert_eq!(pla_core::pipeline::claim_next(&conn, "worker-2", lease, at("2026-12-09T08:05:00+03:00")).unwrap(), None);
        let next = pla_core::pipeline::claim_next(&conn, "worker-2", lease, at("2026-12-09T08:11:00+03:00")).unwrap();
        assert_eq!(next.as_deref(), Some("Inbox/a.md"));
        assert_eq!(pla_core::pipeline::claim_next(&conn, "worker-3", lease, at("2026-12-09T08:12:00+03:00")).unwrap(), None, "one owner at a time");
    }
}
