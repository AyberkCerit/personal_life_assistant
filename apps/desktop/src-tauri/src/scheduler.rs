//! The scheduler thread (FR-SCH, FR-TSK-012…016): reminders on time, missed reminders after a
//! start or a sleep, and the daily maintenance when the user is away and the PC is on mains power.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset, NaiveDate, TimeDelta};
use pla_core::jobs::{
    backup, failures_today, held, job_due, maintenance_due, record_failure, record_success, DAILY, DAILY_MODEL, MAX_ATTEMPTS_PER_DAY, WEEKLY_REPORT,
};
use pla_core::pipeline::write_tx;
use pla_core::reminders::{complete, due_reminders, local_minute, mark_notified, mark_seen, snooze, unanswered, DueReminder};
use pla_core::report::{due_week, Week, WeeklySchedule};
use pla_core::routines;
use rusqlite::Connection;
use serde::Serialize;

use crate::permit::{self_started_work_ok, ModelPermit};
use crate::platform::{Notifier, SystemProbe};

const IDLE_FOR_MAINTENANCE_SECS: u64 = 300;
/// FR-SCH-013: the weekly report waits while the user typed or moved the mouse in the last minute;
/// on the phone all model work PLA starts by itself does (MOB-BG-009).
pub(crate) const IDLE_FOR_REPORT_SECS: u64 = 60;
/// A report asked for and not there yet (being written, or the model busy) is asked again after this.
const ASK_REPORT_AGAIN_MINUTES: i64 = 30;
/// A reminder older than this when it is first seen was missed (PLA closed, the PC asleep, a past
/// time, a catch-up extraction): it joins one list instead of popping up (decision 2, FR-TSK-016).
const LATE_AFTER_MINUTES: i64 = 5;
/// A block missing this long, with nothing pointing at it, is deleted (owner decision 2026-10-13).
const PRUNE_MISSING_AFTER_DAYS: i64 = 60;

/// How the daily maintenance went (`maintain`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Maintenance {
    /// Backed up and pruned.
    Done,
    /// A backup waits to be restored: nothing was copied, nothing failed; tried again later.
    Held,
    /// The backup failed; `attempts` today so far (FR-SCH-015 shows the second).
    Failed { reason: String, attempts: i64 },
}

/// The daily maintenance: this device's heartbeat, the backup, then pruning. The scheduler runs it
/// when the user is away; on Android a background worker does (mobile plan Task 2.12).
pub fn maintain(conn: &Connection, vault_root: &std::path::Path, device: Option<&pla_core::device::Device>, now: DateTime<FixedOffset>) -> Maintenance {
    if let Some(device) = device {
        // still in use: another device sharing this vault does not offer to take its data over
        if let Err(e) = pla_core::device::write_heartbeat(vault_root, device, now) {
            crate::applog::error(&format!("writing the device heartbeat failed: {e}"));
        }
    }
    match backup(conn, vault_root, now.date_naive(), device.map(|d| d.short_id())) {
        Ok(_) => {
            let _ = record_success(conn, DAILY, now);
            // after the backup, so the night's copy still has what goes (owner decision 2026-10-13)
            if let Err(e) = pla_core::pipeline::blocks::prune_missing(conn, now, PRUNE_MISSING_AFTER_DAYS) {
                crate::applog::error(&format!("pruning missing blocks failed: {e}"));
            }
            Maintenance::Done
        }
        Err(pla_core::jobs::JobError::Held) => Maintenance::Held,
        Err(e) => {
            // stored as a code: the settings screen says it in PLA's language (M6 translations)
            let reason = crate::errors::ue(e);
            let attempts = record_failure(conn, DAILY, now, &reason).unwrap_or(MAX_ATTEMPTS_PER_DAY);
            Maintenance::Failed { reason, attempts }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedCommand {
    Done(String),
    Snooze(String),
    BackupNow,
    /// A task was changed in the window: on the phone its notification may have to go, at once.
    TasksEdited,
    Shutdown,
}

type Clock = Box<dyn Fn() -> DateTime<FixedOffset> + Send>;

/// What the in-app banner lists (FR-TSK-015/016).
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct PendingLists {
    pub due: Vec<DueReminder>,
    pub missed: Vec<DueReminder>,
}

/// Which shown reminders the banner lists. The reminders themselves come from the database
/// (`unanswered`), so neither a late window (final review C1) nor a restart (user test finding 3)
/// loses one; this only remembers which of them came on time in this session. Everything else
/// unanswered, e.g. shown before a restart, is "missed".
#[derive(Default)]
pub struct Pending(Mutex<HashSet<String>>);

impl Pending {
    fn add(&self, reminders: &[DueReminder], missed: bool) {
        let mut on_time = self.0.lock().expect("pending lock");
        for r in reminders {
            if missed {
                on_time.remove(&r.task_id);
            } else {
                on_time.insert(r.task_id.clone());
            }
        }
    }

    pub fn current(&self, conn: &Connection) -> PendingLists {
        let mut on_time = self.0.lock().expect("pending lock");
        let all = unanswered(conn).unwrap_or_default();
        on_time.retain(|id| all.iter().any(|r| &r.task_id == id));
        let (due, missed) = all.into_iter().partition(|r| on_time.contains(&r.task_id));
        PendingLists { due, missed }
    }

    /// "Close" on the missed list: remembered in the database.
    pub fn dismiss_missed(&self, conn: &Connection, now: DateTime<FixedOffset>) {
        for r in self.current(conn).missed {
            let _ = mark_seen(conn, &r.task_id, now);
        }
    }
}

pub struct Scheduler {
    vault_root: PathBuf,
    pub(crate) conn: Connection,
    notifier: Box<dyn Notifier>,
    probe: Box<dyn SystemProbe>,
    clock: Clock,
    pending: Arc<Pending>,
    every: Duration,
    /// Where the reports go and when they are due (FR-SCH-016: the settings change it live).
    weekly: Option<(PathBuf, Arc<Mutex<WeeklySchedule>>)>,
    /// The report last asked for, and when: not asked again while it is being written.
    asked: Option<(Week, DateTime<FixedOffset>)>,
    /// The day the routines were last rolled to: rolled again when the date changes.
    rolled: Option<NaiveDate>,
    /// This device: its heartbeat is refreshed and its short id names the backups (Android spec §9.4-7).
    device: Option<pla_core::device::Device>,
    /// Android: the phone's `AlarmManager` shows the reminders (MOB-NTF-007), this only tells it
    /// when they changed; the alarms it heard of last.
    alarm_manager: Option<Option<Vec<crate::headless::Alarm>>>,
    /// The reminders whose notification is on the screen, with their time (`withdraw_answered`).
    on_screen: HashMap<String, String>,
    /// Android: when model work may run; `None` on the desktop.
    permit: Option<Arc<ModelPermit>>,
    /// When the last sync round ran (M5): at most one a minute (NFR-MOB-SYN-002).
    last_sync: Option<DateTime<FixedOffset>>,
    /// The user chose "notes only" on this device (MOB-VLT-006): no reminders. The settings change it
    /// live; the phone's alarms read the settings themselves (`headless::gate_take_due`).
    notes_only: Arc<AtomicBool>,
}

/// How often the scheduler runs a sync round while PLA is open (NFR-MOB-SYN-002: a reminder
/// answered on another device is cancelled here within a minute).
pub const SYNC_EVERY_SECS: i64 = 60;

/// How far ahead the phone's alarms look; the day-change alarm asks again every day.
pub const ALARM_HORIZON_HOURS: i64 = 48;

impl Scheduler {
    pub fn new(vault_root: PathBuf, conn: Connection, notifier: Box<dyn Notifier>, probe: Box<dyn SystemProbe>, clock: Clock) -> Self {
        Self {
            vault_root,
            conn,
            notifier,
            probe,
            clock,
            pending: Arc::default(),
            every: Duration::from_secs(30),
            weekly: None,
            asked: None,
            rolled: None,
            device: None,
            alarm_manager: None,
            on_screen: HashMap::new(),
            permit: None,
            last_sync: None,
            notes_only: Arc::default(),
        }
    }

    pub fn with_notes_only(mut self, notes_only: Arc<AtomicBool>) -> Self {
        self.notes_only = notes_only;
        self
    }

    /// The phone. Leaves showing reminders to its alarms: each tick only says when they changed
    /// (`Notifier::alarms_changed`), so a reminder is never shown twice (MOB-NTF-007). Model work
    /// starts by itself only as `permit` and the charger let it (MOB-BG-009).
    pub fn with_alarm_manager(mut self, permit: Arc<ModelPermit>) -> Self {
        self.alarm_manager = Some(None);
        self.permit = Some(permit);
        self
    }

    /// Names the backups after `device` and refreshes its heartbeat with each daily job.
    pub fn with_device(mut self, device: pla_core::device::Device) -> Self {
        self.device = Some(device);
        self
    }

    /// The weekly report (FR-SCH-007): written into `dir` (`<vault>/reports/weekly`) on `schedule`.
    pub fn with_weekly_report(mut self, dir: PathBuf, schedule: Arc<Mutex<WeeklySchedule>>) -> Self {
        self.weekly = Some((dir, schedule));
        self
    }

    /// Asks for the latest due week's report when it is missing, the user is away for a minute and
    /// it has not failed twice today (FR-SCH-007, -010, -012, -013, -015). Start and resume from
    /// sleep come here too, so only the most recent missed week is written.
    fn weekly_report(&mut self, now: DateTime<FixedOffset>) {
        let Some((dir, schedule)) = &self.weekly else { return };
        let schedule = schedule.lock().expect("weekly schedule lock").clone();
        let Some(week) = due_week(now, &schedule) else { return };
        if dir.join(format!("{}.md", week.label())).exists() {
            return;
        }
        // With sync one device writes the report (spec §9.5); the others get it through the file sync.
        if let Some(device) = &self.device {
            if !pla_core::sync::writer::is_writer(&self.conn, &self.vault_root, device, now).unwrap_or(true) {
                return;
            }
        }
        let asked_lately = self.asked.is_some_and(|(w, at)| w == week && now - at < TimeDelta::minutes(ASK_REPORT_AGAIN_MINUTES));
        if asked_lately {
            return;
        }
        if failures_today(&self.conn, WEEKLY_REPORT, now.date_naive()).unwrap_or(0) >= MAX_ATTEMPTS_PER_DAY || !self.may_start_model_work() {
            return;
        }
        // remembered only once it reached the worker: a start's first tick has no session yet (final review I7)
        if self.notifier.weekly_report(week) {
            self.asked = Some((week, now));
        }
    }

    /// Whether model work nobody asked for may start: the user is away for a minute, and on the phone
    /// also MOB-BG-009. The charger is asked about last: on the phone that waits for Kotlin.
    fn may_start_model_work(&self) -> bool {
        let idle = self.probe.idle_seconds();
        let Some(permit) = &self.permit else { return idle >= IDLE_FOR_REPORT_SECS };
        let ok = |charging| self_started_work_ok(charging, permit.allows(), permit.service_running(), idle);
        ok(true) && ok(self.probe.on_ac_power())
    }

    /// The phone's daily model work, once a day under its own key: the backup may have run without a
    /// model (WorkManager, MOB-BG-004), and this waits for its own conditions. Not while a restore
    /// offer waits, like the backup.
    fn daily_model_work(&self, now: DateTime<FixedOffset>) {
        let due = self.permit.is_some() && job_due(&self.conn, DAILY_MODEL, now.date_naive()).unwrap_or(false);
        if !due || held(&self.conn) || !self.may_start_model_work() {
            return;
        }
        // done for the day once the worker has it, as on the desktop
        if self.notifier.maintenance() {
            if let Err(e) = record_success(&self.conn, DAILY_MODEL, now) {
                crate::applog::error(&format!("recording the daily model work failed: {e}"));
            }
        }
    }

    pub fn pending(&self) -> Arc<Pending> {
        Arc::clone(&self.pending)
    }

    pub fn tick(&mut self) {
        let now = (self.clock)();
        // Before the reminders: a day's missed occurrences are cancelled first, so they never reach the missed list.
        let today = now.date_naive();
        if self.rolled != Some(today) {
            match write_tx(&mut self.conn).and_then(|tx| routines::roll(&tx, today, now).and_then(|changed| tx.commit().map(|()| changed))) {
                Ok(changed) => {
                    self.rolled = Some(today);
                    if changed {
                        self.notifier.tasks_changed();
                    }
                }
                // not marked as rolled: tried again on the next tick, and the reminders go on
                Err(e) => crate::applog::error(&format!("rolling routines failed: {e}")),
            }
        }
        // Before the reminders: one answered on another device is not shown, and the phone's alarm for it goes.
        self.sync(now);
        self.withdraw_answered();
        if let Some(heard) = &mut self.alarm_manager {
            match crate::headless::upcoming(&self.conn, TimeDelta::hours(ALARM_HORIZON_HOURS), now) {
                Ok(next) if heard.as_ref() != Some(&next) => {
                    self.notifier.alarms_changed(&next);
                    *heard = Some(next);
                }
                Ok(_) => {}
                Err(e) => crate::applog::error(&format!("reading the next alarms failed: {e}")),
            }
        } else if let (false, Ok(due)) = (self.notes_only.load(Ordering::SeqCst), due_reminders(&self.conn, now)) {
            let late = local_minute(now - TimeDelta::minutes(LATE_AFTER_MINUTES));
            // Marked before anyone hears of it: the banner asks for the list as soon as the event comes.
            let shown: Vec<DueReminder> = due.into_iter().filter(|r| mark_notified(&self.conn, &r.task_id, &r.notify_at, now).is_ok()).collect();
            let (missed, on_time): (Vec<DueReminder>, Vec<DueReminder>) = shown.into_iter().partition(|r| r.notify_at < late);
            // Both kinds are sorted before anyone hears of either, so no list shows one in the wrong place.
            self.pending.add(&missed, true);
            self.pending.add(&on_time, false);
            if !missed.is_empty() {
                self.notifier.missed(&missed);
            }
            for r in on_time {
                self.notifier.reminder(&r);
                self.on_screen.insert(r.task_id, r.notify_at);
            }
        }

        if maintenance_due(&self.conn, now.date_naive()).unwrap_or(false) && self.probe.idle_seconds() >= IDLE_FOR_MAINTENANCE_SECS && self.probe.on_ac_power()
        {
            // a held backup is no maintenance: nothing ran, and the window opens once it is answered
            if self.run_maintenance(now) && self.permit.is_none() {
                self.notifier.maintenance();
            }
        }
        self.daily_model_work(now);
        self.weekly_report(now);
    }

    /// A reminder answered on its own notification leaves the screen by itself. One answered anywhere
    /// else (the task list, the assistant, another device) is taken away here: completed, deleted,
    /// moved or closed in the banner, it is no longer `unanswered` (user test finding O13).
    /// On the phone the last one of a minute takes the group's own notification along (`AlarmPlan.groupOf`).
    fn withdraw_answered(&mut self) {
        let Ok(now) = unanswered(&self.conn) else { return };
        let now: HashMap<String, String> = now.into_iter().map(|r| (r.task_id, r.notify_at)).collect();
        let gone: HashMap<&String, &String> = self.on_screen.iter().filter(|(id, _)| !now.contains_key(*id)).collect();
        let groups: HashSet<&String> = gone.values().copied().filter(|at| !now.values().any(|other| other == *at)).collect();
        let names: Vec<String> = gone.keys().map(|id| id.to_string()).chain(groups.iter().map(|at| format!("pla-reminders-{at}"))).collect();
        if names.is_empty() || self.notifier.withdraw(&names) {
            self.on_screen = now;
        } else {
            self.on_screen.extend(now);
        }
    }

    /// A sync round (M5) when sync is on and a minute passed since the last one.
    fn sync(&mut self, now: DateTime<FixedOffset>) {
        let Some(device) = &self.device else { return };
        if self.last_sync.is_some_and(|last| now - last < TimeDelta::seconds(SYNC_EVERY_SECS)) {
            return;
        }
        self.last_sync = Some(now);
        match pla_core::sync::cycle::run_once(&self.conn, &self.vault_root, &device.id, now.timestamp_millis().max(0) as u64) {
            Ok(report) if report.changed_data() => self.notifier.tasks_changed(),
            Ok(_) => {}
            Err(e) => crate::applog::error(&format!("sync failed: {e}")),
        }
    }

    /// The backup, then pruning. `false` when the backup is held (a restore offer waits): nothing ran.
    fn run_maintenance(&mut self, now: DateTime<FixedOffset>) -> bool {
        match maintain(&self.conn, &self.vault_root, self.device.as_ref(), now) {
            Maintenance::Held => return false,
            Maintenance::Done => {}
            Maintenance::Failed { reason, attempts } => {
                if attempts >= MAX_ATTEMPTS_PER_DAY {
                    self.notifier.problem(&reason);
                }
            }
        }
        self.notifier.backup_changed(); // nightly runs too (settings final review M9)
                                        // With sync on: this device's log months older than a year fold into its snapshot.
        if let Some(device) = &self.device {
            if pla_core::sync::outbox::is_enabled(&self.conn).unwrap_or(false) {
                if let Err(e) = pla_core::sync::compact::compact(&self.vault_root, &device.id, now.date_naive()) {
                    crate::applog::error(&format!("compacting the sync log failed: {e}"));
                }
            }
        }
        true
    }

    pub fn handle(&mut self, command: SchedCommand) {
        let now = (self.clock)();
        if let SchedCommand::Done(id) | SchedCommand::Snooze(id) = &command {
            self.on_screen.remove(id); // pressed on the notification, which closed with it
        }
        let changed = match command {
            SchedCommand::Done(id) => complete(&self.conn, &id, now).is_ok(),
            SchedCommand::Snooze(id) => snooze(&self.conn, &id, now).is_ok(),
            SchedCommand::BackupNow => {
                self.run_maintenance(now);
                false
            }
            SchedCommand::TasksEdited => {
                self.withdraw_answered();
                false
            }
            SchedCommand::Shutdown => false,
        };
        if changed {
            self.notifier.tasks_changed();
        }
    }

    pub fn spawn(mut self, every: Duration) -> SchedulerHandle {
        self.every = every;
        let (tx, rx) = mpsc::channel();
        let join = std::thread::Builder::new().name("pla-scheduler".into()).spawn(move || self.run(rx)).expect("spawn scheduler");
        SchedulerHandle { tx, join: Some(join) }
    }

    fn run(mut self, rx: Receiver<SchedCommand>) {
        self.tick();
        let mut next = Instant::now() + self.every;
        loop {
            // A deadline, so commands from the notifications do not postpone the next tick.
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(SchedCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) => {
                    self.tick();
                    next = Instant::now() + self.every;
                }
            }
        }
    }
}

pub struct SchedulerHandle {
    tx: Sender<SchedCommand>,
    join: Option<JoinHandle<()>>,
}

impl SchedulerHandle {
    pub fn send(&self, command: SchedCommand) {
        let _ = self.tx.send(command);
    }

    pub fn sender(&self) -> Sender<SchedCommand> {
        self.tx.clone()
    }
}

impl Drop for SchedulerHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(SchedCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use pla_core::db::open_databases;
    use pla_core::tasks::{add_task, TaskInput};
    use std::sync::{Arc, Mutex};

    #[derive(Default, Clone)]
    struct Seen(Arc<Mutex<Vec<String>>>);
    impl Notifier for Seen {
        fn reminder(&self, r: &DueReminder) {
            self.0.lock().unwrap().push(format!("reminder {}", r.title));
        }
        fn missed(&self, list: &[DueReminder]) {
            self.0.lock().unwrap().push(format!("missed {}", list.len()));
        }
        fn problem(&self, message: &str) {
            self.0.lock().unwrap().push(format!("problem {message}"));
        }
        fn tasks_changed(&self) {
            self.0.lock().unwrap().push("changed".into());
        }
        fn weekly_report(&self, week: Week) -> bool {
            self.0.lock().unwrap().push(format!("report {}", week.label()));
            true
        }
        fn alarms_changed(&self, alarms: &[crate::headless::Alarm]) {
            self.0.lock().unwrap().push(format!("alarms {}", alarms.len()));
        }
        fn withdraw(&self, names: &[String]) -> bool {
            self.0.lock().unwrap().push(format!("withdraw {}", names.join(" ")));
            true
        }
    }

    struct Probe(Arc<Mutex<(u64, bool)>>);
    impl SystemProbe for Probe {
        fn idle_seconds(&self) -> u64 {
            self.0.lock().unwrap().0
        }
        fn on_ac_power(&self) -> bool {
            self.0.lock().unwrap().1
        }
    }

    struct Rig {
        _tmp: tempfile::TempDir,
        vault: PathBuf,
        sched: Scheduler,
        seen: Seen,
        clock: Arc<Mutex<DateTime<FixedOffset>>>,
        probe: Arc<Mutex<(u64, bool)>>,
    }

    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn rig(start: &str) -> Rig {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("kasa");
        std::fs::create_dir_all(&vault).unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let seen = Seen::default();
        let clock = Arc::new(Mutex::new(at(start)));
        let probe = Arc::new(Mutex::new((0, true)));
        let c = Arc::clone(&clock);
        let sched = Scheduler::new(vault.clone(), conn, Box::new(seen.clone()), Box::new(Probe(Arc::clone(&probe))), Box::new(move || *c.lock().unwrap()));
        Rig { _tmp: tmp, vault, sched, seen, clock, probe }
    }

    /// The scheduler as the phone runs it (`with_alarm_manager`), with PLA in front.
    fn phone_rig(start: &str) -> Rig {
        let mut r = rig(start);
        let conn = open_databases(&r._tmp.path().join(".data")).unwrap().pla;
        let c = Arc::clone(&r.clock);
        r.sched = Scheduler::new(r.vault.clone(), conn, Box::new(r.seen.clone()), Box::new(Probe(Arc::clone(&r.probe))), Box::new(move || *c.lock().unwrap()))
            .with_alarm_manager(Arc::new(ModelPermit::phone()));
        r.permit().set_foreground(true);
        r
    }

    impl Rig {
        fn at(&mut self, s: &str) {
            *self.clock.lock().unwrap() = at(s);
            self.sched.tick();
        }
        /// Moves the clock forward in real 30 s ticks, like the running scheduler.
        fn walk(&mut self, s: &str) {
            let target = at(s);
            loop {
                let next = (*self.clock.lock().unwrap() + chrono::TimeDelta::seconds(30)).min(target);
                *self.clock.lock().unwrap() = next;
                self.sched.tick();
                if next >= target {
                    break;
                }
            }
        }
        fn remind(&self, title: &str, date: &str, time: &str) -> String {
            let input = TaskInput { title: title.into(), date: Some(date.into()), time: Some(time.into()), remind: Some(true), ..Default::default() };
            add_task(&self.sched.conn, &input, at("2026-10-06T08:00:00+03:00")).unwrap()
        }
        fn permit(&self) -> &ModelPermit {
            self.sched.permit.as_ref().unwrap()
        }
        fn seen(&self) -> Vec<String> {
            std::mem::take(&mut *self.seen.0.lock().unwrap())
        }
    }

    #[test]
    fn the_weekly_report_is_asked_for_once_when_due_and_the_user_is_away() {
        // FR-SCH-007, -010, -012, -013
        let mut r = rig("2026-10-11T19:00:00+03:00");
        let dir = r.vault.join("reports").join("weekly");
        let schedule = Arc::new(Mutex::new(WeeklySchedule::default()));
        r.sched = std::mem::replace(
            &mut r.sched,
            Scheduler::new(
                PathBuf::new(),
                rusqlite::Connection::open_in_memory().unwrap(),
                Box::new(Seen::default()),
                Box::new(Probe(Arc::clone(&r.probe))),
                Box::new(|| at("2026-10-11T19:00:00+03:00")),
            ),
        )
        .with_weekly_report(dir.clone(), Arc::clone(&schedule));
        r.probe.lock().unwrap().0 = 600;
        r.at("2026-10-11T19:00:00+03:00");
        assert_eq!(r.seen(), ["report 2026-W40"], "on start: last week's, missed while closed");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2026-W40.md"), "x").unwrap();
        r.at("2026-10-11T19:30:00+03:00");
        assert!(r.seen().is_empty(), "there already (FR-SCH-010)");
        r.probe.lock().unwrap().0 = 10;
        r.at("2026-10-11T20:00:00+03:00");
        assert!(r.seen().is_empty(), "the user is typing (FR-SCH-013)");
        r.probe.lock().unwrap().0 = 90;
        r.at("2026-10-11T20:01:00+03:00");
        assert_eq!(r.seen(), ["report 2026-W41"]);
        r.at("2026-10-11T20:02:00+03:00");
        assert!(r.seen().is_empty(), "asked once while it is written");
        r.at("2026-10-11T20:32:00+03:00");
        assert_eq!(r.seen(), ["report 2026-W41"], "asked again when still missing");
        schedule.lock().unwrap().enabled = false;
        r.at("2026-10-11T21:30:00+03:00");
        assert!(r.seen().is_empty(), "turned off (FR-SCH-016)");
    }

    /// No session yet: the request goes nowhere.
    #[derive(Clone, Default)]
    struct NoSession(Arc<Mutex<usize>>);
    impl Notifier for NoSession {
        fn reminder(&self, _: &DueReminder) {}
        fn missed(&self, _: &[DueReminder]) {}
        fn problem(&self, _: &str) {}
        fn tasks_changed(&self) {}
        fn weekly_report(&self, _: Week) -> bool {
            *self.0.lock().unwrap() += 1;
            false
        }
    }

    #[test]
    fn a_report_that_reached_no_worker_is_asked_for_on_the_next_tick() {
        // final review I7: the start's first tick comes before the session is there
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let calls = NoSession::default();
        let mut sched = Scheduler::new(
            tmp.path().to_path_buf(),
            conn,
            Box::new(calls.clone()),
            Box::new(Probe(Arc::new(Mutex::new((600, true))))),
            Box::new(|| at("2026-10-12T09:00:00+03:00")),
        )
        .with_weekly_report(tmp.path().join("reports/weekly"), Arc::new(Mutex::new(WeeklySchedule::default())));
        sched.tick();
        sched.tick();
        assert_eq!(*calls.0.lock().unwrap(), 2, "not taken for asked");
    }

    #[test]
    fn two_failed_reports_wait_for_the_next_day() {
        // FR-SCH-015
        let mut r = rig("2026-10-11T20:01:00+03:00");
        let dir = r.vault.join("reports").join("weekly");
        r.sched = std::mem::replace(
            &mut r.sched,
            Scheduler::new(
                PathBuf::new(),
                rusqlite::Connection::open_in_memory().unwrap(),
                Box::new(Seen::default()),
                Box::new(Probe(Arc::clone(&r.probe))),
                Box::new(|| at("2026-10-11T19:00:00+03:00")),
            ),
        )
        .with_weekly_report(dir, Arc::new(Mutex::new(WeeklySchedule::default())));
        r.probe.lock().unwrap().0 = 600;
        for t in ["2026-10-11T20:00:00+03:00", "2026-10-11T20:31:00+03:00"] {
            pla_core::jobs::record_failure(&r.sched.conn, WEEKLY_REPORT, at(t), "disk").unwrap();
        }
        r.at("2026-10-11T21:30:00+03:00");
        assert!(r.seen().is_empty());
        r.at("2026-10-12T09:00:00+03:00");
        assert_eq!(r.seen(), ["report 2026-W41"]);
    }

    /// A second device's pla.db with sync on, writing into the rig's vault.
    fn other_device() -> (tempfile::TempDir, rusqlite::Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(tmp.path()).unwrap().pla;
        pla_core::sync::outbox::set_enabled(&conn, true).unwrap();
        (tmp, conn)
    }

    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn synced(mut r: Rig) -> Rig {
        pla_core::sync::outbox::set_enabled(&r.sched.conn, true).unwrap();
        let device = pla_core::device::Device { id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(), name: "masaüstü".into(), platform: "linux".into() };
        r.sched = std::mem::replace(
            &mut r.sched,
            Scheduler::new(
                PathBuf::new(),
                rusqlite::Connection::open_in_memory().unwrap(),
                Box::new(Seen::default()),
                Box::new(Probe(Arc::clone(&r.probe))),
                Box::new(|| at("2026-10-06T08:00:00+03:00")),
            ),
        )
        .with_device(device);
        r
    }

    #[test]
    fn with_sync_only_the_writer_device_asks_for_the_weekly_report() {
        // spec §9.5: one device writes reports/weekly/
        let mut r = synced(rig("2026-10-11T19:00:00+03:00"));
        let dir = r.vault.join("reports").join("weekly");
        r.sched = std::mem::replace(
            &mut r.sched,
            Scheduler::new(
                PathBuf::new(),
                rusqlite::Connection::open_in_memory().unwrap(),
                Box::new(Seen::default()),
                Box::new(Probe(Arc::clone(&r.probe))),
                Box::new(|| at("2026-10-11T19:00:00+03:00")),
            ),
        )
        .with_weekly_report(dir, Arc::new(Mutex::new(WeeklySchedule::default())));
        r.probe.lock().unwrap().0 = 600;
        let first = pla_core::device::Device { id: "0".repeat(32), name: "eski masaüstü".into(), platform: "windows".into() };
        pla_core::device::write_heartbeat(&r.vault, &first, at("2026-10-11T18:00:00+03:00")).unwrap();
        r.at("2026-10-11T20:01:00+03:00");
        assert!(!r.seen().iter().any(|s| s.starts_with("report")), "the other desktop writes it");
        std::fs::remove_dir_all(r.vault.join(".pla/devices")).unwrap();
        r.at("2026-10-11T20:40:00+03:00");
        assert!(r.seen().iter().any(|s| s.starts_with("report")), "alone again: this device writes it");
    }

    #[test]
    fn a_reminder_completed_on_another_device_is_not_shown() {
        // MOB-SYN-005, NFR-MOB-SYN-002
        let mut r = synced(rig("2026-10-06T08:00:00+03:00"));
        let (_t, other) = other_device();
        let input = TaskInput { title: "İlaç".into(), date: Some("2026-10-06".into()), time: Some("09:00".into()), remind: Some(true), ..Default::default() };
        let id = add_task(&other, &input, at("2026-10-06T08:00:00+03:00")).unwrap();
        let ms = |s: &str| at(s).timestamp_millis() as u64;
        pla_core::sync::cycle::run_once(&other, &r.vault, OTHER, ms("2026-10-06T08:00:00+03:00")).unwrap();
        r.at("2026-10-06T08:00:00+03:00");
        assert_eq!(r.seen(), vec!["changed"], "the other device's task came");
        pla_core::tasks::set_done(&other, &id, true, at("2026-10-06T08:30:00+03:00")).unwrap();
        pla_core::sync::cycle::run_once(&other, &r.vault, OTHER, ms("2026-10-06T08:30:00+03:00")).unwrap();
        r.walk("2026-10-06T09:02:00+03:00");
        assert_eq!(r.seen(), vec!["changed"], "the completion came within a minute and nothing was shown");
    }

    #[test]
    fn the_phone_drops_the_alarm_of_a_task_completed_elsewhere() {
        let mut r = synced(phone_rig("2026-10-06T08:00:00+03:00"));
        let (_t, other) = other_device();
        let input = TaskInput { title: "İlaç".into(), date: Some("2026-10-06".into()), time: Some("09:00".into()), remind: Some(true), ..Default::default() };
        let id = add_task(&other, &input, at("2026-10-06T08:00:00+03:00")).unwrap();
        let ms = |s: &str| at(s).timestamp_millis() as u64;
        pla_core::sync::cycle::run_once(&other, &r.vault, OTHER, ms("2026-10-06T08:00:00+03:00")).unwrap();
        r.at("2026-10-06T08:00:00+03:00");
        assert_eq!(r.seen(), vec!["changed", "alarms 1"]);
        pla_core::tasks::set_done(&other, &id, true, at("2026-10-06T08:30:00+03:00")).unwrap();
        pla_core::sync::cycle::run_once(&other, &r.vault, OTHER, ms("2026-10-06T08:30:00+03:00")).unwrap();
        r.at("2026-10-06T08:31:00+03:00");
        assert_eq!(r.seen(), vec!["changed", "alarms 0"], "the phone is told to drop the alarm");
    }

    #[test]
    fn sync_runs_at_most_once_a_minute_and_not_while_off() {
        let mut r = rig("2026-10-06T08:00:00+03:00");
        r.at("2026-10-06T08:00:00+03:00");
        assert!(!r.vault.join(".pla").exists(), "no device, no sync");
        let mut r = synced(r);
        r.remind("İlaç", "2026-10-07", "09:00");
        r.at("2026-10-06T08:00:10+03:00");
        let log = r.vault.join(".pla/sync/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert!(log.exists(), "the local task was written to the log");
        r.remind("Su", "2026-10-07", "10:00");
        r.at("2026-10-06T08:00:40+03:00");
        let lines =
            |p: &std::path::Path| -> usize { std::fs::read_dir(p).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap().lines().count()).sum() };
        assert_eq!(lines(&log), 1, "not again within the minute");
        r.at("2026-10-06T08:01:10+03:00");
        assert_eq!(lines(&log), 2);
    }

    #[test]
    fn due_reminders_are_shown_once_on_time() {
        // Review Focus 1
        let mut r = rig("2026-10-06T09:00:00+03:00");
        r.remind("İlaç", "2026-10-06", "09:01");
        r.at("2026-10-06T09:00:00+03:00");
        assert!(r.seen().is_empty());
        r.walk("2026-10-06T09:01:10+03:00");
        assert_eq!(r.seen(), vec!["reminder İlaç"]);
        r.walk("2026-10-06T09:01:40+03:00");
        assert!(r.seen().is_empty(), "not again");
    }

    #[test]
    fn notes_only_shows_no_reminder_until_it_is_lifted() {
        // MOB-VLT-006 on a computer (user test finding B-09)
        let mut r = rig("2026-10-06T08:59:00+03:00");
        r.remind("İlaç", "2026-10-06", "09:00");
        r.sched.notes_only.store(true, Ordering::SeqCst);
        r.walk("2026-10-06T09:02:00+03:00");
        assert_eq!(r.seen(), Vec::<String>::new());
        r.sched.notes_only.store(false, Ordering::SeqCst);
        r.walk("2026-10-06T09:02:30+03:00");
        assert_eq!(r.seen(), ["reminder İlaç"]);
    }

    #[test]
    fn android_scheduler_leaves_reminders_to_the_alarms() {
        // MOB-NTF-007: on the phone AlarmManager shows them; the scheduler marks nothing shown
        let mut r = phone_rig("2026-10-06T08:59:00+03:00");
        let id = r.remind("İlaç", "2026-10-06", "09:00");
        r.walk("2026-10-06T09:02:00+03:00");
        let seen = r.seen();
        assert!(!seen.iter().any(|s| s.starts_with("reminder") || s.starts_with("missed")), "{seen:?}");
        let shown: Option<String> = r.sched.conn.query_row("SELECT notified_at FROM task WHERE task_id = ?1", [&id], |row| row.get(0)).unwrap();
        assert_eq!(shown, None, "the alarm's receiver marks it when it shows it");
    }

    #[test]
    fn a_reminder_answered_in_the_app_leaves_the_phones_screen() {
        // user test finding O13; the alarm's receiver showed them (`headless::take_due`)
        let mut r = phone_rig("2026-10-06T08:59:00+03:00");
        let input = |title: &str, time: &str| TaskInput {
            title: title.into(),
            date: Some("2026-10-06".into()),
            time: Some(time.into()),
            remind: Some(true),
            ..Default::default()
        };
        let [done, moved, deleted, stays] = ["İlaç", "Su", "Çöp", "Fatura"].map(|t| r.remind(t, "2026-10-06", "09:00"));
        let alone = r.remind("Ekmek", "2026-10-06", "09:05");
        let now = at("2026-10-06T09:06:00+03:00");
        crate::headless::take_due(&mut r.sched.conn, now).unwrap();
        r.at("2026-10-06T09:06:00+03:00");
        let withdrawn = |r: &Rig| -> Vec<String> { r.seen().into_iter().filter(|s| s.starts_with("withdraw")).collect() };
        assert!(withdrawn(&r).is_empty(), "nothing was answered yet");

        pla_core::tasks::set_done(&r.sched.conn, &done, true, now).unwrap();
        r.sched.handle(SchedCommand::TasksEdited);
        assert_eq!(withdrawn(&r), [format!("withdraw {done}")], "at once, not on the next tick");
        pla_core::tasks::edit_task(&r.sched.conn, &moved, &input("Su", "18:00"), now).unwrap();
        r.at("2026-10-06T09:06:30+03:00");
        assert_eq!(withdrawn(&r), [format!("withdraw {moved}")]);
        pla_core::tasks::delete_task(&r.sched.conn, &deleted, now).unwrap();
        r.at("2026-10-06T09:07:00+03:00");
        assert_eq!(withdrawn(&r), [format!("withdraw {deleted}")], "the group stays for the fourth one");
        pla_core::tasks::set_done(&r.sched.conn, &alone, true, now).unwrap();
        r.at("2026-10-06T09:07:30+03:00");
        assert_eq!(withdrawn(&r), [format!("withdraw {alone} pla-reminders-2026-10-06T09:05")], "the last of its minute");
        r.at("2026-10-06T09:08:00+03:00");
        assert!(withdrawn(&r).is_empty(), "once each");
        assert_eq!(unanswered(&r.sched.conn).unwrap().iter().map(|u| &u.task_id).collect::<Vec<_>>(), [&stays]);
    }

    #[test]
    fn a_reminder_answered_elsewhere_leaves_the_desktops_screen() {
        // the phone completed it: the sync round changes the row, nobody tells the scheduler
        let mut r = rig("2026-10-06T09:00:00+03:00");
        let [done, stays] = ["İlaç", "Su"].map(|t| r.remind(t, "2026-10-06", "09:01"));
        r.at("2026-10-06T09:01:00+03:00");
        r.seen();
        pla_core::tasks::set_done(&r.sched.conn, &done, true, at("2026-10-06T09:01:10+03:00")).unwrap();
        r.at("2026-10-06T09:01:30+03:00");
        assert_eq!(r.seen(), [format!("withdraw {done}")], "on the very next tick");
        r.at("2026-10-06T09:02:00+03:00");
        assert!(r.seen().is_empty(), "once");
        assert_eq!(unanswered(&r.sched.conn).unwrap().iter().map(|u| &u.task_id).collect::<Vec<_>>(), [&stays]);
    }

    #[test]
    fn a_notification_nobody_could_take_away_is_asked_for_again() {
        /// No window yet: the first two asks fail.
        #[derive(Clone, Default)]
        struct NoWindow(Arc<Mutex<Vec<Vec<String>>>>);
        impl Notifier for NoWindow {
            fn reminder(&self, _: &DueReminder) {}
            fn missed(&self, _: &[DueReminder]) {}
            fn problem(&self, _: &str) {}
            fn tasks_changed(&self) {}
            fn withdraw(&self, names: &[String]) -> bool {
                let mut asked = self.0.lock().unwrap();
                asked.push(names.to_vec());
                asked.len() > 2
            }
        }
        let mut r = phone_rig("2026-10-06T08:59:00+03:00");
        let notifier = NoWindow::default();
        r.sched.notifier = Box::new(notifier.clone());
        let id = r.remind("İlaç", "2026-10-06", "09:00");
        crate::headless::take_due(&mut r.sched.conn, at("2026-10-06T09:00:00+03:00")).unwrap();
        r.at("2026-10-06T09:00:00+03:00");
        pla_core::tasks::set_done(&r.sched.conn, &id, true, at("2026-10-06T09:01:00+03:00")).unwrap();
        r.walk("2026-10-06T09:04:00+03:00");
        let asked = notifier.0.lock().unwrap();
        assert_eq!(asked.len(), 3, "until it worked: {asked:?}");
        assert!(asked.iter().all(|names| names.contains(&id)));
    }

    #[test]
    fn the_phone_hears_of_changed_alarms_once() {
        let mut r = phone_rig("2026-10-06T08:00:00+03:00");
        r.at("2026-10-06T08:00:00+03:00");
        assert_eq!(r.seen().iter().filter(|s| s.starts_with("alarms")).collect::<Vec<_>>(), vec!["alarms 0"]);
        r.at("2026-10-06T08:00:30+03:00");
        assert!(!r.seen().iter().any(|s| s.starts_with("alarms")), "nothing changed, nothing said");
        r.remind("İlaç", "2026-10-06", "21:00");
        r.at("2026-10-06T08:01:00+03:00");
        assert_eq!(r.seen().iter().filter(|s| s.starts_with("alarms")).collect::<Vec<_>>(), vec!["alarms 1"], "a task saved in the app");
    }

    #[test]
    fn reminders_due_before_start_or_during_sleep_are_one_missed_list() {
        // Review Focus 2
        let mut r = rig("2026-10-06T12:00:00+03:00");
        r.remind("Sabah", "2026-10-06", "08:00");
        r.remind("Öğlen", "2026-10-06", "11:00");
        r.at("2026-10-06T12:00:00+03:00");
        assert_eq!(r.seen(), vec!["missed 2"]);
        r.remind("Akşam", "2026-10-06", "18:00");
        r.at("2026-10-06T12:00:30+03:00");
        r.at("2026-10-06T19:30:00+03:00"); // the laptop slept in between
        assert_eq!(r.seen(), vec!["missed 1"]);
    }

    #[test]
    fn a_reminder_already_past_on_a_normal_tick_joins_the_missed_list() {
        // Final review I1: a catch-up extraction or a past time must not pop up as a toast
        let mut r = rig("2026-10-06T12:00:00+03:00");
        r.at("2026-10-06T12:00:00+03:00");
        r.remind("Sabah ilacı", "2026-10-06", "08:00");
        r.walk("2026-10-06T12:00:30+03:00");
        assert_eq!(r.seen(), vec!["missed 1"]);
    }

    #[test]
    fn a_tick_delayed_by_a_slow_backup_still_shows_the_reminder() {
        // Final review I1: a late tick is not a sleep
        let mut r = rig("2026-10-06T22:00:00+03:00");
        r.remind("Çöp", "2026-10-06", "22:01");
        r.at("2026-10-06T22:00:00+03:00");
        r.at("2026-10-06T22:03:00+03:00");
        assert_eq!(r.seen(), vec!["reminder Çöp"]);
    }

    #[test]
    fn shown_reminders_stay_listed_until_answered() {
        // Final review C1: the window may open (or the banner mount) after the first tick
        let mut r = rig("2026-10-06T12:00:00+03:00");
        let a = r.remind("Sabah", "2026-10-06", "08:00");
        r.remind("Öğlen", "2026-10-06", "11:00");
        r.at("2026-10-06T12:00:00+03:00");
        let pending = r.sched.pending();
        assert_eq!(pending.current(&r.sched.conn).missed.len(), 2);
        r.sched.handle(SchedCommand::Done(a));
        assert_eq!(pending.current(&r.sched.conn).missed.len(), 1);
        pending.dismiss_missed(&r.sched.conn, at("2026-10-06T12:00:40+03:00"));
        assert!(pending.current(&r.sched.conn).missed.is_empty());
        let b = r.remind("Akşam", "2026-10-06", "12:01");
        r.walk("2026-10-06T12:01:00+03:00");
        assert_eq!(pending.current(&r.sched.conn).due.iter().map(|d| d.task_id.clone()).collect::<Vec<_>>(), vec![b.clone()]);
        r.sched.handle(SchedCommand::Snooze(b));
        assert!(pending.current(&r.sched.conn).due.is_empty(), "snoozed: gone until it fires again");
    }

    /// Asks for the pending list the moment it is notified, like the banner does.
    struct Asks {
        pending: Arc<Mutex<Option<Arc<Pending>>>>,
        db: PathBuf,
        got: Arc<Mutex<Vec<(usize, usize)>>>,
    }
    impl Asks {
        fn ask(&self) {
            let conn = rusqlite::Connection::open(&self.db).unwrap();
            let lists = self.pending.lock().unwrap().as_ref().unwrap().current(&conn);
            self.got.lock().unwrap().push((lists.due.len(), lists.missed.len()));
        }
    }
    impl Notifier for Asks {
        fn reminder(&self, _: &DueReminder) {
            self.ask();
        }
        fn missed(&self, _: &[DueReminder]) {
            self.ask();
        }
        fn problem(&self, _: &str) {}
        fn tasks_changed(&self) {}
    }

    #[test]
    fn the_list_is_ready_when_the_event_arrives() {
        // Found in the real window: the banner asked before the reminder was marked and lost it
        let tmp = tempfile::tempdir().unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        for (title, time) in [("Sabah", "08:00"), ("Öğlen", "12:00")] {
            let input = TaskInput { title: title.into(), date: Some("2026-10-06".into()), time: Some(time.into()), remind: Some(true), ..Default::default() };
            add_task(&conn, &input, at("2026-10-06T07:00:00+03:00")).unwrap();
        }
        let (slot, got) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(Vec::new())));
        let asks = Asks { pending: Arc::clone(&slot), db: tmp.path().join(".data/pla.db"), got: Arc::clone(&got) };
        let clock = Arc::new(Mutex::new(at("2026-10-06T12:00:00+03:00")));
        let c = Arc::clone(&clock);
        let probe = Probe(Arc::new(Mutex::new((0, true))));
        let mut sched = Scheduler::new(tmp.path().join("kasa"), conn, Box::new(asks), Box::new(probe), Box::new(move || *c.lock().unwrap()));
        *slot.lock().unwrap() = Some(sched.pending());
        sched.tick();
        assert_eq!(*got.lock().unwrap(), vec![(1, 1), (1, 1)], "each event finds both lists complete and in place");
    }

    #[test]
    fn unanswered_reminders_are_listed_again_after_a_restart() {
        // User test finding 3: the list lived only in memory
        let mut r = rig("2026-10-06T09:00:00+03:00");
        r.remind("İlaç", "2026-10-06", "09:01");
        r.remind("Kapatılan", "2026-10-06", "08:00");
        r.at("2026-10-06T09:00:00+03:00");
        r.sched.pending().dismiss_missed(&r.sched.conn, at("2026-10-06T09:00:10+03:00"));
        r.walk("2026-10-06T09:01:00+03:00");
        assert_eq!(r.sched.pending().current(&r.sched.conn).due.len(), 1);
        let after_restart = Pending::default().current(&r.sched.conn);
        let titles: Vec<&str> = after_restart.missed.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, vec!["İlaç"], "shown before the restart, never answered; the closed one stays closed");
        assert!(after_restart.due.is_empty());
    }

    #[test]
    fn done_and_snooze_from_the_notification() {
        let mut r = rig("2026-10-06T09:00:00+03:00");
        let id = r.remind("İlaç", "2026-10-06", "09:01");
        r.at("2026-10-06T09:00:00+03:00");
        r.walk("2026-10-06T09:01:00+03:00");
        r.seen();
        r.sched.handle(SchedCommand::Snooze(id.clone()));
        assert_eq!(r.seen(), vec!["changed"]);
        r.walk("2026-10-06T09:11:00+03:00");
        assert_eq!(r.seen(), vec!["reminder İlaç"], "back after 10 minutes");
        r.sched.handle(SchedCommand::Done(id));
        assert_eq!(r.seen(), vec!["changed"]);
    }

    #[test]
    fn maintenance_waits_for_idle_and_mains_power() {
        // Review Focus 3: FR-SCH-005
        let mut r = rig("2026-10-06T22:00:00+03:00");
        let backup = r.vault.join(".pla/backup/pla-2026-10-06.db");
        r.at("2026-10-06T22:00:00+03:00");
        assert!(!backup.exists(), "user is active");
        *r.probe.lock().unwrap() = (600, false);
        r.at("2026-10-06T22:00:30+03:00");
        assert!(!backup.exists(), "on battery");
        *r.probe.lock().unwrap() = (600, true);
        r.at("2026-10-06T22:01:00+03:00");
        assert!(backup.exists());
        std::fs::remove_file(&backup).unwrap();
        r.at("2026-10-06T22:01:30+03:00");
        assert!(!backup.exists(), "once a day");
    }

    #[test]
    fn maintenance_prunes_long_missing_blocks_after_the_backup() {
        // architecture review A10, owner decision 2026-10-13: 60 days, and the night's backup still has them
        let mut r = rig("2026-12-10T22:00:00+03:00");
        r.sched
            .conn
            .execute(
                "INSERT INTO block (block_id, note_path, position, text, text_hash, first_seen_at, last_seen_at, missing, missing_since)
                 VALUES ('old', 'notes/x.md', 0, 'eski', 'h', 't', 't', 1, '2026-10-01T10:00:00+03:00')",
                [],
            )
            .unwrap();
        *r.probe.lock().unwrap() = (600, true);
        r.at("2026-12-10T22:00:00+03:00");
        let left: i64 = r.sched.conn.query_row("SELECT count(*) FROM block", [], |x| x.get(0)).unwrap();
        assert_eq!(left, 0);
        let backup = rusqlite::Connection::open(r.vault.join(".pla/backup/pla-2026-12-10.db")).unwrap();
        let kept: i64 = backup.query_row("SELECT count(*) FROM block", [], |x| x.get(0)).unwrap();
        assert_eq!(kept, 1, "the backup is taken first");
    }

    /// Counts the maintenance windows announced.
    #[derive(Clone, Default)]
    struct Windows(Arc<Mutex<usize>>);
    impl Notifier for Windows {
        fn reminder(&self, _: &DueReminder) {}
        fn missed(&self, _: &[DueReminder]) {}
        fn problem(&self, _: &str) {}
        fn tasks_changed(&self) {}
        fn maintenance(&self) -> bool {
            *self.0.lock().unwrap() += 1;
            true
        }
    }

    #[test]
    fn no_maintenance_window_while_a_backup_waits_to_be_restored() {
        // code review 2026-10-19: a held backup left maintenance due, so every tick announced it
        let mut r = rig("2026-10-06T22:00:00+03:00");
        let windows = Windows::default();
        r.sched.notifier = Box::new(windows.clone());
        std::fs::write(r._tmp.path().join(".data").join("pla.restore-offer"), r#"{"backup":null,"damaged":false}"#).unwrap();
        *r.probe.lock().unwrap() = (600, true);
        r.walk("2026-10-06T22:03:00+03:00");
        assert_eq!(*windows.0.lock().unwrap(), 0, "nothing was backed up, nothing is summarised");
        assert!(!r.vault.join(".pla/backup/pla-2026-10-06.db").exists());
        std::fs::remove_file(r._tmp.path().join(".data").join("pla.restore-offer")).unwrap();
        r.walk("2026-10-06T22:04:00+03:00");
        assert_eq!(*windows.0.lock().unwrap(), 1, "answered: the night's maintenance runs once");
    }

    /// The phone's rig with the weekly report on, due since Sunday 20:00.
    fn phone_with_report() -> Rig {
        let mut r = phone_rig("2026-10-11T20:01:00+03:00");
        r.sched.weekly = Some((r.vault.join("reports/weekly"), Arc::new(Mutex::new(WeeklySchedule::default()))));
        r
    }

    fn reports(r: &Rig) -> usize {
        r.seen().iter().filter(|s| s.starts_with("report")).count()
    }

    #[test]
    fn the_phone_writes_the_weekly_report_only_while_charging() {
        // MOB-BG-009
        let mut r = phone_with_report();
        *r.probe.lock().unwrap() = (600, false);
        r.walk("2026-10-11T20:05:00+03:00");
        assert_eq!(reports(&r), 0, "on battery");
        *r.probe.lock().unwrap() = (600, true);
        r.walk("2026-10-11T20:10:00+03:00");
        assert_eq!(reports(&r), 1, "plugged in: asked for once");
    }

    #[test]
    fn the_phones_report_needs_the_permit_and_a_quiet_minute_or_the_service() {
        // MOB-BG-009
        let mut r = phone_with_report();
        *r.probe.lock().unwrap() = (600, true);
        r.permit().set_foreground(false);
        r.at("2026-10-11T20:01:00+03:00");
        assert_eq!(reports(&r), 0, "behind, without the service");
        r.permit().set_foreground(true);
        *r.probe.lock().unwrap() = (10, true);
        r.at("2026-10-11T20:01:30+03:00");
        assert_eq!(reports(&r), 0, "the user is typing");
        r.permit().set_service(true);
        r.at("2026-10-11T20:02:00+03:00");
        assert_eq!(reports(&r), 1, "the service carries it");
    }

    #[test]
    fn the_desktop_report_does_not_ask_for_power() {
        let mut r = rig("2026-10-11T20:01:00+03:00");
        r.sched.weekly = Some((r.vault.join("reports/weekly"), Arc::new(Mutex::new(WeeklySchedule::default()))));
        *r.probe.lock().unwrap() = (90, false);
        r.at("2026-10-11T20:01:00+03:00");
        assert_eq!(reports(&r), 1, "a laptop on battery writes it as before");
    }

    #[test]
    fn the_phones_daily_model_work_waits_for_its_own_conditions() {
        // MOB-BG-009: the backup of WorkManager (or of the start) does not use up the day's model work
        let mut r = phone_rig("2026-10-06T09:00:00+03:00");
        let windows = Windows::default();
        r.sched.notifier = Box::new(windows.clone());
        *r.probe.lock().unwrap() = (600, false);
        let report = crate::headless::run_pending_jobs(&r.sched.conn, &r.vault, None, at("2026-10-06T09:00:00+03:00")).unwrap();
        assert_eq!(report.maintenance, "done");
        assert!(r.vault.join(".pla/backup/pla-2026-10-06.db").exists());
        r.walk("2026-10-06T09:05:00+03:00");
        assert_eq!(*windows.0.lock().unwrap(), 0, "on battery");
        *r.probe.lock().unwrap() = (600, true);
        r.walk("2026-10-06T09:10:00+03:00");
        assert_eq!(*windows.0.lock().unwrap(), 1, "plugged in the same day: once");
        r.at("2026-10-07T09:00:00+03:00");
        r.walk("2026-10-07T09:05:00+03:00");
        assert!(r.vault.join(".pla/backup/pla-2026-10-07.db").exists());
        assert_eq!(*windows.0.lock().unwrap(), 2, "the next day's backup and model work: still once a day");
    }

    #[test]
    fn the_phones_daily_model_work_waits_for_a_restore_offer() {
        let mut r = phone_rig("2026-10-06T09:00:00+03:00");
        let windows = Windows::default();
        r.sched.notifier = Box::new(windows.clone());
        let offer = r._tmp.path().join(".data").join("pla.restore-offer");
        std::fs::write(&offer, r#"{"backup":null,"damaged":false}"#).unwrap();
        *r.probe.lock().unwrap() = (600, true);
        r.walk("2026-10-06T09:02:00+03:00");
        assert_eq!(*windows.0.lock().unwrap(), 0, "the database may be replaced");
        std::fs::remove_file(offer).unwrap();
        r.walk("2026-10-06T09:04:00+03:00");
        assert_eq!(*windows.0.lock().unwrap(), 1);
    }

    #[test]
    fn daily_model_work_that_reached_no_worker_is_asked_for_again() {
        // `Seen` has no worker behind it: its `maintenance` says so
        let mut r = phone_rig("2026-10-06T09:00:00+03:00");
        *r.probe.lock().unwrap() = (600, true);
        r.at("2026-10-06T09:00:00+03:00");
        let windows = Windows::default();
        r.sched.notifier = Box::new(windows.clone());
        r.at("2026-10-06T09:00:30+03:00");
        assert_eq!(*windows.0.lock().unwrap(), 1);
    }

    /// Counts how often the phone was asked whether it charges.
    struct Asked(u64, Arc<Mutex<usize>>);
    impl SystemProbe for Asked {
        fn idle_seconds(&self) -> u64 {
            self.0
        }
        fn on_ac_power(&self) -> bool {
            *self.1.lock().unwrap() += 1;
            false
        }
    }

    #[test]
    fn the_phone_is_asked_for_its_charge_last() {
        // the question crosses into Kotlin and waits; the scheduler ticks every 30 s
        let mut r = phone_with_report();
        let asked = Arc::new(Mutex::new(0));
        r.sched.probe = Box::new(Asked(10, Arc::clone(&asked)));
        r.at("2026-10-11T20:01:00+03:00");
        assert_eq!(*asked.lock().unwrap(), 0, "the user is typing");
        r.sched.probe = Box::new(Asked(90, Arc::clone(&asked)));
        r.permit().set_foreground(false);
        r.at("2026-10-11T20:01:30+03:00");
        assert_eq!(*asked.lock().unwrap(), 0, "the permit is closed");
        r.permit().set_foreground(true);
        r.at("2026-10-11T20:02:00+03:00");
        assert!(*asked.lock().unwrap() > 0);
    }

    #[test]
    fn a_second_maintenance_failure_is_reported() {
        // Review Focus 3: FR-SCH-015
        let mut r = rig("2026-10-06T22:00:00+03:00");
        std::fs::write(r.vault.join(".pla"), "a file where the folder should be").unwrap();
        *r.probe.lock().unwrap() = (600, true);
        r.at("2026-10-06T22:00:00+03:00");
        assert!(r.seen().is_empty(), "first failure: silent retry later");
        r.at("2026-10-06T22:00:30+03:00");
        let seen = r.seen();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].starts_with("problem"), "{seen:?}");
        // M6 translations: kept as a code the settings screen says in PLA's language
        let job = pla_core::jobs::status(&r.sched.conn, DAILY).unwrap();
        let stored = job.last_error.unwrap();
        assert!(crate::errors::CODES.iter().any(|c| stored.starts_with(&format!("{c}|"))), "{stored}");
        r.at("2026-10-06T22:01:00+03:00");
        assert!(r.seen().is_empty(), "given up for today");
    }

    #[test]
    fn the_thread_stops_on_shutdown() {
        // Review Focus 4: FR-SCH-003
        let r = rig("2026-10-06T09:00:00+03:00");
        let handle = r.sched.spawn(Duration::from_millis(20));
        let started = std::time::Instant::now();
        drop(handle);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    fn add_spor(r: &Rig) {
        // Sunday, Monday, Wednesday, Thursday, Friday at 20:00
        let days = ["sun", "mon", "wed", "thu", "fri"].map(|d| serde_json::json!({"day": d, "time": "20:00"}));
        r.sched
            .conn
            .execute(
                "INSERT INTO routine (routine_id, title, days_json, origin, created_at, updated_at) VALUES ('r1', 'Spor', ?1, 'extracted', 't', 't')",
                [serde_json::to_string(&days).unwrap()],
            )
            .unwrap();
    }

    fn status_on(r: &Rig, date: &str) -> String {
        r.sched.conn.query_row("SELECT status FROM task WHERE routine_id = 'r1' AND date = ?1", [date], |x| x.get(0)).unwrap()
    }

    fn open_dates(r: &Rig) -> Vec<String> {
        let mut stmt = r.sched.conn.prepare("SELECT date FROM task WHERE routine_id = 'r1' AND status = 'open' ORDER BY date").unwrap();
        stmt.query_map([], |x| x.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn changed_count(r: &Rig) -> usize {
        r.seen().iter().filter(|s| *s == "changed").count()
    }

    #[test]
    fn midnight_cancels_yesterdays_occurrence_and_opens_todays() {
        let mut r = rig("2026-10-26T23:59:00+03:00"); // Monday
        add_spor(&r);
        r.walk("2026-10-27T00:01:00+03:00");
        assert_eq!(status_on(&r, "2026-10-26"), "cancelled");
        r.walk("2026-10-28T00:01:00+03:00");
        assert_eq!(open_dates(&r), ["2026-10-28", "2026-10-29"]);
        assert!(changed_count(&r) >= 2, "the panel hears of each day change");
    }

    #[test]
    fn the_roll_runs_once_a_day_and_only_a_change_is_announced() {
        let mut r = rig("2026-10-26T09:00:00+03:00");
        add_spor(&r);
        r.at("2026-10-26T09:00:00+03:00");
        assert_eq!(changed_count(&r), 1, "first tick opens today's and the next");
        r.walk("2026-10-26T09:05:00+03:00");
        assert_eq!(changed_count(&r), 0, "same day: not rolled again");
    }

    #[test]
    fn days_spent_closed_do_not_flood_the_missed_list() {
        // rolled on Monday 26, the app opens on Friday 30 at 22:00
        let mut r = rig("2026-10-26T09:00:00+03:00");
        add_spor(&r);
        r.at("2026-10-26T09:00:00+03:00");
        r.seen();
        *r.clock.lock().unwrap() = at("2026-10-30T22:00:00+03:00");
        let mut fresh = Scheduler::new(
            r.vault.clone(),
            Connection::open(r._tmp.path().join(".data/pla.db")).unwrap(),
            Box::new(Seen::default()),
            Box::new(Probe(Arc::clone(&r.probe))),
            Box::new({
                let c = Arc::clone(&r.clock);
                move || *c.lock().unwrap()
            }),
        );
        fresh.tick();
        let titles: Vec<String> = fresh.pending().current(&fresh.conn).missed.into_iter().map(|m| m.title).collect();
        assert_eq!(titles, ["Spor"], "only today's 20:00, not Monday's or Wednesday's");
    }

    #[test]
    fn a_failing_roll_does_not_stop_reminders() {
        let mut r = rig("2026-10-26T09:00:00+03:00");
        r.remind("İlaç", "2026-10-26", "09:01");
        r.sched.conn.execute_batch("DROP TABLE routine").unwrap();
        r.walk("2026-10-26T09:01:10+03:00");
        assert_eq!(r.seen(), vec!["reminder İlaç"]);
    }
}
