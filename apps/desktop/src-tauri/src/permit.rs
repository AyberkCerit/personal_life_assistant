//! When the worker may call the model (mobile spec §8.2, İK-19; mobile M3 plan, Task 3.3).
//!
//! On the phone the model works only while PLA is in front or its foreground service runs, and
//! never while the runtime policy (`runtime_policy.rs`) has paused it. Everything else the worker
//! does (syncing blocks, queuing) goes on; queued notes wait. A permit that closes mid-note stops
//! at the next block boundary, the same way a pause does. On the desktop the permit is always open.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::runtime_policy::PauseReason;
use crate::scheduler::IDLE_FOR_REPORT_SECS;

#[derive(Debug, Default)]
pub struct ModelPermit {
    /// The desktop: no presence rules, no blocks.
    always: bool,
    foreground: AtomicBool,
    service: AtomicBool,
    block: Mutex<Option<PauseReason>>,
    /// When PLA last went behind: the note being edited is queued only then (the page saves and
    /// queues on leaving), and Android still lets an app start its service a few seconds after.
    left_front: Mutex<Option<Instant>>,
}

/// After leaving the front Android allows a foreground service start for 5 s
/// (`fg_to_bg_fgs_grace_duration`); this keeps a margin.
pub const LEFT_FRONT_GRACE: Duration = Duration::from_secs(4);

impl ModelPermit {
    /// The desktop's: always open (behaviour as before the phone).
    pub fn always() -> Self {
        Self { always: true, ..Self::default() }
    }

    /// The phone's: closed until PLA comes to the front or its service starts.
    pub fn phone() -> Self {
        Self::default()
    }

    pub fn is_always(&self) -> bool {
        self.always
    }

    pub fn set_foreground(&self, on: bool) {
        self.set_foreground_at(on, Instant::now());
    }

    pub fn set_foreground_at(&self, on: bool, now: Instant) {
        let was = self.foreground.swap(on, Ordering::SeqCst);
        *self.left_front.lock().expect("permit lock") = if was && !on { Some(now) } else { None };
    }

    pub fn set_service(&self, on: bool) {
        self.service.store(on, Ordering::SeqCst);
    }

    pub fn service_running(&self) -> bool {
        self.service.load(Ordering::SeqCst)
    }

    /// Why model work is held back, set by the runtime policy (or `NoModel` by the worker).
    pub fn set_block(&self, reason: Option<PauseReason>) {
        if !self.always {
            *self.block.lock().expect("permit lock") = reason;
        }
    }

    pub fn block(&self) -> Option<PauseReason> {
        *self.block.lock().expect("permit lock")
    }

    /// Whether the model may be called now.
    pub fn allows(&self) -> bool {
        self.always || (self.block().is_none() && self.present())
    }

    /// Whether PLA is in front or its service runs, whatever else holds model work back.
    pub fn present(&self) -> bool {
        self.always || self.foreground.load(Ordering::SeqCst) || self.service_running()
    }

    /// Whether the phone should start its foreground service: PLA is in front (or just left), the service is not
    /// running, nothing holds model work back and an edit made here waits (MOB-BG-008). A note
    /// left this way is finished in the service when PLA goes to the background (MOB-BG-001), and so
    /// is the answer to a question.
    pub fn wants_service(&self, interactive_waiting: bool) -> bool {
        self.wants_service_at(interactive_waiting, Instant::now())
    }

    /// `wants_service` at `now`: in front, or gone behind less than `LEFT_FRONT_GRACE` ago.
    pub fn wants_service_at(&self, interactive_waiting: bool, now: Instant) -> bool {
        let left = *self.left_front.lock().expect("permit lock");
        let present = self.foreground.load(Ordering::SeqCst) || left.is_some_and(|t| now.saturating_duration_since(t) < LEFT_FRONT_GRACE);
        !self.always && interactive_waiting && present && !self.service_running() && self.block().is_none()
    }
}

/// Whether the phone may start model work nobody asked for (day summaries, memory inference, the
/// weekly report; MOB-BG-009): it charges, the permit `allows` model work, and either the foreground
/// `service` runs or PLA is in front untouched for a minute.
pub fn self_started_work_ok(charging: bool, allows: bool, service: bool, idle_seconds: u64) -> bool {
    charging && allows && (service || idle_seconds >= IDLE_FOR_REPORT_SECS)
}

/// The process's one permit, shared by the worker and the phone's entry points.
pub fn shared() -> Arc<ModelPermit> {
    static PERMIT: OnceLock<Arc<ModelPermit>> = OnceLock::new();
    Arc::clone(PERMIT.get_or_init(|| Arc::new(if cfg!(target_os = "android") { ModelPermit::phone() } else { ModelPermit::always() })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_permit_is_always_open() {
        let p = ModelPermit::always();
        p.set_block(Some(PauseReason::Hot));
        assert!(p.allows());
        assert!(!p.wants_service(true));
        if !cfg!(target_os = "android") {
            assert!(shared().allows());
        }
    }

    #[test]
    fn permit_is_closed_in_background_without_service() {
        let p = ModelPermit::phone();
        assert!(!p.allows());
        p.set_foreground(true);
        assert!(p.allows());
        p.set_foreground(false);
        p.set_service(true);
        assert!(p.allows(), "the service carries it in the background");
        p.set_block(Some(PauseReason::Hot));
        assert!(!p.allows(), "the policy wins over presence");
        assert!(p.present(), "held back, but not behind");
        p.set_block(None);
        assert!(p.allows());
    }

    #[test]
    fn the_service_is_wanted_only_in_front_for_this_devices_edits() {
        let p = ModelPermit::phone();
        assert!(!p.wants_service(true), "in the background no new service starts");
        p.set_foreground(true);
        assert!(!p.wants_service(false), "only outside changes: they wait");
        assert!(p.wants_service(true));
        p.set_service(true);
        assert!(!p.wants_service(true), "already running");
        p.set_service(false);
        p.set_block(Some(PauseReason::NoModel));
        assert!(!p.wants_service(true), "no service without a model");
    }

    #[test]
    fn the_service_is_still_wanted_just_after_leaving_the_front() {
        // the note being edited is queued as PLA goes behind; Android still allows the start then
        let p = ModelPermit::phone();
        let t = Instant::now();
        p.set_foreground_at(true, t);
        p.set_foreground_at(false, t);
        assert!(!p.allows(), "no model work in the background without the service");
        assert!(p.wants_service_at(true, t + Duration::from_secs(1)));
        assert!(!p.wants_service_at(true, t + LEFT_FRONT_GRACE), "too late: the note waits for the next time in front");
        p.set_foreground_at(false, t + Duration::from_secs(1));
        assert!(!p.wants_service_at(true, t + Duration::from_secs(1)), "a second 'behind' is no new leaving");
    }

    #[test]
    fn self_started_work_needs_charge_permit_and_quiet() {
        // MOB-BG-009: (charging, permit, service, idle seconds)
        for (charging, allows, service, idle, ok) in [
            (true, true, false, 60, true),
            (true, true, true, 0, true),
            (true, true, false, 59, false),
            (false, true, false, 600, false),
            (false, true, true, 600, false),
            (true, false, false, 600, false),
            (true, false, true, 600, false),
        ] {
            assert_eq!(self_started_work_ok(charging, allows, service, idle), ok, "{charging} {allows} {service} {idle}");
        }
    }
}
