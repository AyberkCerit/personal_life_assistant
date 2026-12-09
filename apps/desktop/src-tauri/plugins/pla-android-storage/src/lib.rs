//! PLA's Android storage plugin (mobile spec §6.2, İK-05): whether PLA holds all-files access, the
//! folders a vault may live in, and the system screen that grants the access. The Kotlin side is
//! `android/src/main/java/StoragePlugin.kt`; on other platforms the plugin registers and does nothing.
//! It also keeps what the activity was opened with (shares, shortcuts) until the page takes it.

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

/// What the phone allows and where the two storage modes put the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageStatus {
    /// `MANAGE_EXTERNAL_STORAGE` is granted (Device mode works).
    pub all_files: bool,
    /// The shared `Documents` folder (Device mode).
    pub documents_dir: String,
    /// PLA's own folder on shared storage, removed with the app (App mode). Empty when the phone
    /// has no shared storage mounted.
    pub app_dir: String,
}

/// What the activity was opened with (MOB-CAP-001…003): `kind` is `share` (with `text` and, when
/// known, the sharing app's name in `source`), `today` or `new` (the launcher shortcuts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}

#[cfg(target_os = "android")]
pub use android::Storage;

#[cfg(target_os = "android")]
mod android {
    use super::{Capture, StorageStatus};
    use tauri::plugin::PluginHandle;
    use tauri::Runtime;

    /// The Kotlin plugin, kept in the app's state.
    pub struct Storage<R: Runtime>(pub(crate) PluginHandle<R>);

    impl<R: Runtime> Storage<R> {
        pub fn status(&self) -> Result<StorageStatus, String> {
            self.0.run_mobile_plugin("storageStatus", ()).map_err(|e| e.to_string())
        }

        /// Opens the system's all-files access screen for PLA and returns the status once the user
        /// is back. Blocks until then: call it off the main thread.
        pub fn request_all_files(&self) -> Result<StorageStatus, String> {
            self.0.run_mobile_plugin("requestAllFiles", ()).map_err(|e| e.to_string())
        }

        /// The shares and shortcuts that arrived since the last call, oldest first.
        pub fn take_captures(&self) -> Result<Vec<Capture>, String> {
            #[derive(serde::Deserialize)]
            struct Taken {
                captures: Vec<Capture>,
            }
            self.0.run_mobile_plugin::<Taken>("takeCaptures", ()).map(|t| t.captures).map_err(|e| e.to_string())
        }
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("pla-android-storage")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                use tauri::Manager;
                let handle = _api.register_android_plugin("dev.ayberkcerit.pla.storage", "StoragePlugin")?;
                _app.manage(Storage(handle));
            }
            Ok(())
        })
        .build()
}
