//! Keeps the note index in `cache.db` current (M3): a vault sync at open, then one note per watcher
//! event. Its own thread, so a large vault never holds up the window or the model.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use pla_core::db::connect;
use pla_core::index;
use pla_core::memory;

/// FR-MEM-003 in the background: what the indexer needs to embed chunks while nothing else runs.
pub struct MemoryJob {
    pub embeds: crate::memory_cmds::Embeds,
    /// Background AI paused (FR-SCH-014).
    pub pause: Arc<AtomicBool>,
    /// Whether the worker is using the language model right now.
    pub busy: Box<dyn Fn() -> bool + Send>,
    /// Whether the device may embed by itself now: always on the desktop, on the phone
    /// `memory_cmds::phone_may_index` within an `IndexSession`.
    pub may_run: Box<dyn Fn() -> bool + Send>,
    /// The server goes as soon as it may not work (the phone: the chat model may come next, or
    /// Android freezes PLA with it). Else it stays until it is idle.
    pub frees: bool,
    /// Chunks in one request. A question waits for the one under way: 8 take the phone 5 s.
    pub batch: usize,
    /// The pause before the next slice while chunks are left: the phone's time for this is short.
    pub gap: Duration,
    /// Chunks left and all chunks, after each batch (the status bar shows it).
    pub progress: Box<dyn Fn(usize, usize) + Send>,
}

/// How long the indexer waits for work before it embeds a batch.
pub const IDLE: Duration = Duration::from_secs(2);
/// One batch's time: short, so a note change is indexed soon after.
const SLICE: Duration = Duration::from_millis(1500);

/// Embeds one slice of pending chunks, if allowed now; reports progress when it changed. Returns
/// how long to wait for the next one: `job.gap` when this one got on and left chunks.
fn embed_step(conn: &rusqlite::Connection, job: &MemoryJob, stop: &AtomicBool, last: &mut Option<(usize, usize)>) -> Duration {
    let mut guard = job.embeds.lock().expect("embeds lock");
    let Some(embedder) = guard.as_mut() else { return IDLE };
    embedder.tick(); // stops an idle server (FR-MDL-013)
    if job.pause.load(Ordering::SeqCst) || (job.busy)() || !(job.may_run)() {
        if job.frees {
            embedder.release();
        }
        return IDLE;
    }
    let model = embedder.model_id().to_owned();
    let pending = memory::pending(conn, &model).unwrap_or(0);
    let total = memory::total(conn).unwrap_or(0);
    if pending > 0 {
        let pause_or_stop = AtomicBool::new(stop.load(Ordering::SeqCst) || job.pause.load(Ordering::SeqCst));
        if let Err(e) = memory::embed_pending(conn, embedder.as_mut(), job.batch, std::time::Instant::now() + SLICE, &pause_or_stop) {
            crate::applog::error(&format!("embedding failed: {e}"));
        }
    }
    // FR-MEM-008: the days' summaries get vectors once the chunks have theirs
    if memory::pending(conn, &model).unwrap_or(pending) == 0 {
        let pause_or_stop = AtomicBool::new(stop.load(Ordering::SeqCst) || job.pause.load(Ordering::SeqCst));
        if let Err(e) = pla_core::summary::embed_pending(conn, embedder.as_mut(), std::time::Instant::now() + SLICE, &pause_or_stop) {
            crate::applog::error(&format!("embedding summaries failed: {e}"));
        }
    }
    let now = (memory::pending(conn, &model).unwrap_or(pending), total);
    if *last != Some(now) {
        *last = Some(now);
        (job.progress)(now.0, now.1);
    }
    if now.0 > 0 && now.0 < pending {
        job.gap
    } else {
        IDLE
    }
}

pub enum IndexCommand {
    /// A note changed, appeared or vanished.
    Touch(String),
    /// A folder moved or vanished: look at everything again.
    Rescan,
    /// The phone brought PLA back (MOB-VLT-008): look at everything, and answer with the notes
    /// whose index changed, so they are handled as the watcher events that were missed.
    Resume(Sender<Vec<String>>),
    Shutdown,
}

pub struct IndexerHandle {
    tx: Sender<IndexCommand>,
    /// Set when the vault closes: a long sync stops between two notes (links final review I4).
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl IndexerHandle {
    pub fn sender(&self) -> Sender<IndexCommand> {
        self.tx.clone()
    }

    pub fn send(&self, command: IndexCommand) {
        let _ = self.tx.send(command);
    }
}

impl Drop for IndexerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.tx.send(IndexCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Which watcher paths concern the index: `.md` files outside hidden folders (also PLA's own saves
/// and excluded folders, unlike extraction), and whether a folder changed so everything is rescanned.
pub fn index_events(root: &Path, paths: &[PathBuf]) -> (Vec<String>, bool) {
    let mut notes = Vec::new();
    let mut rescan = false;
    for path in paths {
        let Some(rel) = pla_core::vault::rel_of(root, path) else { continue };
        if pla_core::vault::is_hidden_rel(&rel) {
            continue;
        }
        if pla_core::vault::is_note_name(&rel) {
            if !notes.contains(&rel) {
                notes.push(rel);
            }
        } else if is_folder_event(path) {
            rescan = true;
        }
    }
    (notes, rescan)
}

/// A folder appeared or vanished (its name may have a dot: `2026.10`). The watcher and the index
/// read events the same way (architecture review M3).
pub fn is_folder_event(path: &Path) -> bool {
    path.is_dir() || (!path.exists() && !looks_like_a_file(path))
}

/// A vanished path that was most likely a file (`resim.png`), not a folder (`2026.10`, `v1.2`).
fn looks_like_a_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| (2..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphabetic()))
}

/// Starts the indexer for the vault at `root` writing to `cache`; `changed` is called after each
/// batch that changed the index (the UI refreshes backlinks and tags).
pub fn spawn(root: PathBuf, cache: PathBuf, changed: Box<dyn Fn() + Send>, memory: Option<MemoryJob>) -> IndexerHandle {
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let join =
        std::thread::Builder::new().name("pla-indexer".into()).spawn(move || run(&root, &cache, rx, changed, &thread_stop, memory)).expect("spawn indexer");
    IndexerHandle { tx, stop, join: Some(join) }
}

fn run(root: &Path, cache: &Path, rx: Receiver<IndexCommand>, changed: Box<dyn Fn() + Send>, stop: &AtomicBool, memory: Option<MemoryJob>) {
    let Ok(conn) = connect(cache) else { return };
    if let Err(e) = index::sync_vault_until(&conn, root, stop) {
        crate::applog::error(&format!("index sync failed: {e}"));
    }
    changed();
    let mut last = None;
    let mut wait = IDLE;
    loop {
        let first = match rx.recv_timeout(std::mem::replace(&mut wait, IDLE)) {
            Ok(IndexCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => {
                if let Some(job) = &memory {
                    wait = embed_step(&conn, job, stop, &mut last);
                }
                continue;
            }
        };
        // Take what arrived meanwhile too, then tell the UI once.
        let mut batch = vec![first];
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(IndexCommand::Shutdown) => return,
                Ok(c) => batch.push(c),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        let mut any = false;
        for command in batch {
            let result = match command {
                IndexCommand::Touch(rel) => index::touch(&conn, root, &rel),
                IndexCommand::Rescan => index::sync_vault_until(&conn, root, stop).map(|r| r.indexed + r.removed > 0),
                IndexCommand::Resume(reply) => index::sync_vault_changes(&conn, root, stop).map(|(_, changed)| {
                    let any = !changed.is_empty();
                    let _ = reply.send(changed);
                    any
                }),
                IndexCommand::Shutdown => return,
            };
            match result {
                Ok(true) => any = true,
                Ok(false) => {}
                Err(e) => crate::applog::error(&format!("indexing failed: {e}")),
            }
        }
        if any {
            changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    #[test]
    fn notes_anywhere_but_hidden_folders_reach_the_index() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("templates")).unwrap();
        let paths = [root.join("templates/Günlük.md"), root.join(".obsidian/x.md"), root.join("notes/a.MD"), root.join("notes/a.MD"), root.join("resim.png")];
        assert_eq!(index_events(root, &paths), (vec!["templates/Günlük.md".to_owned(), "notes/a.MD".to_owned()], false));
        assert!(index_events(root, &[root.join("templates")]).1, "a folder event rescans");
        assert!(index_events(root, &[root.join("arşiv/2026.10")]).1, "a vanished folder with a dot in its name too");
    }

    struct Ones;
    impl pla_core::memory::Embedder for Ones {
        fn model_id(&self) -> &str {
            "ones"
        }
        fn embed(&mut self, texts: &[String], _: &AtomicBool) -> Result<Vec<Vec<f32>>, pla_core::llm::LlmError> {
            Ok(texts.iter().map(|_| vec![1.0; pla_core::memory::DIMENSIONS]).collect())
        }
    }

    #[test]
    fn chunks_are_embedded_in_the_background_unless_paused_or_busy() {
        // FR-MEM-003, FR-SCH-014
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("kasa");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("notes/a.md"), "# A\n\nYarın dişçi.").unwrap();
        let cache = tmp.path().join("data/cache.db");
        pla_core::db::open_databases(cache.parent().unwrap()).unwrap();
        let pause = Arc::new(AtomicBool::new(true));
        let busy = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (b, s) = (Arc::clone(&busy), Arc::clone(&seen));
        let job = MemoryJob {
            embeds: Arc::new(Mutex::new(Some(Box::new(Ones)))),
            pause: Arc::clone(&pause),
            busy: Box::new(move || b.load(Ordering::SeqCst)),
            may_run: Box::new(|| true),
            frees: false,
            batch: 8,
            gap: IDLE,
            progress: Box::new(move |p, t| s.lock().unwrap().push((p, t))),
        };
        let handle = spawn(root, cache.clone(), Box::new(|| {}), Some(job));
        let reader = connect(&cache).unwrap();
        let pending = || pla_core::memory::pending(&reader, "ones").unwrap();
        std::thread::sleep(Duration::from_millis(2600));
        assert_eq!(pending(), 1, "paused: nothing embedded");
        busy.store(true, Ordering::SeqCst);
        pause.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(2600));
        assert_eq!(pending(), 1, "the worker is busy: still waiting");
        busy.store(false, Ordering::SeqCst);
        let start = Instant::now();
        while pending() > 0 {
            assert!(start.elapsed() < Duration::from_secs(8), "never embedded");
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(seen.lock().unwrap().last(), Some(&(0, 1)), "the status bar hears it is done");
        drop(handle);
    }

    #[test]
    fn closing_the_permit_releases_the_embedding_server() {
        // MOB-MEM-003: what the phone may not do now, it does not keep a server for
        struct Counts(Arc<Mutex<(usize, usize)>>);
        impl pla_core::memory::Embedder for Counts {
            fn model_id(&self) -> &str {
                "counts"
            }
            fn embed(&mut self, texts: &[String], _: &AtomicBool) -> Result<Vec<Vec<f32>>, pla_core::llm::LlmError> {
                self.0.lock().unwrap().0 += texts.len();
                Ok(texts.iter().map(|_| vec![1.0; pla_core::memory::DIMENSIONS]).collect())
            }
            fn release(&mut self) {
                self.0.lock().unwrap().1 += 1;
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        pla_core::db::open_databases(tmp.path()).unwrap();
        let conn = connect(&tmp.path().join("cache.db")).unwrap();
        let root = tmp.path().join("kasa");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("notes/a.md"), "# A\n\nYarın dişçi.").unwrap();
        index::sync_vault_until(&conn, &root, &AtomicBool::new(false)).unwrap();
        let (counts, open) = (Arc::new(Mutex::new((0, 0))), Arc::new(AtomicBool::new(false)));
        let (pause, busy) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (may, works) = (Arc::clone(&open), Arc::clone(&busy));
        let mut job = MemoryJob {
            embeds: Arc::new(Mutex::new(Some(Box::new(Counts(Arc::clone(&counts)))))),
            pause: Arc::clone(&pause),
            busy: Box::new(move || works.load(Ordering::SeqCst)),
            may_run: Box::new(move || may.load(Ordering::SeqCst)),
            frees: true,
            batch: 1,
            gap: Duration::from_millis(100),
            progress: Box::new(|_, _| {}),
        };
        let step = |job: &MemoryJob| embed_step(&conn, job, &AtomicBool::new(false), &mut None);
        assert_eq!(step(&job), IDLE);
        assert_eq!(*counts.lock().unwrap(), (0, 1), "closed: nothing embedded, the server gone");
        open.store(true, Ordering::SeqCst);
        for (n, flag) in [&pause, &busy].into_iter().enumerate() {
            flag.store(true, Ordering::SeqCst);
            step(&job);
            assert_eq!(*counts.lock().unwrap(), (0, 2 + n), "paused, or the worker needs the memory");
            flag.store(false, Ordering::SeqCst);
        }
        assert_eq!(step(&job), IDLE, "nothing is left");
        assert_eq!(*counts.lock().unwrap(), (1, 3));
        job.frees = false;
        busy.store(true, Ordering::SeqCst);
        step(&job);
        assert_eq!(*counts.lock().unwrap(), (1, 3), "the desktop keeps it until it is idle");
    }

    #[test]
    fn the_next_slice_follows_soon_while_chunks_are_left() {
        // the phone's ten minutes would go by in the pauses (M6 Task 6.7)
        struct Slow;
        impl pla_core::memory::Embedder for Slow {
            fn model_id(&self) -> &str {
                "slow"
            }
            fn embed(&mut self, texts: &[String], _: &AtomicBool) -> Result<Vec<Vec<f32>>, pla_core::llm::LlmError> {
                std::thread::sleep(SLICE);
                Ok(texts.iter().map(|_| vec![1.0; pla_core::memory::DIMENSIONS]).collect())
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        pla_core::db::open_databases(tmp.path()).unwrap();
        let conn = connect(&tmp.path().join("cache.db")).unwrap();
        let root = tmp.path().join("kasa");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        for name in ["a", "b"] {
            std::fs::write(root.join(format!("notes/{name}.md")), "Yarın dişçi.").unwrap();
        }
        index::sync_vault_until(&conn, &root, &AtomicBool::new(false)).unwrap();
        let gap = Duration::from_millis(100);
        let job = MemoryJob {
            embeds: Arc::new(Mutex::new(Some(Box::new(Slow)))),
            pause: Arc::default(),
            busy: Box::new(|| false),
            may_run: Box::new(|| true),
            frees: true,
            batch: 1,
            gap,
            progress: Box::new(|_, _| {}),
        };
        let mut last = None;
        let mut step = || embed_step(&conn, &job, &AtomicBool::new(false), &mut last);
        assert_eq!(step(), gap, "one of two is left");
        assert_eq!(step(), IDLE);
    }

    #[test]
    fn the_indexer_syncs_at_start_and_follows_touches() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("kasa");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::write(root.join("notes/a.md"), "elma [[b]]").unwrap();
        let cache = tmp.path().join("data/cache.db");
        pla_core::db::open_databases(cache.parent().unwrap()).unwrap();
        let calls = Arc::new(Mutex::new(0));
        let seen = Arc::clone(&calls);
        let handle = spawn(root.clone(), cache.clone(), Box::new(move || *seen.lock().unwrap() += 1), None);
        let reader = connect(&cache).unwrap();
        let wait = |pred: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !pred() {
                assert!(start.elapsed() < Duration::from_secs(5), "never happened");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(&|| index::search(&reader, "elma", None, None, 5).unwrap().len() == 1);
        std::fs::write(root.join("notes/b.md"), "armut").unwrap();
        handle.send(IndexCommand::Touch("notes/b.md".into()));
        wait(&|| index::backlinks(&reader, "notes/b.md").unwrap().len() == 1);
        assert!(*calls.lock().unwrap() >= 2, "the UI hears about the start and the change");
        drop(handle); // stops and joins
    }
}
