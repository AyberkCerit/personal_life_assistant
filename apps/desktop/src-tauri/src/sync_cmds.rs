//! The settings screen's sync section (M5 plan Task 5.10): turning sync on and off, when it last
//! ran, a one-time warning about skipped log lines, which device writes the shared files, and the
//! daily notes' conflict copies to merge.

use chrono::Local;
use pla_core::device::Device;
use pla_core::settings::{load_settings, save_settings};
use pla_core::sync::{cycle, daily, join, writer};
use serde::Serialize;
use tauri::State;

use crate::commands::{app_root, with_session, AppState};
use crate::errors::ue;

#[derive(Debug, Clone, Serialize)]
pub struct SyncView {
    #[serde(flatten)]
    pub status: cycle::SyncStatus,
    /// This device writes the weekly report and the memory files (spec §9.5).
    pub writer: bool,
    /// Other PLA devices seen in this vault.
    pub other_devices: usize,
    pub conflicts: Vec<daily::ConflictCopy>,
}

fn view(session: &crate::commands::Session) -> Result<SyncView, String> {
    let own = Device::load_or_create(&app_root()?).map_err(ue)?;
    let conn = session.db.lock().expect("db lock");
    let status = cycle::status(&conn).map_err(ue)?;
    let writer = writer::is_writer(&conn, &session.vault.root, &own, Local::now().fixed_offset()).map_err(ue)?;
    let others = pla_core::device::other_devices(&session.vault.root, &own.id).len();
    Ok(SyncView { status, writer, other_devices: others, conflicts: daily::conflicts(&session.vault) })
}

#[tauri::command]
pub fn sync_status(state: State<AppState>) -> Result<SyncView, String> {
    with_session(&state, view)
}

/// Turning sync on publishes this device's existing data and lifts "notes only": that choice was
/// for a vault shared without sync (MOB-VLT-006).
#[tauri::command]
pub fn sync_set(state: State<AppState>, enabled: bool) -> Result<SyncView, String> {
    with_session(&state, |session| {
        {
            let conn = session.db.lock().expect("db lock");
            if enabled {
                join::enable(&conn).map_err(ue)?;
            } else {
                join::disable(&conn).map_err(ue)?;
            }
        }
        if enabled {
            let root = app_root()?;
            let mut settings = load_settings(&root).map_err(ue)?.settings;
            if settings.notes_only || !settings.other_device_answered {
                settings.notes_only = false;
                settings.other_device_answered = true;
                save_settings(&root, &settings).map_err(ue)?;
            }
            crate::commands::apply_notes_only(session, &settings);
        }
        view(session)
    })
}

#[tauri::command]
pub fn sync_skipped_seen(state: State<AppState>) -> Result<SyncView, String> {
    with_session(&state, |session| {
        cycle::skipped_seen(&session.db.lock().expect("db lock")).map_err(ue)?;
        view(session)
    })
}

/// Merges one daily note's conflict copy into the note (spec §9.5).
#[tauri::command]
pub fn sync_merge_conflict(state: State<AppState>, copy: String) -> Result<SyncView, String> {
    with_session(&state, |session| {
        let found =
            daily::conflicts(&session.vault).into_iter().find(|c| c.copy == copy).ok_or_else(|| ue(std::io::Error::from(std::io::ErrorKind::NotFound)))?;
        daily::merge(&session.vault, &found).map_err(ue)?;
        view(session)
    })
}
