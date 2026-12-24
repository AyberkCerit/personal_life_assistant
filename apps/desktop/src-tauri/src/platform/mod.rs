//! What differs between the desktop and a phone, behind one surface: the scheduler's view of the
//! device (`SystemProbe`), where its alerts go (`Notifier`) and the vault watcher. The desktop side is
//! `desktop.rs`; the phone has its own probe (`phone.rs`).

pub mod desktop;
pub mod phone;

use pla_core::reminders::DueReminder;
use pla_core::report::Week;

pub use desktop::{available_ram_mb, mark_user_active, should_release, start_watcher, DesktopProbe};
pub use phone::PhoneProbe;

/// What the scheduler needs to know about the device: is the user away, is it on mains power.
pub trait SystemProbe: Send {
    fn idle_seconds(&self) -> u64;
    fn on_ac_power(&self) -> bool;
}

pub trait Notifier: Send {
    fn reminder(&self, reminder: &DueReminder);
    fn missed(&self, reminders: &[DueReminder]);
    fn problem(&self, message: &str);
    fn tasks_changed(&self);
    /// A backup ran (or failed), so the settings screen can refresh its status.
    fn backup_changed(&self) {}
    /// The daily maintenance window is open: the model may summarise past days (FR-MEM-006).
    /// `false` when it could not be passed on (no session yet, at start): the phone asks again.
    fn maintenance(&self) -> bool {
        false
    }
    /// `week`'s report is due and missing: the worker writes it (FR-SCH-007, -012). `false` when
    /// it could not be passed on (no session yet, at start): asked again on the next tick.
    fn weekly_report(&self, _week: Week) -> bool {
        false
    }
    /// Android (MOB-NTF-007): the reminders to ring for changed; the phone sets its alarm again.
    fn alarms_changed(&self, _alarms: &[crate::headless::Alarm]) {}
    /// These notifications are answered and go from the screen; a reminder's name is its task's id
    /// (on Android `alarm_cmds::notification_id` makes the number of it). `false` when nobody could take them away yet: asked again on the next tick.
    fn withdraw(&self, _names: &[String]) -> bool {
        true
    }
}

/// This device's probe.
pub fn current() -> Box<dyn SystemProbe> {
    if cfg!(target_os = "android") {
        Box::new(PhoneProbe(crate::runtime::phone_charging))
    } else {
        Box::new(DesktopProbe)
    }
}
