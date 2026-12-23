//! When the phone may run the model (mobile spec §8.2, MOB-BG-002, -003, -005, MOB-MDL-009,
//! NFR-MOB-PWR-002). Pure: the foreground service reads the device every 10–15 s and asks
//! `Policy::decide`; the answer opens or closes the model permit (mobile M3 plan, Task 3.4).
//!
//! A pause takes effect at the next block boundary: a block the model is working on finishes. A
//! warm phone runs on fewer threads from the next model start; the running server is not restarted
//! (loading Q4_0 takes ~47 s on the reference phone; plan decision 2).

use std::time::Duration;

use pla_core::models::device_class::DeviceClass;
use serde::{Deserialize, Serialize};

/// Headroom (10 s forecast) at which model work stops.
pub const HOT_HEADROOM: f32 = 0.95;
/// Headroom at which the next model start uses fewer threads.
pub const WARM_HEADROOM: f32 = 0.85;
/// `PowerManager.THERMAL_STATUS_SEVERE`: stops model work whatever the headroom says.
pub const THERMAL_SEVERE: u8 = 3;
/// Below this battery level, and not charging, no model work.
pub const LOW_BATTERY_PCT: u8 = 20;
/// One background extraction session at most (MOB-BG-003).
pub const SESSION_LIMIT: Duration = Duration::from_secs(10 * 60);
/// Model threads on the phone (İK-15) and when it is warm.
pub const FULL_THREADS: u32 = 6;
pub const WARM_THREADS: u32 = 4;

/// What the service reads from Android.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct DeviceState {
    /// `PowerManager.getThermalHeadroom(10)`; `None` when it returned NaN (asked too often).
    pub headroom: Option<f32>,
    /// `PowerManager.getCurrentThermalStatus()`; some phones always say NONE, so headroom leads.
    pub thermal_status: u8,
    pub battery_pct: u8,
    pub charging: bool,
}

/// Why model work is not running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    Hot,
    LowBattery,
    /// "Only while charging" is on, or a class B phone tries AI anyway (MOB-MDL-009).
    NotCharging,
    SessionLimit,
    NoModel,
    UserStopped,
    /// Class C, or class B without "try anyway".
    AiOff,
}

impl PauseReason {
    /// For the log and the queue's record of what stopped a run, never for the screen.
    pub fn for_the_log(self) -> &'static str {
        match self {
            PauseReason::Hot => "the phone is too hot",
            PauseReason::LowBattery => "the phone's battery is low",
            PauseReason::NotCharging => "the phone is not charging",
            PauseReason::SessionLimit => "the background session was long enough",
            PauseReason::NoModel => "the model file is gone",
            PauseReason::UserStopped => "stopped from the notification",
            PauseReason::AiOff => "this phone runs no model",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Run { threads: u32 },
    Pause(PauseReason),
}

/// The user's choices that bear on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Prefs {
    /// MOB-BG-005 "Only while charging".
    pub only_while_charging: bool,
    /// MOB-MDL-009 "Try anyway" on a class B phone.
    pub try_anyway: bool,
}

/// Remembers the last headroom, for the readings that come back NaN.
#[derive(Debug, Default)]
pub struct Policy {
    last_headroom: Option<f32>,
}

impl Policy {
    /// A policy that has seen no reading yet (usable in a `static`).
    pub const fn new() -> Self {
        Self { last_headroom: None }
    }

    pub fn decide(&mut self, s: &DeviceState, class: DeviceClass, prefs: Prefs, session_elapsed: Duration) -> Decision {
        if let Some(h) = s.headroom.filter(|h| !h.is_nan()) {
            self.last_headroom = Some(h);
        }
        let headroom = self.last_headroom.unwrap_or(0.0);
        let charging_only = match class {
            DeviceClass::NoAi => return Decision::Pause(PauseReason::AiOff),
            DeviceClass::Limited if !prefs.try_anyway => return Decision::Pause(PauseReason::AiOff),
            DeviceClass::Limited => true,
            DeviceClass::Full => prefs.only_while_charging,
        };
        if headroom >= HOT_HEADROOM || s.thermal_status >= THERMAL_SEVERE {
            Decision::Pause(PauseReason::Hot)
        } else if charging_only && !s.charging {
            Decision::Pause(PauseReason::NotCharging)
        } else if s.battery_pct < LOW_BATTERY_PCT && !s.charging {
            Decision::Pause(PauseReason::LowBattery)
        } else if session_elapsed >= SESSION_LIMIT {
            Decision::Pause(PauseReason::SessionLimit)
        } else if headroom >= WARM_HEADROOM {
            Decision::Run { threads: WARM_THREADS }
        } else {
            Decision::Run { threads: FULL_THREADS }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COOL: DeviceState = DeviceState { headroom: Some(0.4), thermal_status: 0, battery_pct: 80, charging: false };
    const START: Duration = Duration::ZERO;

    fn decide(s: DeviceState) -> Decision {
        Policy::default().decide(&s, DeviceClass::Full, Prefs::default(), START)
    }

    #[test]
    fn a_cool_phone_runs_on_six_threads() {
        assert_eq!(decide(COOL), Decision::Run { threads: 6 });
    }

    #[test]
    fn hot_headroom_pauses() {
        assert_eq!(decide(DeviceState { headroom: Some(0.95), ..COOL }), Decision::Pause(PauseReason::Hot));
    }

    #[test]
    fn severe_status_pauses_even_with_low_headroom() {
        assert_eq!(decide(DeviceState { headroom: Some(0.5), thermal_status: 3, ..COOL }), Decision::Pause(PauseReason::Hot));
    }

    #[test]
    fn warm_headroom_reduces_threads() {
        assert_eq!(decide(DeviceState { headroom: Some(0.85), ..COOL }), Decision::Run { threads: 4 });
    }

    #[test]
    fn nan_headroom_reuses_the_last_value() {
        let mut p = Policy::default();
        assert_eq!(p.decide(&DeviceState { headroom: Some(0.96), ..COOL }, DeviceClass::Full, Prefs::default(), START), Decision::Pause(PauseReason::Hot));
        assert_eq!(p.decide(&DeviceState { headroom: None, ..COOL }, DeviceClass::Full, Prefs::default(), START), Decision::Pause(PauseReason::Hot));
        assert_eq!(p.decide(&DeviceState { headroom: Some(f32::NAN), ..COOL }, DeviceClass::Full, Prefs::default(), START), Decision::Pause(PauseReason::Hot));
    }

    #[test]
    fn unplugged_below_twenty_percent_pauses_and_plugging_in_resumes() {
        let low = DeviceState { battery_pct: 19, ..COOL };
        let mut p = Policy::default();
        assert_eq!(p.decide(&low, DeviceClass::Full, Prefs::default(), START), Decision::Pause(PauseReason::LowBattery));
        assert_eq!(p.decide(&DeviceState { charging: true, ..low }, DeviceClass::Full, Prefs::default(), START), Decision::Run { threads: 6 });
        assert_eq!(decide(DeviceState { battery_pct: 20, ..COOL }), Decision::Run { threads: 6 }, "20% itself still runs");
    }

    #[test]
    fn session_stops_after_ten_minutes() {
        let mut p = Policy::default();
        assert_eq!(p.decide(&COOL, DeviceClass::Full, Prefs::default(), Duration::from_secs(599)), Decision::Run { threads: 6 });
        assert_eq!(p.decide(&COOL, DeviceClass::Full, Prefs::default(), SESSION_LIMIT), Decision::Pause(PauseReason::SessionLimit));
    }

    #[test]
    fn only_while_charging_pauses_on_battery() {
        let prefs = Prefs { only_while_charging: true, ..Prefs::default() };
        let mut p = Policy::default();
        assert_eq!(p.decide(&COOL, DeviceClass::Full, prefs, START), Decision::Pause(PauseReason::NotCharging));
        assert_eq!(p.decide(&DeviceState { charging: true, ..COOL }, DeviceClass::Full, prefs, START), Decision::Run { threads: 6 });
    }

    #[test]
    fn class_b_try_anyway_runs_only_while_charging() {
        let mut p = Policy::default();
        assert_eq!(p.decide(&COOL, DeviceClass::Limited, Prefs::default(), START), Decision::Pause(PauseReason::AiOff), "AI starts off");
        let anyway = Prefs { try_anyway: true, ..Prefs::default() };
        assert_eq!(p.decide(&COOL, DeviceClass::Limited, anyway, START), Decision::Pause(PauseReason::NotCharging));
        assert_eq!(p.decide(&DeviceState { charging: true, ..COOL }, DeviceClass::Limited, anyway, START), Decision::Run { threads: 6 });
    }

    #[test]
    fn class_c_never_runs() {
        let all = Prefs { only_while_charging: false, try_anyway: true };
        let charging = DeviceState { charging: true, ..COOL };
        assert_eq!(Policy::default().decide(&charging, DeviceClass::NoAi, all, START), Decision::Pause(PauseReason::AiOff));
    }

    #[test]
    fn heat_is_reported_before_a_flat_battery() {
        // both hold: the user hears the reason that will not go away by plugging in
        let hot_and_low = DeviceState { headroom: Some(0.97), battery_pct: 10, ..COOL };
        assert_eq!(decide(hot_and_low), Decision::Pause(PauseReason::Hot));
    }
}
