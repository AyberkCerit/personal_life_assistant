//! Where the vault lives on a phone (mobile spec §6.2, İK-05; MOB-VLT-001, -005). Two modes, both
//! plain folders read with `std::fs`: Device (the shared Documents folder, needs all-files access)
//! and App (PLA's own folder on shared storage, removed with the app). `pla.db`, `cache.db` and the
//! models stay in the private data folder in both. The path rules here compile and are tested on
//! every platform; the commands only do something on Android, through `pla-android-storage`.
//!
//! Access can go away while PLA runs (MOB-VLT-007): the user turns all-files access off in the
//! system settings. A Device vault then answers `storage_lost`, and the page shows what happened
//! and the way back; `pla.db` is never touched. A start without the access opens no session at all
//! (`may_open`), with or without the window. Coming back to the front rescans the vault
//! (MOB-VLT-003, -008): Android may have frozen PLA long enough for the watcher to miss changes.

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

/// A folder name as typed: trimmed, and refused when it would leave the chosen folder, hide itself
/// (`a/b`, `..`, `.notes`) or could not be a folder on a Windows computer the vault is synced to
/// (`CON`, `a:b`): the rule of note and folder names (FR-VLT-005). Empty means the default.
pub fn vault_name(input: &str) -> Option<String> {
    let name = input.trim();
    if name.is_empty() {
        return Some(DEFAULT_VAULT_NAME.into());
    }
    if name.contains('\0') || pla_core::files::check_name(name).is_err() {
        return None;
    }
    Some(name.into())
}

/// What a file error means for the vault: in a Device vault a refusal is the lost all-files access
/// (`storage_lost`, MOB-VLT-007); anything else, and every error in an App vault, is ordinary.
pub fn classify_io_error(e: &std::io::Error, mode: StorageMode) -> Option<&'static str> {
    (mode == StorageMode::Device && e.kind() == std::io::ErrorKind::PermissionDenied).then_some("storage_lost")
}

/// Which mode a vault at `root` was set up in: inside the Documents folder means Device.
pub fn mode_of(root: &Path, documents_dir: &Path) -> StorageMode {
    if !documents_dir.as_os_str().is_empty() && root.starts_with(documents_dir) {
        StorageMode::Device
    } else {
        StorageMode::App
    }
}

/// `storage_lost` for the vault at `root`, or `None` while it can be read. `all_files` is what the
/// phone allows now; without it Documents cannot be listed, whatever the folder still answers.
pub fn storage_lost(root: &Path, status: &StorageStatus) -> Option<String> {
    let mode = mode_of(root, Path::new(&status.documents_dir));
    if mode == StorageMode::Device && !status.all_files {
        return Some(own_code("storage_lost", root.display(), "all-files access is off"));
    }
    let e = std::fs::read_dir(root).err()?;
    classify_io_error(&e, mode).map(|code| own_code(code, root.display(), e))
}

/// Whether a session may start on the vault at `root` (MOB-VLT-007, user test finding Y4). `phone`
/// is what the phone allows at this moment (`phone_now`), `None` on a computer.
///
/// Without all-files access Android still lists a Documents folder, but leaves out the files PLA did
/// not make, and reports no error. A session would take the notes left out for deleted ones: the
/// worker queues every known note it cannot see, which marks its blocks missing and leaves its tasks
/// without a source, and the index drops it. A phone that does not answer is refused too: PLA then
/// cannot know what it sees.
pub fn may_open(root: &Path, phone: Option<Result<StorageStatus, String>>) -> Result<(), String> {
    match phone {
        None => Ok(()),
        Some(Err(e)) => Err(own_code("storage_plugin", root.display(), e)),
        Some(Ok(status)) => storage_lost(root, &status).map_or(Ok(()), Err),
    }
}

/// What the phone allows now, for `may_open`. Ask before taking the session lock: the plugin answers
/// on the main thread, which may be waiting for that lock itself (`headless::gate_trim_memory`).
pub fn phone_now() -> Option<Result<StorageStatus, String>> {
    #[cfg(target_os = "android")]
    return Some(ask_phone());
    #[cfg(not(target_os = "android"))]
    None
}

/// Android's runtime, handed over by the calls that need no window (headless.rs).
#[cfg(target_os = "android")]
static JVM: std::sync::OnceLock<jni::JavaVM> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub(crate) fn remember_jvm(env: &jni::JNIEnv) {
    if JVM.get().is_none() {
        if let Ok(vm) = env.get_java_vm() {
            let _ = JVM.set(vm);
        }
    }
}

/// Asks Android itself when a background component started this process, as the plugin needs an
/// activity; else the plugin.
#[cfg(target_os = "android")]
fn ask_phone() -> Result<StorageStatus, String> {
    match (JVM.get(), crate::session::ui()) {
        (Some(vm), _) => ask_android(vm).map_err(|e| e.to_string()),
        (None, Some(app)) => storage(app)?.status(),
        (None, None) => Err("no way to ask".into()),
    }
}

/// The two facts `may_open` needs, read as `StoragePlugin.status` reads them.
#[cfg(target_os = "android")]
fn ask_android(vm: &jni::JavaVM) -> jni::errors::Result<StorageStatus> {
    use jni::objects::JString;
    const ENVIRONMENT: &str = "android/os/Environment";
    let mut env = vm.attach_current_thread()?;
    let status = env.with_local_frame(8, |env| {
        let all_files = env.call_static_method(ENVIRONMENT, "isExternalStorageManager", "()Z", &[])?.z()?;
        let kind = env.new_string("Documents")?;
        let dir = env.call_static_method(ENVIRONMENT, "getExternalStoragePublicDirectory", "(Ljava/lang/String;)Ljava/io/File;", &[(&kind).into()])?.l()?;
        let path = JString::from(env.call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])?.l()?);
        let documents_dir: String = env.get_string(&path)?.into();
        Ok(StorageStatus { all_files, documents_dir, app_dir: String::new() })
    });
    if env.exception_check()? {
        env.exception_clear()?; // an exception left behind would end the caller's next Java call
    }
    status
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
    crate::commands::setup_vault_at(&state, &path, &lang)
}

/// Whether the vault at `path` lost its storage (MOB-VLT-007): the page asks after a failed file
/// operation or open, and shows the storage screen instead of the error. Returns the error text.
#[tauri::command]
pub fn mobile_storage_lost(app: AppHandle, path: String) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    return Ok(storage_lost(Path::new(&path), &storage(&app)?.status()?));
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
        Ok(None)
    }
}

/// PLA came back to the front (MOB-VLT-003, -008). The page saved the open note first; here the
/// index looks at the whole vault, and what changed meanwhile is handled as the watcher would have:
/// the editor hears of it, the queue waits for quiet (FR-EXT-003), PLA's own saves stay quiet.
/// Nothing is written to the vault. Returns how many notes went to the queue.
#[tauri::command(async)]
#[cfg_attr(not(target_os = "android"), allow(unused_variables))] // the storage check is Android's
pub fn rescan_on_resume(app: AppHandle, state: State<AppState>) -> Result<usize, String> {
    let (vault, worker, reply) = {
        let guard = state.session.lock().expect("session lock");
        let Some(session) = guard.as_ref() else { return Ok(0) };
        #[cfg(target_os = "android")]
        if let Some(lost) = storage_lost(&session.vault.root, &storage(&app)?.status()?) {
            return Err(lost);
        }
        let (tx, rx) = std::sync::mpsc::channel();
        session.indexer.send(crate::indexer::IndexCommand::Resume(tx));
        (session.vault.clone(), session.worker.sender(), rx)
    };
    // a first sync of a large vault may still be running ahead of it; the page does not wait on it
    let Ok(changed) = reply.recv_timeout(std::time::Duration::from_secs(60)) else { return Ok(0) };
    Ok(crate::watcher::apply(resume_changes(&vault, &changed, &state.self_writes), &worker))
}

/// The notes the index found changed, read as watcher events.
fn resume_changes(vault: &pla_core::vault::Vault, changed: &[String], own: &crate::watcher::SelfWrites) -> crate::watcher::Changes {
    let paths: Vec<PathBuf> = changed.iter().map(|rel| vault.root.join(rel)).collect();
    crate::watcher::classify(vault, &paths, own)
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
        // user test: a vault that syncs to Windows needs a name Windows can have
        for bad in ["CON:?*", "con", "Notlar?", "a\"b", "notlar."] {
            assert_eq!(vault_name(bad), None, "{bad}");
        }
    }

    fn status(all_files: bool) -> StorageStatus {
        StorageStatus { all_files, documents_dir: DOCUMENTS.into(), app_dir: APP_DIR.into() }
    }

    #[test]
    fn permission_denied_on_save_reports_storage_lost() {
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(classify_io_error(&denied, StorageMode::Device), Some("storage_lost"));
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert_eq!(classify_io_error(&missing, StorageMode::Device), None, "a deleted folder is not lost access");
    }

    #[test]
    fn permission_denied_in_app_mode_is_an_ordinary_error() {
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(classify_io_error(&denied, StorageMode::App), None);
    }

    #[test]
    fn a_vault_under_documents_is_a_device_vault() {
        assert_eq!(mode_of(Path::new("/storage/emulated/0/Documents/PLA Vault"), Path::new(DOCUMENTS)), StorageMode::Device);
        assert_eq!(mode_of(&Path::new(APP_DIR).join("PLA Vault"), Path::new(DOCUMENTS)), StorageMode::App);
        assert_eq!(mode_of(Path::new("/storage/emulated/0/DocumentsX/v"), Path::new(DOCUMENTS)), StorageMode::App, "whole folder names only");
        assert_eq!(mode_of(Path::new("/x"), Path::new("")), StorageMode::App);
    }

    #[test]
    fn turning_all_files_access_off_loses_a_device_vault_only() {
        let device = Path::new("/storage/emulated/0/Documents/PLA Vault");
        let lost = storage_lost(device, &status(false)).expect("lost");
        assert!(lost.starts_with("storage_lost|/storage/emulated/0/Documents/PLA Vault|"), "{lost}");
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(storage_lost(tmp.path(), &status(false)), None, "an App vault needs no permission");
    }

    #[test]
    fn a_start_without_the_access_opens_no_device_vault() {
        // user test finding Y4: what Android still lists there is only a part of the notes
        let device = Path::new("/storage/emulated/0/Documents/PLA Vault");
        let refused = may_open(device, Some(Ok(status(false)))).unwrap_err();
        assert!(refused.starts_with("storage_lost|/storage/emulated/0/Documents/PLA Vault|"), "{refused}");
        assert!(may_open(device, Some(Err("no activity".into()))).is_err(), "no answer is not a yes");
    }

    #[test]
    fn a_start_with_the_access_or_without_a_need_for_it_goes_on() {
        let tmp = tempfile::tempdir().unwrap();
        let documents = StorageStatus { documents_dir: tmp.path().to_string_lossy().into_owned(), ..status(true) };
        let vault = tmp.path().join("PLA Vault");
        std::fs::create_dir(&vault).unwrap();
        assert_eq!(may_open(&vault, Some(Ok(documents.clone()))), Ok(()), "a Device vault with the access");
        assert_eq!(may_open(&vault, Some(Ok(status(false)))), Ok(()), "an App vault needs none");
        assert_eq!(may_open(&vault, None), Ok(()), "a computer has no such switch");
        // a folder that is gone keeps its own error, which `open_vault` gives
        assert_eq!(may_open(&tmp.path().join("yok"), Some(Ok(documents))), Ok(()));
    }

    #[test]
    fn a_refused_start_leaves_the_vault_and_the_data_folder_as_they_were() {
        let tmp = tempfile::tempdir().unwrap();
        let (documents, app_root) = (tmp.path().join("Documents"), tmp.path().join("data"));
        let vault = documents.join("PLA Vault");
        std::fs::create_dir_all(vault.join("notes")).unwrap();
        std::fs::create_dir_all(&app_root).unwrap();
        let phone = StorageStatus { documents_dir: documents.to_string_lossy().into_owned(), ..status(false) };
        let own = std::sync::Arc::new(crate::watcher::SelfWrites::new());
        let now = chrono::Local::now().fixed_offset();
        let started = crate::commands::start_session(&app_root, &vault, &Default::default(), own, true, now, Some(Ok(phone)));
        assert!(started.err().expect("refused").starts_with("storage_lost|"));
        assert!(!vault.join(".pla").exists(), "nothing written to the vault");
        assert_eq!(std::fs::read_dir(&app_root).unwrap().count(), 0, "no pla.db, no index, no worker");
    }

    #[test]
    fn rescan_on_resume_never_overwrites_the_open_note() {
        // Review Focus 1: the open note was saved before the rescan; another app changed a second one
        let tmp = tempfile::tempdir().unwrap();
        let vault = pla_core::vault::open_vault(tmp.path()).unwrap();
        let cache = pla_core::db::open_databases(&tmp.path().join(".data")).unwrap().cache;
        let own = crate::watcher::SelfWrites::new();
        std::fs::write(vault.root.join("notes/açık.md"), "ilk").unwrap();
        std::fs::write(vault.root.join("notes/dış.md"), "ilk").unwrap();
        pla_core::index::sync_vault(&cache, &vault.root).unwrap();

        let saved = "editörde yazılan ığşçöü İ";
        std::fs::write(vault.root.join("notes/açık.md"), saved).unwrap();
        own.record_text("notes/açık.md", saved);
        std::fs::write(vault.root.join("notes/dış.md"), "Obsidian'da değişti").unwrap();

        let stop = std::sync::atomic::AtomicBool::new(false);
        let (_, changed) = pla_core::index::sync_vault_changes(&cache, &vault.root, &stop).unwrap();
        let changes = resume_changes(&vault, &changed, &own);
        assert_eq!(changes.notes, vec!["notes/dış.md"], "only the outside change waits in the queue");
        assert!(changes.vanished.is_empty());
        assert_eq!(std::fs::read_to_string(vault.root.join("notes/açık.md")).unwrap(), saved, "the open note is untouched");
    }

    #[test]
    fn modes_read_as_the_wizard_sends_them() {
        assert_eq!(serde_json::from_str::<StorageMode>("\"device\"").unwrap(), StorageMode::Device);
        assert_eq!(serde_json::from_str::<StorageMode>("\"app\"").unwrap(), StorageMode::App);
    }
}
