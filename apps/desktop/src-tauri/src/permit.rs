//! When the worker may call the model (mobile spec §8.2, İK-19; mobile M3 plan, Task 3.3).
//!
//! On the phone the model works only while PLA is in front or its foreground service runs, and
//! never while the runtime policy (`runtime_policy.rs`) has paused it. Everything else the worker
//! does (syncing blocks, queuing) goes on; queued notes wait. A permit that closes mid-note stops
//! at the next block boundary, the same way a pause does. On the desktop the permit is always open.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::runtime_policy::PauseReason;

#[derive(Debug, Default)]
pub struct ModelPermit {
    /// The desktop: no presence rules, no blocks.
    always: bool,
    foreground: AtomicBool,
    service: AtomicBool,
    block: Mutex<Option<PauseReason>>,
}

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
        self.foreground.store(on, Ordering::SeqCst);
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
        self.always || (self.block().is_none() && (self.foreground.load(Ordering::SeqCst) || self.service_running()))
    }

    /// Whether the phone should start its foreground service: PLA is in front, the service is not
    /// running, nothing holds model work back and an edit made here waits (MOB-BG-008). A note
    /// left this way is finished in the service when PLA goes to the background (MOB-BG-001).
    pub fn wants_service(&self, interactive_waiting: bool) -> bool {
        !self.always && interactive_waiting && self.foreground.load(Ordering::SeqCst) && !self.service_running() && self.block().is_none()
    }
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
}
