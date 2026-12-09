//! Where the vault lives on a phone (mobile spec §6.2, İK-05; MOB-VLT-001, -005). Two modes, both
//! plain folders read with `std::fs`: Device (the shared Documents folder, needs all-files access)
//! and App (PLA's own folder on shared storage, removed with the app). `pla.db`, `cache.db` and the
//! models stay in the private data folder in both. The path rules here compile and are tested on
//! every platform; the commands only do something on Android, through `pla-android-storage`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::commands::{AppState, VaultInfo};
use crate::errors::own_code;

pub use pla_android_storage::StorageStatus;

/// The vault's name when the user keeps the suggestion (same as the desktop's, FR-SET-004).
pub const DEFAULT_VAULT_NAME: &str = "PLA Vault";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageMode {
    /// `Documents/<name>`: other apps (Obsidian, Syncthing) see it; needs all-files access.
    Device,
    /// `<app_dir>/<name>`: only PLA sees it; deleted when PLA is uninstalled.
    App,
}

/// The vault folder for `mode`.
pub fn vault_dir(mode: StorageMode, documents_dir: &Path, app_dir: &Path, name: &str) -> PathBuf {
    match mode {
        StorageMode::Device => documents_dir.join(name),
        StorageMode::App => app_dir.join(name),
    }
}

/// A folder name as typed: trimmed, and refused when it would leave the chosen folder or hide
/// itself (`a/b`, `..`, `.notes`). Empty means the default.
pub fn vault_name(input: &str) -> Option<String> {
    let name = input.trim();
    if name.is_empty() {
        return Some(DEFAULT_VAULT_NAME.into());
    }
    if name.starts_with('.') || name.contains(['/', '\\', '\0']) {
        return None;
    }
    Some(name.into())
}

#[cfg(target_os = "android")]
fn storage(app: &AppHandle) -> Result<tauri::State<'_, pla_android_storage::Storage<tauri::Wry>>, String> {
    use tauri::Manager;
    app.try_state::<pla_android_storage::Storage<tauri::Wry>>().ok_or_else(|| own_code("storage_plugin", "", ""))
}

/// What the phone allows now, and the two folders the vault may go in.
#[tauri::command]
pub fn mobile_storage_status(app: AppHandle) -> Result<StorageStatus, String> {
    #[cfg(target_os = "android")]
    return storage(&app)?.status();
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err(own_code("android_only", "", ""))
    }
}

/// Opens the system's all-files access screen; returns the status once the user is back. Async:
/// the call waits on the user, so it must not hold the main thread.
#[tauri::command(async)]
pub fn mobile_request_all_files(app: AppHandle) -> Result<StorageStatus, String> {
    #[cfg(target_os = "android")]
    return storage(&app)?.request_all_files();
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err(own_code("android_only", "", ""))
    }
}

/// The phone wizard's vault step: the folder for `mode` and `name`, prepared and opened the way
/// the desktop's `setup_vault` does it (welcome note in a new vault, existing notes untouched).
#[tauri::command(async)]
pub fn mobile_setup_vault(app: AppHandle, state: State<AppState>, mode: StorageMode, name: String, lang: String) -> Result<VaultInfo, String> {
    let name = vault_name(&name).ok_or_else(|| own_code("bad_name", &name, ""))?;
    let status = mobile_storage_status(app.clone())?;
    if mode == StorageMode::Device && !status.all_files {
        return Err(own_code("needs_permission", &status.documents_dir, ""));
    }
    if mode == StorageMode::App && status.app_dir.is_empty() {
        return Err(own_code("no_app_storage", "", ""));
    }
    let path = vault_dir(mode, Path::new(&status.documents_dir), Path::new(&status.app_dir), &name);
    crate::commands::setup_vault_at(&app, &state, &path, &lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    // the folders a Galaxy S25 FE reports (Environment, Context.getExternalFilesDir, Context.getDataDir)
    const DOCUMENTS: &str = "/storage/emulated/0/Documents";
    const APP_DIR: &str = "/storage/emulated/0/Android/data/dev.ayberkcerit.pla/files";
    const DATA_DIR: &str = "/data/user/0/dev.ayberkcerit.pla";

    #[test]
    fn device_mode_puts_the_vault_under_documents() {
        let dir = vault_dir(StorageMode::Device, Path::new(DOCUMENTS), Path::new(APP_DIR), DEFAULT_VAULT_NAME);
        assert_eq!(dir, Path::new("/storage/emulated/0/Documents/PLA Vault"));
    }

    #[test]
    fn app_mode_puts_the_vault_under_the_app_dir() {
        let dir = vault_dir(StorageMode::App, Path::new(DOCUMENTS), Path::new(APP_DIR), "Notlar");
        assert_eq!(dir, Path::new(APP_DIR).join("Notlar"));
    }

    #[test]
    fn vault_dir_never_lands_in_the_data_dir_of_pla_db() {
        // MOB-VLT-005: APPDATA (pla.db, cache.db, models) is the private data folder (lib.rs setup)
        let roots = [PathBuf::from(DATA_DIR)];
        for mode in [StorageMode::Device, StorageMode::App] {
            for name in [DEFAULT_VAULT_NAME, "Notlar", "ığşçöü İ"] {
                let dir = vault_dir(mode, Path::new(DOCUMENTS), Path::new(APP_DIR), &vault_name(name).unwrap());
                assert!(!pla_core::vault::inside_app_data(&dir, &roots), "{}", dir.display());
            }
        }
    }

    #[test]
    fn a_vault_name_cannot_leave_its_folder() {
        assert_eq!(vault_name("  ").as_deref(), Some(DEFAULT_VAULT_NAME));
        assert_eq!(vault_name(" Notlarım ").as_deref(), Some("Notlarım"));
        for bad in ["..", "../x", "a/b", r"a\b", ".gizli"] {
            assert_eq!(vault_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn modes_read_as_the_wizard_sends_them() {
        assert_eq!(serde_json::from_str::<StorageMode>("\"device\"").unwrap(), StorageMode::Device);
        assert_eq!(serde_json::from_str::<StorageMode>("\"app\"").unwrap(), StorageMode::App);
    }
}
