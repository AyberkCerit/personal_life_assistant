//! PLA's Android alarm plugin (mobile spec §10, İK-07): whether PLA may post notifications and set
//! exact alarms, the system screens that grant them, and a nudge for the app's receivers to set the
//! reminder alarms again. The receivers themselves live in the app (`gen/android`, package
//! `dev.ayberkcerit.pla.alarms`), since they start without the web view; the Kotlin side here is
//! `android/src/main/java/AlarmsPlugin.kt`. On other platforms the plugin registers and does nothing.

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

/// What the phone allows for reminders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmStatus {
    /// Notifications may be posted (`POST_NOTIFICATIONS`, MOB-NTF-005).
    pub notifications: bool,
    /// Exact alarms may be set (`SCHEDULE_EXACT_ALARM`); without it reminders come within a few
    /// minutes of their time (MOB-NTF-006).
    pub exact: bool,
}

#[cfg(target_os = "android")]
pub use android::Alarms;

#[cfg(target_os = "android")]
mod android {
    use super::AlarmStatus;
    use tauri::plugin::PluginHandle;
    use tauri::Runtime;

    /// The Kotlin plugin, kept in the app's state.
    pub struct Alarms<R: Runtime>(pub(crate) PluginHandle<R>);

    impl<R: Runtime> Alarms<R> {
        pub fn status(&self) -> Result<AlarmStatus, String> {
            self.0.run_mobile_plugin("alarmStatus", ()).map_err(|e| e.to_string())
        }

        /// Asks for notification permission (Android 13+) and returns the status once answered.
        /// Blocks until then: call it off the main thread.
        pub fn request_notifications(&self) -> Result<AlarmStatus, String> {
            self.0.run_mobile_plugin("requestNotifications", ()).map_err(|e| e.to_string())
        }

        /// Opens the system's exact-alarm screen for PLA and returns the status once the user is back.
        pub fn open_exact_settings(&self) -> Result<AlarmStatus, String> {
            self.0.run_mobile_plugin("openExactAlarmSettings", ()).map_err(|e| e.to_string())
        }

        /// The reminders changed: the app's receiver sets the next alarm again.
        pub fn rearm(&self) -> Result<(), String> {
            self.0.run_mobile_plugin::<serde::de::IgnoredAny>("rearm", ()).map(drop).map_err(|e| e.to_string())
        }
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("pla-android-alarms")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let handle = _api.register_android_plugin("dev.ayberkcerit.pla.alarms.plugin", "AlarmsPlugin")?;
                _app.manage(Alarms(handle));
            }
            Ok(())
        })
        .build()
}
