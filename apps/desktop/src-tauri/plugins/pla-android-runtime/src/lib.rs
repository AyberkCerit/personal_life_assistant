//! PLA's Android runtime plugin (mobile spec §8.2, İK-19; mobile M3 plan, Task 3.5): starts
//! `PlaRuntimeService`, the `dataSync` foreground service that lets the model finish this device's
//! edits after PLA goes to the background. The service itself lives in the app (`gen/android`,
//! package `dev.ayberkcerit.pla.runtime`), since it talks to Rust through `Headless`; the Kotlin
//! side here is `android/src/main/java/RuntimePlugin.kt`. On other platforms it does nothing.
//! It also hands a `mailto:` draft to the user's mail app (Task 3.9): the WebView itself cannot,
//! and reads whether the network is metered for the model download (Task 3.2)
//! and whether the phone charges (M6 Task 6.1).

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

#[derive(Serialize)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
struct MailArgs<'a> {
    url: &'a str,
}

/// The active network (mobile M3 Task 3.2): none, or whether it is metered (cellular, a hotspot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct NetworkStatus {
    pub connected: bool,
    pub metered: bool,
}

/// The battery (mobile M6 Task 6.1): work PLA starts by itself waits for the charger (MOB-BG-009).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct PowerStatus {
    pub charging: bool,
    pub battery_pct: u8,
}

/// Whether a mail app took the draft.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MailOpen {
    pub opened: bool,
}

/// Whether Android let the service start.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServiceStart {
    pub started: bool,
}

#[cfg(target_os = "android")]
pub use android::RuntimeService;

#[cfg(target_os = "android")]
mod android {
    use super::{MailOpen, NetworkStatus, PowerStatus, ServiceStart};
    use tauri::plugin::PluginHandle;
    use tauri::Runtime;

    /// The Kotlin plugin, kept in the app's state.
    pub struct RuntimeService<R: Runtime>(pub(crate) PluginHandle<R>);

    impl<R: Runtime> RuntimeService<R> {
        /// Starts the foreground service. `started: false` when Android refused it
        /// (`ForegroundServiceStartNotAllowedException`, MOB-BG-006): the work stays queued.
        pub fn start(&self) -> Result<ServiceStart, String> {
            self.0.run_mobile_plugin("startService", ()).map_err(|e| e.to_string())
        }

        /// `ConnectivityManager`'s active network (MOB-MDL-003).
        pub fn network_status(&self) -> Result<NetworkStatus, String> {
            self.0.run_mobile_plugin("networkStatus", ()).map_err(|e| e.to_string())
        }

        /// Whether a charger is connected, and the battery level (MOB-BG-009).
        pub fn power_status(&self) -> Result<PowerStatus, String> {
            self.0.run_mobile_plugin("powerStatus", ()).map_err(|e| e.to_string())
        }

        /// Opens a `mailto:` draft in the user's mail app; `opened: false` when there is none.
        pub fn open_mail(&self, url: &str) -> Result<MailOpen, String> {
            self.0.run_mobile_plugin("openMail", super::MailArgs { url }).map_err(|e| e.to_string())
        }
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("pla-android-runtime")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let handle = _api.register_android_plugin("dev.ayberkcerit.pla.runtime.plugin", "RuntimePlugin")?;
                _app.manage(RuntimeService(handle));
            }
            Ok(())
        })
        .build()
}
