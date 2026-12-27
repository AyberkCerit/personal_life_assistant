//! The phone's foreground service as the Rust side sees it (mobile spec §8.2, MOB-BG-001, -003,
//! -006, -007, -008; mobile M3 plan, Task 3.5). `PlaRuntimeService` (Kotlin) starts when the worker
//! asks for it (`runtime-wanted`), reads the device every few seconds and stops when told to.
//! Here: what each of those means for the model permit, and when the service is done.
//!
//! Any pause the runtime policy decides ends the service: the work stays queued for the next
//! session (an idle service would only spend the daily foreground-service time). Blocks a session
//! set are cleared when it ends, so a phone that was hot in the background does not hold model work
//! back once PLA is in front again; `NoModel` stays until a model is set up, `UserStopped` until PLA
//! comes to the front.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::permit::ModelPermit;
use crate::runtime_policy::{Decision, DeviceState, PauseReason, Policy, Prefs};
use pla_core::models::device_class::DeviceClass;

/// Why the service stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The notification's Stop: no model work until PLA is in front again.
    User,
    /// Android's daily foreground-service time ran out (`onTimeout`, MOB-BG-007).
    Timeout,
    /// The queue is done, or the policy paused it: the service stops itself.
    Done,
}

impl StopReason {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "user" => Some(StopReason::User),
            "timeout" => Some(StopReason::Timeout),
            "done" => Some(StopReason::Done),
            _ => None,
        }
    }
}

/// What the service hears after each reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuntimeProgress {
    pub queued_notes: usize,
    pub busy: bool,
    pub paused: Option<PauseReason>,
    /// Stop the service: nothing left, or paused.
    pub finished: bool,
}

/// What the worker has left: notes queued, whether one is being read now, and whether a question
/// is being answered.
#[derive(Debug, Clone, Copy, Default)]
pub struct Work {
    pub queued: usize,
    pub busy: bool,
    pub asking: bool,
}

impl Work {
    /// While background AI is paused the notes wait for the user, not for this session (a question
    /// starts it then too): they must not keep it going.
    pub fn of(status: &crate::worker::WorkerStatus, asking: bool) -> Self {
        Self { queued: if status.paused { 0 } else { status.queued }, busy: status.busy, asking }
    }
}

/// One service session at a time: when it started, and the policy's memory of the last headroom.
#[derive(Debug, Default)]
pub struct ServiceSession {
    started: Option<Instant>,
    policy: Policy,
    /// Whether the phone charged at this session's latest reading.
    charging: Option<bool>,
}

impl ServiceSession {
    /// The service is in the foreground: model work may go on in the background.
    pub fn started(&mut self, permit: &ModelPermit, now: Instant) {
        self.started = Some(now);
        self.policy = Policy::default();
        self.charging = None;
        clear_session_blocks(permit);
        permit.set_service(true);
    }

    /// A reading: applies the policy to the permit and says whether the service is done. The policy
    /// holds back the notes only: a question the user asked is answered first, as in front.
    pub fn reading(&mut self, permit: &ModelPermit, s: &DeviceState, class: DeviceClass, prefs: Prefs, work: Work, now: Instant) -> RuntimeProgress {
        let Work { queued, busy, asking } = work;
        self.charging = self.started.map(|_| s.charging); // a reading may land just after the stop
        let elapsed = self.started.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        let paused = match self.policy.decide(s, class, prefs, elapsed) {
            Decision::Pause(reason) => Some(reason),
            Decision::Run { .. } => None,
        };
        if permit.block() != Some(PauseReason::NoModel) {
            permit.set_block(paused);
        }
        let paused = permit.block();
        RuntimeProgress { queued_notes: queued, busy, paused, finished: !asking && (paused.is_some() || (queued == 0 && !busy)) }
    }

    /// The running service's latest word on the charger; `None` without a service or a reading yet.
    pub fn charging(&self) -> Option<bool> {
        self.charging
    }

    /// The service is going away: the permit no longer counts on it.
    pub fn stopped(&mut self, permit: &ModelPermit, why: StopReason) {
        self.started = None;
        self.charging = None;
        permit.set_service(false);
        clear_session_blocks(permit);
        if why == StopReason::User {
            permit.set_block(Some(PauseReason::UserStopped));
        }
    }
}

/// Clears what a service session's policy set; `NoModel` and `UserStopped` outlive it.
fn clear_session_blocks(permit: &ModelPermit) {
    if !matches!(permit.block(), None | Some(PauseReason::NoModel) | Some(PauseReason::UserStopped)) {
        permit.set_block(None);
    }
}

/// PLA came to the front: a Stop from the notification no longer holds.
pub fn came_to_front(permit: &ModelPermit) {
    if permit.block() == Some(PauseReason::UserStopped) {
        permit.set_block(None);
    }
}

/// Asks Android to start `PlaRuntimeService` (the worker calls this, `ModelPermit::wants_service`).
/// A refusal leaves the queue as it is (MOB-BG-006); the worker asks again on its next run while
/// PLA is in front. Off Android there is no service.
pub fn start_service() {
    #[cfg(target_os = "android")]
    if let Some(app) = crate::session::ui() {
        use tauri::Manager;
        let Some(service) = app.try_state::<pla_android_runtime::RuntimeService<tauri::Wry>>() else { return };
        match service.start() {
            Ok(s) if s.started => {}
            Ok(_) => crate::applog::error("the foreground service was not allowed to start; the notes wait"),
            Err(e) => crate::applog::error(&format!("starting the foreground service failed: {e}")),
        }
    }
}

/// Whether the phone charges (`PhoneProbe`): the running service read it a few seconds ago and may
/// have no window; otherwise the plugin is asked, which waits for Kotlin. When neither answers the
/// phone counts as not charging, so nothing starts by itself (MOB-BG-009).
pub fn phone_charging() -> bool {
    let read = shared().lock().expect("runtime lock").charging(); // unlocked before Kotlin is asked
    read.or_else(ask_plugin_charging).unwrap_or(false)
}

#[cfg(target_os = "android")]
fn ask_plugin_charging() -> Option<bool> {
    use tauri::Manager;
    let service = crate::session::ui()?.try_state::<pla_android_runtime::RuntimeService<tauri::Wry>>()?;
    service.power_status().ok().map(|p| p.charging)
}

#[cfg(not(target_os = "android"))]
fn ask_plugin_charging() -> Option<bool> {
    None
}

/// The process's one service session.
pub fn shared() -> &'static Mutex<ServiceSession> {
    static SESSION: Mutex<ServiceSession> = Mutex::new(ServiceSession { started: None, policy: Policy::new(), charging: None });
    &SESSION
}

#[cfg(test)]
mod tests {
    use super::*;

    const COOL: DeviceState = DeviceState { headroom: Some(0.4), thermal_status: 0, battery_pct: 80, charging: false };

    fn phone_in_background() -> ModelPermit {
        let p = ModelPermit::phone();
        p.set_foreground(false);
        p
    }

    fn read(s: &mut ServiceSession, p: &ModelPermit, d: DeviceState, queued: usize, at: Instant) -> RuntimeProgress {
        s.reading(p, &d, DeviceClass::Full, Prefs::default(), Work { queued, ..Work::default() }, at)
    }

    #[test]
    fn service_start_opens_the_permit_in_background() {
        let p = phone_in_background();
        assert!(!p.allows());
        let mut s = ServiceSession::default();
        s.started(&p, Instant::now());
        assert!(p.allows());
        assert!(!p.wants_service(true), "already running");
    }

    #[test]
    fn timeout_closes_the_permit() {
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        s.started(&p, Instant::now());
        s.stopped(&p, StopReason::Timeout);
        assert!(!p.allows(), "the worker stops at the next block (worker tests)");
        assert_eq!(p.block(), None, "the queue waits for the next session, nothing held back");
    }

    #[test]
    fn refused_service_start_keeps_the_queue_for_the_next_time_in_front() {
        // ForegroundServiceStartNotAllowedException: `started` never runs (MOB-BG-006)
        let p = ModelPermit::phone();
        p.set_foreground(true);
        p.set_foreground(false);
        assert!(!p.allows());
        p.set_foreground(true);
        assert!(p.wants_service(true), "asked again when PLA is in front again");
    }

    #[test]
    fn an_empty_queue_finishes_the_session() {
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        let t = Instant::now();
        s.started(&p, t);
        assert!(!read(&mut s, &p, COOL, 2, t).finished);
        let busy = s.reading(&p, &COOL, DeviceClass::Full, Prefs::default(), Work { busy: true, ..Work::default() }, t);
        assert!(!busy.finished, "the last note is still being read");
        assert!(read(&mut s, &p, COOL, 0, t).finished);
    }

    #[test]
    fn a_hot_phone_ends_the_session_and_the_block_goes_with_it() {
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        let t = Instant::now();
        s.started(&p, t);
        let hot = read(&mut s, &p, DeviceState { headroom: Some(0.97), ..COOL }, 3, t);
        assert_eq!((hot.paused, hot.finished), (Some(PauseReason::Hot), true));
        assert!(!p.allows(), "the running block is the last one");
        s.stopped(&p, StopReason::Done);
        p.set_foreground(true);
        assert!(p.allows(), "in front again, the old reading holds nothing back");
    }

    #[test]
    fn ten_minutes_end_the_session() {
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        let t = Instant::now();
        s.started(&p, t);
        assert!(!read(&mut s, &p, COOL, 5, t + Duration::from_secs(599)).finished);
        let late = read(&mut s, &p, COOL, 5, t + Duration::from_secs(600));
        assert_eq!((late.paused, late.finished), (Some(PauseReason::SessionLimit), true));
    }

    #[test]
    fn a_question_is_answered_before_the_session_ends() {
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        let t = Instant::now();
        s.started(&p, t);
        let mut read_asking = |d: DeviceState, asking: bool| s.reading(&p, &d, DeviceClass::Full, Prefs::default(), Work { asking, ..Work::default() }, t);
        assert!(!read_asking(COOL, true).finished, "no notes wait, but the question does");
        let hot = read_asking(DeviceState { headroom: Some(0.97), ..COOL }, true);
        assert_eq!((hot.paused, hot.finished), (Some(PauseReason::Hot), false), "the heat holds back the notes only");
        assert!(read_asking(COOL, false).finished);
    }

    #[test]
    fn notes_held_by_the_users_pause_do_not_keep_the_session() {
        // seen on the phone: a question left behind started the service, and 64 paused notes held it for minutes
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        let t = Instant::now();
        s.started(&p, t);
        let mut status =
            crate::worker::WorkerStatus { queued: 64, model: crate::worker::ModelState::Off, busy: false, last_error: None, added: 0, paused: true };
        let mut done =
            |status: &crate::worker::WorkerStatus, asking| s.reading(&p, &COOL, DeviceClass::Full, Prefs::default(), Work::of(status, asking), t).finished;
        assert!(!done(&status, true), "the question comes first");
        assert!(done(&status, false));
        status.paused = false;
        assert!(!done(&status, false), "not paused, the notes are read");
    }

    #[test]
    fn a_user_stop_holds_until_pla_is_in_front() {
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        s.started(&p, Instant::now());
        s.stopped(&p, StopReason::User);
        p.set_foreground(true);
        assert!(!p.allows(), "Stop means stop, even if the page wakes briefly");
        assert!(!p.wants_service(true));
        came_to_front(&p);
        assert!(p.allows());
    }

    #[test]
    fn a_missing_model_outlives_the_session() {
        let p = phone_in_background();
        p.set_block(Some(PauseReason::NoModel));
        let mut s = ServiceSession::default();
        let t = Instant::now();
        s.started(&p, t);
        let r = read(&mut s, &p, COOL, 1, t);
        assert_eq!((r.paused, r.finished), (Some(PauseReason::NoModel), true));
        s.stopped(&p, StopReason::Done);
        came_to_front(&p);
        assert_eq!(p.block(), Some(PauseReason::NoModel));
    }

    #[test]
    fn stop_reasons_parse_from_the_service() {
        assert_eq!(StopReason::parse("user"), Some(StopReason::User));
        assert_eq!(StopReason::parse("timeout"), Some(StopReason::Timeout));
        assert_eq!(StopReason::parse("done"), Some(StopReason::Done));
        assert_eq!(StopReason::parse("?"), None);
    }

    #[test]
    fn the_running_service_says_whether_the_phone_charges() {
        let p = phone_in_background();
        let mut s = ServiceSession::default();
        let t = Instant::now();
        s.started(&p, t);
        assert_eq!(s.charging(), None, "no reading yet");
        read(&mut s, &p, DeviceState { charging: true, ..COOL }, 1, t);
        assert_eq!(s.charging(), Some(true));
        read(&mut s, &p, COOL, 1, t);
        assert_eq!(s.charging(), Some(false), "the latest reading counts");
        s.stopped(&p, StopReason::Done);
        assert_eq!(s.charging(), None, "an ended session's reading is old");
        read(&mut s, &p, DeviceState { charging: true, ..COOL }, 1, t);
        assert_eq!(s.charging(), None, "nor does one that lands after the stop count");
    }

    #[test]
    fn a_phone_nobody_can_ask_is_not_charging() {
        // no service session and no window in the tests, as in a headless process
        assert!(!phone_charging());
    }
}
