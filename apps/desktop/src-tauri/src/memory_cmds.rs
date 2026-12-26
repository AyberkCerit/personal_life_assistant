//! Semantic memory in the app (FR-MEM-003/004): the embedding model's download (owner decision A:
//! after the language model, or by button), the shared embedding server, and its progress.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pla_core::llm::{ModelHost, ServerConfig};
use pla_core::memory::{self, Embedder};
use pla_core::models::device_class::{this_device, DeviceClass};
use pla_core::models::{self, catalog, download as dl};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::commands::AppState;
use crate::errors::{own_code, ue, UserError};
use crate::permit::{self_started_work_ok, ModelPermit};
use crate::runtime_policy::SESSION_LIMIT;

/// The embedding server both the indexer (in the background) and the worker (for a question) use.
pub type Embeds = Arc<Mutex<Option<Box<dyn Embedder + Send>>>>;

/// Whether the phone runs the second model (measured there in M6 Task 6.6, mobile spec §7.3).
pub const SEMANTIC_ON_PHONE: bool = true;

/// Semantic search runs on the desktop, and on a phone with the phone's switch on that is class A
/// (§2.3: the others run no assistant to search for).
pub fn semantic_allowed(phone: bool, on_phone: bool, class: DeviceClass) -> bool {
    !phone || (on_phone && class == DeviceClass::Full)
}

/// [`semantic_allowed`] for this platform.
pub fn semantic_enabled() -> bool {
    semantic_allowed(cfg!(target_os = "android"), SEMANTIC_ON_PHONE, this_device())
}

/// What the phone keeps free while both models run (MOB-PLT-008), in MiB.
pub const KEEP_FREE_MB: u64 = 1536;
/// What the embedding server takes from the phone's available memory for a question, in MiB: at most
/// 132 measured (M6 Task 6.6). Its peak RSS is 387, but 320 of that are pages of the model file,
/// which Android counts as available. With the peak here the vector would hardly ever be made:
/// beside the chat model and PLA in front the phone has about 1,750–1,950 available.
pub const EMBED_COST_MB: u64 = 150;

/// How a question is searched for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorPlan {
    /// With its vector and the words.
    Embed,
    /// With the words only: the embedding server is not touched.
    KeywordsOnly,
}

/// MOB-MEM-003: the desktop always makes the question's vector; the phone while its chat model is
/// down, or beside it with memory to spare. Unknown memory counts as short. The chat model is never
/// stopped for it: it would lose the prompt it has read, tens of seconds of work.
pub fn vector_plan(phone: bool, chat_running: bool, available_mb: Option<u64>) -> VectorPlan {
    let room = available_mb.is_some_and(|mb| mb >= KEEP_FREE_MB + EMBED_COST_MB);
    if !phone || !chat_running || room {
        VectorPlan::Embed
    } else {
        VectorPlan::KeywordsOnly
    }
}

/// Whether the phone may embed notes now, which nobody asked for: under MOB-BG-009, with a chat model
/// in use (`chat_off`: it is there and down, not "notes only") but never beside it. The charger is
/// asked about last: that waits for Kotlin.
pub fn phone_may_index(permit: &ModelPermit, idle_seconds: u64, chat_off: bool, charging: impl Fn() -> bool) -> bool {
    let ok = |charging| self_started_work_ok(charging, permit.allows(), permit.service_running(), idle_seconds);
    chat_off && ok(true) && ok(charging())
}

/// The phone embeds for at most ten minutes at a time (MOB-BG-003), then rests as long: ten minutes
/// took the reference phone's battery from 22 to 40 °C. A break shorter than that does not start the
/// ten minutes over: the phone is still warm.
#[derive(Debug, Default)]
pub struct IndexSession {
    spent: Duration,
    /// The last time it could go on, and whether it did ever since.
    last: Option<(Instant, bool)>,
    rest_until: Option<Instant>,
}

impl IndexSession {
    /// Whether to go on at `now`; `may` is what `phone_may_index` says.
    pub fn go_on(&mut self, may: bool, now: Instant) -> bool {
        if !may || self.rest_until.is_some_and(|t| now < t) {
            self.last = self.last.map(|(at, _)| (at, false));
            return false;
        }
        match self.last {
            Some((at, _)) if now.saturating_duration_since(at) >= SESSION_LIMIT => self.spent = Duration::ZERO,
            Some((at, true)) => self.spent += now.saturating_duration_since(at),
            _ => {}
        }
        self.last = Some((now, true));
        if self.spent < SESSION_LIMIT {
            return true;
        }
        *self = Self { rest_until: Some(now + SESSION_LIMIT), ..Self::default() };
        false
    }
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
pub fn host(model: PathBuf) -> Option<Box<dyn Embedder + Send>> {
    let settings = pla_core::settings::load_settings(&crate::commands::app_root().ok()?).ok()?.settings;
    let bin = crate::model_paths::server_bin(&settings, &crate::model_paths::process_env, crate::commands::shipped_server())?;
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

/// What the embedding model's download adds to the language model's in the phone's setup: what is
/// left of it, or nothing where semantic search is off or the model is here.
pub fn setup_bytes() -> u64 {
    if !semantic_enabled() || model_file().is_some() {
        return 0;
    }
    let entry = catalog::embedding();
    let part = models::models_dir().and_then(|d| std::fs::metadata(dl::part_path(&d, entry)).ok()).map_or(0, |m| m.len());
    entry.size.saturating_sub(part)
}

/// Starts (or resumes) the embedding model's download; done, the open session starts using it.
/// `metered` stops it when the phone's network became cellular (MOB-MDL-003).
pub fn start_download(app: &AppHandle, metered: Box<dyn Fn() -> bool + Send>) -> Result<(), String> {
    if !semantic_enabled() {
        return Err(own_code("semantic_off", "", ""));
    }
    let dir = models::models_dir().ok_or_else(|| ue(UserError::new("no_app_data", "")))?;
    let entry = catalog::embedding();
    let (events, done_app) = (app.clone(), app.clone());
    app.state::<AppState>()
        .memory_downloads
        .start(
            move |cancel, report| crate::model_download::download(entry, &dir, &models::policy::HuggingFace, cancel, report, &metered),
            move |s| {
                let _ = events.emit("memory-download", s);
            },
            move |path| {
                // the server is made and the shared slot taken out before any lock is waited on:
                // the session lock is never held while the worker holds the embedder (final review)
                let new_host = host(path);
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

/// `confirmed_metered`: the user said yes to a metered network, as in `model_download_start`.
#[tauri::command]
pub fn memory_download_start(app: AppHandle, confirmed_metered: Option<bool>) -> Result<(), String> {
    let allowed = confirmed_metered.unwrap_or(false);
    crate::network::may_download(crate::network::status(&app), allowed)?;
    start_download(&app, crate::network::metered_check(&app, allowed))
}

#[tauri::command]
pub fn memory_download_pause(state: State<AppState>) {
    state.memory_downloads.pause();
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: DeviceClass = DeviceClass::Full;

    #[test]
    fn semantic_search_is_on_on_the_desktop_and_follows_the_switch_on_the_phone() {
        assert!(semantic_allowed(false, false, FULL), "the desktop does not care about the phone's switch");
        assert!(semantic_allowed(true, true, FULL));
        assert!(!semantic_allowed(true, false, FULL));
    }

    #[test]
    fn a_class_b_phone_never_embeds() {
        assert!(!semantic_allowed(true, true, DeviceClass::Limited));
        assert!(!semantic_allowed(true, true, DeviceClass::NoAi));
    }

    #[test]
    fn a_question_gets_its_vector_beside_the_chat_model_only_with_memory_to_spare() {
        use VectorPlan::{Embed, KeywordsOnly};
        let enough = KEEP_FREE_MB + EMBED_COST_MB;
        for (phone, chat, free, plan) in [
            (true, true, Some(enough), Embed),
            (true, true, Some(enough - 1), KeywordsOnly),
            (true, true, None, KeywordsOnly),
            (true, false, Some(300), Embed),
            (false, true, Some(300), Embed),
            (false, true, None, Embed),
        ] {
            assert_eq!(vector_plan(phone, chat, free), plan, "{phone} {chat} {free:?}");
        }
    }

    #[test]
    fn the_phone_embeds_only_while_charging_with_its_permit_open() {
        // MOB-BG-009, and never beside the chat model
        let open = ModelPermit::phone();
        open.set_foreground(true);
        assert!(phone_may_index(&open, 60, true, || true));
        assert!(!phone_may_index(&open, 60, true, || false), "on battery");
        assert!(!phone_may_index(&open, 59, true, || true), "someone is using it");
        assert!(!phone_may_index(&open, 60, false, || true), "the chat model is up, or not in use");
        let asked = std::cell::Cell::new(false);
        assert!(!phone_may_index(&ModelPermit::phone(), 60, true, || {
            asked.set(true);
            true
        }));
        assert!(!asked.get(), "Kotlin is not asked about the charger for nothing");
    }

    #[test]
    fn an_index_session_ends_after_ten_minutes() {
        // MOB-BG-003
        let t = Instant::now();
        // asked every minute, as long as `may` says so; the minutes it embedded in
        let minutes = |may: &dyn Fn(u64) -> bool, until: u64| -> Vec<u64> {
            let mut s = IndexSession::default();
            (0..until).filter(|m| s.go_on(may(*m), t + Duration::from_secs(60 * m))).collect()
        };
        let ten = |from: u64| from..from + 10;
        assert_eq!(minutes(&|_| true, 35), ten(0).chain(ten(20)).collect::<Vec<_>>(), "ten minutes, ten of rest");
        let touched = minutes(&|m| m != 9, 20);
        assert_eq!(touched.len(), 11, "a touch does not start the ten minutes over: {touched:?}");
        assert_eq!(minutes(&|m| !(5..16).contains(&m), 26), (0..5).chain(ten(16)).collect::<Vec<_>>(), "after a long break it does");
    }
}
