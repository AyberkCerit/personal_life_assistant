//! PLA's Android runtime plugin (mobile spec §8.2, İK-19; mobile M3 plan, Task 3.5): starts
//! `PlaRuntimeService`, the `dataSync` foreground service that lets the model finish this device's
//! edits after PLA goes to the background. The service itself lives in the app (`gen/android`,
//! package `dev.ayberkcerit.pla.runtime`), since it talks to Rust through `Headless`; the Kotlin
//! side here is `android/src/main/java/RuntimePlugin.kt`. On other platforms it does nothing.

use serde::Deserialize;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

/// Whether Android let the service start.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServiceStart {
    pub started: bool,
}

#[cfg(target_os = "android")]
pub use android::RuntimeService;

#[cfg(target_os = "android")]
mod android {
    use super::ServiceStart;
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
