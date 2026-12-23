//! The phone's side of `platform`: what the scheduler asks before it starts work by itself.
//! Compiled and tested everywhere; only Android uses it (`platform::current`).

use super::desktop::seconds_since_active;
use super::SystemProbe;

/// The phone's probe: idle time from the page's own touches, power from the given question
/// (`runtime::phone_charging`). `/sys/class/power_supply` is closed to apps on Android.
pub struct PhoneProbe<P: Fn() -> bool + Send>(pub P);

impl<P: Fn() -> bool + Send> SystemProbe for PhoneProbe<P> {
    fn idle_seconds(&self) -> u64 {
        seconds_since_active()
    }

    fn on_ac_power(&self) -> bool {
        (self.0)()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_is_on_power_only_when_the_plugin_says_so() {
        // MOB-BG-009: the desktop's probe says yes on every phone
        assert!(PhoneProbe(|| true).on_ac_power());
        assert!(!PhoneProbe(|| false).on_ac_power());
    }

    #[test]
    fn touching_the_page_restarts_the_phones_idle_time() {
        crate::platform::mark_user_active();
        assert_eq!(PhoneProbe(|| true).idle_seconds(), 0);
    }
}
