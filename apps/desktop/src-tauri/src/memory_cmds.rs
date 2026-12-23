//! Semantic memory in the app (FR-MEM-003/004): the embedding model's download (owner decision A:
//! after the language model, or by button), the shared embedding server, and its progress.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use pla_core::llm::{ModelHost, ServerConfig};
use pla_core::memory::{self, Embedder};
use pla_core::models::{self, catalog, download as dl};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::{bundled_server, AppState};
use crate::errors::{own_code, ue, UserError};

/// The embedding server both the indexer (in the background) and the worker (for a question) use.
pub type Embeds = Arc<Mutex<Option<Box<dyn Embedder + Send>>>>;

/// Whether the phone runs the second model. Off until it is measured there (mobile spec §1.3, §7.3).
pub const SEMANTIC_ON_PHONE: bool = false;

/// Semantic search runs on the desktop, and on a phone only with the phone's switch on.
pub fn semantic_allowed(phone: bool, on_phone: bool) -> bool {
    !phone || on_phone
}

/// [`semantic_allowed`] for this platform.
pub fn semantic_enabled() -> bool {
    semantic_allowed(cfg!(target_os = "android"), SEMANTIC_ON_PHONE)
}

/// The downloaded embedding model, or `PLA_EMBED_MODEL` (development). None while semantic search
/// is off, so no embedding server is started; a file downloaded earlier stays where it is.
pub fn model_file() -> Option<PathBuf> {
    if !semantic_enabled() {
        return None;
    }
    let env = std::env::var_os("PLA_EMBED_MODEL").map(PathBuf::from).filter(|p| p.is_file());
    env.or_else(|| models::models_dir().map(|d| d.join(catalog::embedding().file_name)).filter(|p| p.is_file()))
}

/// The embedding server for `model`, when llama-server is there to run it.
pub fn host(app: &AppHandle, model: PathBuf) -> Option<Box<dyn Embedder + Send>> {
    let settings = pla_core::settings::load_settings(&crate::commands::app_root().ok()?).ok()?.settings;
    let bin = crate::model_paths::server_bin(&settings, &crate::model_paths::process_env, bundled_server(app))?;
    Some(Box::new(ModelHost::new(crate::commands::with_pid_dir(ServerConfig::embedding(bin, model)), crate::worker::MODEL_IDLE_AFTER)))
}

#[derive(Serialize)]
pub struct MemoryStatus {
    /// Semantic search runs on this platform; false hides the card, and all counts are zero.
    available: bool,
    installed: bool,
    entry: &'static catalog::CatalogEntry,
    download: Option<crate::model_download::DownloadState>,
    /// Chunks still to embed, and all chunks (FR-MEM-003).
    pending: usize,
    total: usize,
}

#[tauri::command]
pub fn memory_status(state: State<AppState>) -> Result<MemoryStatus, String> {
    let entry = catalog::embedding();
    let available = semantic_enabled();
    let (mut pending, mut total) = (0, 0);
    // off: nothing will be embedded, so nothing is waiting and a leftover download is not offered
    if let Some(session) = state.session.lock().expect("session lock").as_ref().filter(|_| available) {
        let cache = session.cache.lock().expect("cache lock");
        let model = model_file().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
        total = memory::total(&cache).unwrap_or(0);
        pending = if model.is_empty() { total } else { memory::pending(&cache, &model).unwrap_or(0) };
    }
    Ok(MemoryStatus {
        available,
        installed: model_file().is_some(),
        entry,
        download: state.memory_downloads.current().or_else(|| {
            let dir = models::models_dir().filter(|_| available)?;
            crate::model_download::leftover(&dl::part_path(&dir, entry), entry.size)
        }),
        pending,
        total,
    })
}

/// Starts (or resumes) the embedding model's download; done, the open session starts using it.
pub fn start_download(app: &AppHandle) -> Result<(), String> {
    if !semantic_enabled() {
        return Err(own_code("semantic_off", "", ""));
    }
    let dir = models::models_dir().ok_or_else(|| ue(UserError::new("no_app_data", "")))?;
    let entry = catalog::embedding();
    let (events, done_app) = (app.clone(), app.clone());
    app.state::<AppState>()
        .memory_downloads
        .start(
            // follows the language model, whose download the user already allowed (also on cellular)
            move |cancel, report| crate::model_download::download(entry, &dir, &models::policy::HuggingFace, cancel, report, &|| false),
            move |s| {
                let _ = events.emit("memory-download", s);
            },
            move |path| {
                // the server is made and the shared slot taken out before any lock is waited on:
                // the session lock is never held while the worker holds the embedder (final review)
                let new_host = host(&done_app, path);
                let state = done_app.state::<AppState>();
                let slot = state.session.lock().expect("session lock").as_ref().map(|s| Arc::clone(&s.embeds));
                if let Some(slot) = slot {
                    *slot.lock().expect("embeds lock") = new_host;
                }
                let _ = done_app.emit("memory-changed", ());
            },
        )
        .map_err(|_| own_code("download_running", "", ""))
}

#[tauri::command]
pub fn memory_download_start(app: AppHandle) -> Result<(), String> {
    start_download(&app)
}

#[tauri::command]
pub fn memory_download_pause(state: State<AppState>) {
    state.memory_downloads.pause();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_search_is_off_on_the_phone_and_on_on_the_desktop() {
        assert!(!semantic_allowed(true, false), "the phone, as shipped");
        assert!(semantic_allowed(false, false), "the desktop does not care about the phone's switch");
        assert!(semantic_allowed(true, true), "the phone, once it is measured");
    }
}
