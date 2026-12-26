//! The background worker: the model's owner and pla.db's main writer (the task panel and the
//! scheduler write there too, through `write_tx` and the busy timeout). It queues notes, runs the extraction pipeline
//! in one model session (FR-EXT-008), keeps work queued when there is no model (FR-EXT-022) and lets
//! the model host stop an idle model (FR-MDL-013). The UI learns everything through `WorkerStatus`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::errors::{ue, UserError};
use crate::memory_cmds::VectorPlan;
use chrono::NaiveDate;
use chrono::{DateTime, FixedOffset, Local};
use pla_core::device::Device;
use pla_core::llm::{LlmError, ServerStart};
use pla_core::pipeline::items::ItemRef;
use pla_core::pipeline::{
    enqueue_all, enqueue_on, has_interactive, process_queue_with, queued_notes, release_claims, Channel, Extractor, Outcome, PipelineSettings, DESKTOP_OWNER,
};
use pla_core::qa::engine::{self, Progress, QaError};
use pla_core::qa::tools::ToolEnv;
use pla_core::qa::{self, ToolRecord, Turn};
use pla_core::recall::inbox;
use pla_core::sync::writer::{is_writer, writer_level};
use pla_core::vault::Vault;
use rusqlite::Connection;
use serde::Serialize;

const TICK: Duration = Duration::from_secs(1);
/// Decision 5: an outside change is extracted after this long without further changes to the note.
const EXTERNAL_DELAY: Duration = Duration::from_secs(45);
/// FR-MDL-013: the model process stops after this long without requests.
pub(crate) const MODEL_IDLE_AFTER: Duration = if cfg!(target_os = "android") { PHONE_MODEL_IDLE_AFTER } else { Duration::from_secs(60) };
/// Longer than `PHONE_CONVERSATION_QUIET`: the memory step starts while the model is still up.
const PHONE_MODEL_IDLE_AFTER: Duration = Duration::from_secs(90);
/// How long the memory step waits after its result could not be kept: each try costs a model call.
/// Longer than the model's idle time, so with a full disk the model still stops.
const MEMORY_RETRY_AFTER: Duration = MODEL_IDLE_AFTER.saturating_add(Duration::from_secs(30));
/// How often this device looks for memory another device learned (MOB-MEM-001).
const DRAIN_EVERY: Duration = Duration::from_secs(60);

/// What `onTrimMemory` said (mobile M3 Task 3.6). From Android 14 these are the only two levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimLevel {
    /// PLA's screen is no longer shown: the worker already stops a model that PLA left behind
    /// (`Worker::stop_model_behind`), so nothing more happens.
    UiHidden,
    /// PLA is on the list of processes Android ends first: a model with no work stops now.
    Background,
}

impl TrimLevel {
    /// `ComponentCallbacks2.TRIM_MEMORY_*`: `UI_HIDDEN` is 20, `BACKGROUND` 40 and the older,
    /// stronger levels (up to `COMPLETE`, 80) mean at least that; the "running" levels below 20
    /// come only while PLA is in front and change nothing.
    pub fn from_android(level: i32) -> Option<Self> {
        match level {
            40.. => Some(Self::Background),
            20..=39 => Some(Self::UiHidden),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum Command {
    /// An edit made on this device (save, capture, rename): queued first (MOB-BG-008).
    Enqueue(String),
    /// An outside change that needs no waiting (a note that vanished): queued behind this device's edits.
    EnqueueExternal(String),
    /// An outside edit: queued once the note has been quiet for a while (decision 5).
    EnqueueLater(String),
    /// The phone's model permit opened (PLA came to the front, the service started): go on.
    Wake,
    /// Android is short of memory (`onTrimMemory`, MOB-PLT-006, mobile M3 Task 3.6).
    Trim(TrimLevel),
    /// A folder changed outside PLA: queue every note again (and the ones that vanished).
    Rescan,
    /// FR-SCH-014 / FR-EXT-026: stop processing (notes still queue) until resumed.
    Pause(bool),
    /// A model became available (download or chosen file): use it from now on.
    UseModel(pla_core::llm::ServerConfig),
    /// FR-MDL-019: stop and forget the model (ends llama-server), then answer, so the file can go.
    DropModel(std::sync::mpsc::Sender<()>),
    /// FR-QA-003: answer a question with the same model; extraction waits (see `WorkerHandle::ask`).
    Ask(AskJob),
    /// M6 performance: the assistant panel opened; read what every question starts with.
    Warm {
        cache_path: std::path::PathBuf,
    },
    /// FR-MEM-006: summarise the days that need it (maintenance), or `only` this day (the user
    /// asked for it again).
    Summarize {
        only: Option<chrono::NaiveDate>,
        cache_path: std::path::PathBuf,
    },
    /// Memory plan Task 10 (maintenance, after `Summarize`): the notes changed since their last
    /// read update the memory's State file, at most `NOTES_PER_WINDOW` of them.
    Infer {
        cache_path: std::path::PathBuf,
    },
    /// FR-SCH-007…011: write `week`'s report in `lang` (the week's missing summaries first).
    WeeklyReport {
        week: pla_core::report::Week,
        cache_path: std::path::PathBuf,
        lang: String,
    },
    Shutdown,
}

/// How long after an answer the background work (the notes a question interrupted, the memory
/// step) waits on the phone (mobile M3 Task 3.12). A question that stops background work finds the
/// model's prompt cache gone and reads its whole prompt again (1 600 tokens, ~50 s on the phone
/// instead of ~15 s); a conversation goes on within this time. The desktop reads a prompt in a few
/// seconds and goes on at once.
const CONVERSATION_QUIET: Duration = if cfg!(target_os = "android") { PHONE_CONVERSATION_QUIET } else { Duration::ZERO };
const PHONE_CONVERSATION_QUIET: Duration = Duration::from_secs(60);

/// One question for the assistant. `on` hears the progress; `cancel` is the Stop button.
pub struct AskJob {
    pub turn_id: String,
    pub question: String,
    pub new_topic: bool,
    pub cache_path: std::path::PathBuf,
    /// The embedding server (FR-MEM-003/005); `None` inside until its model is there.
    pub memory: crate::memory_cmds::Embeds,
    pub cancel: Arc<AtomicBool>,
    pub on: Box<dyn Fn(QaEvent) + Send>,
}

impl std::fmt::Debug for AskJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskJob").field("turn_id", &self.turn_id).finish_non_exhaustive()
    }
}

/// What the Q&A panel hears (`qa-event`), all for one `turn_id`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QaEvent {
    /// The model is choosing (no tool) or running a tool.
    Working {
        turn_id: String,
        tool: Option<String>,
    },
    Tool {
        turn_id: String,
        record: Box<ToolRecord>,
    },
    Token {
        turn_id: String,
        text: String,
    },
    Done {
        turn_id: String,
        turn: Box<Turn>,
        sources: Vec<String>,
    },
    /// `no_model`, `model` (llama-server failed) or `db`.
    Failed {
        turn_id: String,
        code: String,
        detail: String,
    },
}

/// The running worker. Dropping it (or `shutdown`) stops the current run between two model calls,
/// waits for the thread, and so drops the model host, which ends llama-server (FR-MDL-017).
pub struct WorkerHandle {
    tx: Sender<Command>,
    /// The notes sent with `Command::Enqueue`, for the run that goes on (`Worker::edits`).
    edits: Arc<Mutex<Vec<String>>>,
    stops: Stops,
    /// Stops a running summary request: a question, a model removal or closing comes first.
    interrupt: Arc<AtomicBool>,
    /// The Stop switch of the question being answered: closing the session flips it (final review C2).
    ask_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn send(&self, command: Command) {
        if let Command::Enqueue(note) = &command {
            self.edits.lock().expect("edits lock").push(note.clone());
        }
        let _ = self.tx.send(command);
    }

    /// Pauses at once, also in the middle of a run (between two model calls), then tells the thread.
    pub fn set_paused(&self, paused: bool) {
        self.stops.pause.store(paused, Ordering::SeqCst);
        if paused {
            self.interrupt.store(true, Ordering::SeqCst); // a running summary or report stops (final review I3)
        }
        self.send(Command::Pause(paused));
    }

    /// FR-MDL-019: stops the current run between two model calls (not after the whole queue), then
    /// drops the model; `done` hears when llama-server is gone (settings final review I1).
    pub fn drop_model(&self, done: Sender<()>) {
        self.stops.dropping.store(true, Ordering::SeqCst);
        self.interrupt.store(true, Ordering::SeqCst);
        self.send(Command::DropModel(done));
    }

    /// FR-QA-003: a question goes before the queue: a running extraction stops between two notes
    /// (the rest stays queued, as with a pause) and goes on after the answer.
    pub fn ask(&self, job: AskJob) {
        self.stops.asking.fetch_add(1, Ordering::SeqCst);
        self.interrupt.store(true, Ordering::SeqCst);
        *self.ask_cancel.lock().expect("ask lock") = Some(Arc::clone(&job.cancel));
        self.send(Command::Ask(job));
    }

    /// M6 performance: like a question, the read-ahead goes before the queue (between two notes).
    pub fn warm(&self, cache_path: std::path::PathBuf) {
        self.stops.warming.fetch_add(1, Ordering::SeqCst);
        self.send(Command::Warm { cache_path });
    }

    /// The phone took the model away (its service stopped or the policy paused it): the block in
    /// flight stops at its next token instead of running to its end. The note stays queued.
    /// `why` is for the log and the queue; the first one of a run counts.
    pub fn interrupt_run(&self, why: &'static str) {
        self.stops.taken.lock().expect("taken lock").get_or_insert(why);
        self.interrupt.store(true, Ordering::SeqCst);
    }

    /// Whether a question waits for its answer.
    pub fn asking(&self) -> bool {
        self.stops.asking.load(Ordering::SeqCst) > 0
    }

    /// Ends the question being answered, as its Stop button does; what was written so far is kept.
    pub fn stop_question(&self) {
        if let Some(c) = self.ask_cancel.lock().expect("ask lock").as_ref() {
            c.store(true, Ordering::SeqCst);
        }
    }

    /// The phone's PLA went behind. Returns whether a question is being answered: the service has to
    /// carry it on. Without one, and without a service already at work, whatever the model does now
    /// ends at its next token: Android ends PLA for a model that computes behind.
    pub fn left_front(&self) -> bool {
        if self.asking() {
            return true;
        }
        if !self.stops.permit.as_ref().is_some_and(|p| p.service_running()) {
            self.interrupt_run("PLA is in the background");
            self.stops.warm_cancel.store(true, Ordering::SeqCst);
        }
        false
    }

    pub fn sender(&self) -> Sender<Command> {
        self.tx.clone()
    }

    pub fn shutdown(self) {}

    fn stop(&mut self) {
        self.stops.cancel.store(true, Ordering::SeqCst);
        self.stops.warm_cancel.store(true, Ordering::SeqCst);
        self.interrupt.store(true, Ordering::SeqCst);
        self.stop_question(); // a question must not hold up a vault switch or quitting
        let _ = self.tx.send(Command::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The lasting switches that make the model wait: closing, pause, removing the model, a question.
/// Clones share them (worker, handle, report and summary loops read the same four).
#[derive(Debug, Clone, Default)]
struct Stops {
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    dropping: Arc<AtomicBool>,
    asking: Arc<AtomicUsize>,
    /// Read-aheads waiting (M6): extraction yields to them between notes; summaries and reports
    /// do not (a read-ahead is a guess, a question is not), so `reason` and `any` leave it out.
    warming: Arc<AtomicUsize>,
    /// Stops the read-ahead in flight: closing, or the phone's PLA went behind.
    warm_cancel: Arc<AtomicBool>,
    /// The phone's model permit (mobile M3 plan, Task 3.3); `None` on the desktop: always open.
    permit: Option<Arc<crate::permit::ModelPermit>>,
    /// Why the phone interrupted this run (`interrupt_run`): what it held against it may be gone
    /// again by the time the request in flight has ended.
    taken: Arc<Mutex<Option<&'static str>>>,
}

impl Stops {
    /// `reason` for a request that was stopped while it ran.
    fn stopped(&self) -> LlmError {
        let taken = *self.taken.lock().expect("taken lock");
        taken.or_else(|| self.reason()).map_or(LlmError::Cancelled, LlmError::Stopped)
    }

    fn permit_closed(&self) -> bool {
        self.permit.as_ref().is_some_and(|p| !p.allows())
    }

    /// Why the model must not be called now, first reason first; `None` when it may.
    fn reason(&self) -> Option<&'static str> {
        if self.cancel.load(Ordering::SeqCst) {
            Some("PLA is closing")
        } else if self.pause.load(Ordering::SeqCst) {
            Some("background AI is paused")
        } else if self.permit_closed() {
            let block = self.permit.as_ref().and_then(|p| p.block());
            Some(block.map_or("PLA is in the background", |why| why.for_the_log()))
        } else if self.dropping.load(Ordering::SeqCst) {
            Some("the model is being removed")
        } else if self.asking.load(Ordering::SeqCst) > 0 {
            Some("answering a question first")
        } else {
            None
        }
    }

    /// Whether a long job (summaries, the report) must stop; a pause counts when `count_pause`
    /// (a day the user asked for goes on while background AI is paused).
    fn any(&self, count_pause: bool) -> bool {
        self.cancel.load(Ordering::SeqCst)
            || self.dropping.load(Ordering::SeqCst)
            || self.asking.load(Ordering::SeqCst) > 0
            || (count_pause && self.pause.load(Ordering::SeqCst))
            || self.permit_closed()
    }
}

/// The status bar's message for a model that failed (FR-I18N-002): why it could not start, or
/// `model` with its text to copy.
fn model_failure(told: &Told, reason: String) -> String {
    told.start_error().unwrap_or_else(|| UserError::new("model", "").because(reason).into())
}

/// How one day's summary went.
enum DaySummary {
    Saved,
    /// The model answered nothing.
    Empty,
    /// The cache refused it; the day stays as it was.
    Unsaved,
}

/// FR-MEM-006: one day's notes summarised into the cache, for the maintenance and the weekly
/// report alike. A question, a model removal or closing stops the request itself (final review I3).
fn summarize_day(
    model: &mut dyn qa::ChatModel,
    cache: &Connection,
    sources: &pla_core::summary::DaySources,
    interrupt: &AtomicBool,
    saved_at: impl FnOnce() -> DateTime<FixedOffset>,
) -> Result<DaySummary, LlmError> {
    let text = pla_core::summary::summarize(model, sources, crate::notify::ui_language(), interrupt)?;
    Ok(if text.is_empty() {
        DaySummary::Empty
    } else if pla_core::summary::save(cache, sources, &text, saved_at()).is_ok() {
        DaySummary::Saved
    } else {
        DaySummary::Unsaved
    })
}

/// Lets a closing session interrupt a long run: once stopped, the next model call fails like an
/// outage, so the pipeline stops and keeps the rest queued (FR-EXT-022).
struct Cancellable<'a> {
    inner: &'a mut (dyn Extractor + Send),
    stops: &'a Stops,
}

impl Extractor for Cancellable<'_> {
    fn extract_raw(&mut self, reference: NaiveDate, text: &str) -> Result<String, LlmError> {
        if let Some(why) = self.stops.reason() {
            return Err(LlmError::Stopped(why));
        }
        if self.stops.warming.load(Ordering::SeqCst) > 0 {
            return Err(LlmError::Stopped("reading ahead for the assistant first"));
        }
        match self.inner.extract_raw(reference, text) {
            Err(LlmError::Cancelled) => Err(self.stops.stopped()),
            answer => answer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    NotInstalled,
    Off,
    /// llama-server is reading the model file (user test finding B-20).
    Starting,
    Running,
    /// It could not start, the second try included (FR-MDL-014): the page offers another file.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorkerStatus {
    pub queued: usize,
    pub model: ModelState,
    pub busy: bool,
    pub last_error: Option<String>,
    /// Items added since the app started (the task panel arrives in F4b).
    pub added: usize,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AddedItem {
    pub kind: String,
    pub id: String,
    pub title: String,
}

type AddedListener = Box<dyn Fn(&[AddedItem]) + Send>;
/// A day summarised (`None`) or why it was not (`no_model`, `busy`, `no_notes`, `model`).
type SummaryListener = Box<dyn Fn(&str, Option<&str>) + Send>;

/// How a weekly report went (FR-SCH-007…011, -015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportOutcome {
    /// Written at this vault path.
    Written(String),
    /// It was there already (FR-SCH-010).
    Exists,
    /// The vault had nothing by the end of that week (`report::had_begun`), or the index has not
    /// read it yet: the scheduler asks again later; no failure.
    NothingYet,
    /// Paused, asked a question or closing: the scheduler asks again later; no failure.
    Busy,
    /// Writing failed; `attempts` today (a second one is shown to the user, FR-SCH-015).
    Failed { attempts: i64, reason: String },
}

type ReportListener = Box<dyn Fn(pla_core::report::Week, &ReportOutcome) + Send>;

type Notify = Box<dyn Fn(&WorkerStatus) + Send>;

/// What the page was told last. The model host shares it: from inside a request that holds the
/// worker it says that its server starts, and how that went (user test finding B-20). So the model's
/// state is kept here, and what the worker sends takes it from here.
#[derive(Clone)]
struct Told(Arc<Mutex<LastWord>>);

struct LastWord {
    notify: Notify,
    status: WorkerStatus,
    /// Why the model's server could not start, as the page reads it; until one starts or another
    /// model comes (FR-MDL-014).
    start_error: Option<String>,
}

impl Told {
    fn new(notify: Notify, status: WorkerStatus) -> Self {
        Self(Arc::new(Mutex::new(LastWord { notify, status, start_error: None })))
    }

    fn send(&self, status: &WorkerStatus) {
        let last = &mut *self.0.lock().expect("told lock");
        last.status = WorkerStatus { model: last.status.model, ..status.clone() };
        (last.notify)(&last.status);
    }

    /// The model's state between requests, told with the next `send`: `Off` is `Failed` while the
    /// last start failed.
    fn settle(&self, model: ModelState) -> ModelState {
        let last = &mut *self.0.lock().expect("told lock");
        last.status.model = if model == ModelState::Off && last.start_error.is_some() { ModelState::Failed } else { model };
        last.status.model
    }

    fn start_error(&self) -> Option<String> {
        self.0.lock().expect("told lock").start_error.clone()
    }

    /// Another model, or none: how the last one started says nothing about it.
    fn forget_start(&self) {
        self.0.lock().expect("told lock").start_error = None;
    }

    fn start_listener(&self) -> pla_core::llm::OnStart {
        let told = self.clone();
        Box::new(move |step| {
            let last = &mut *told.0.lock().expect("told lock");
            (last.status.model, last.start_error) = match step {
                ServerStart::Starting => (ModelState::Starting, None),
                ServerStart::Running => (ModelState::Running, None),
                ServerStart::Failed(e) => (ModelState::Failed, Some(ue(e))),
            };
            (last.notify)(&last.status);
        })
    }
}
type Clock = Box<dyn Fn() -> DateTime<FixedOffset> + Send>;
type MemoryWriter = Box<dyn Fn(&Connection) -> bool + Send>;
type ExtractorFactory = Box<dyn Fn(pla_core::llm::ServerConfig) -> Box<dyn Extractor + Send> + Send>;

/// Where what the conversation taught goes (MOB-MEM-001).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemoryRoute {
    /// Into the memory files: sync is off, or this device is the writer.
    Write,
    /// Through the sync log to the writer device.
    Propose,
    /// Nowhere yet: the writer's PLA is too old to read a proposal and would lose it.
    Wait,
}

pub struct Worker {
    vault: Vault,
    conn: Connection,
    extractor: Option<Box<dyn Extractor + Send>>,
    make_extractor: ExtractorFactory,
    told: Told,
    clock: Clock,
    external_delay: Duration,
    later: HashMap<String, Instant>,
    /// Notes edited on this device whose command has not been handled yet. A run may take hours and
    /// reads no command meanwhile, so it takes them from here before each note (user test finding Y9).
    edits: Arc<Mutex<Vec<String>>>,
    /// What a run took from `edits`: the command that follows has nothing left to queue.
    taken: Vec<String>,
    /// Queued notes wait for another device's claim or for the first sync round (M5 Task 5.6, 5.8):
    /// the tick runs the queue again once they may go on.
    deferred: bool,
    status: WorkerStatus,
    stops: Stops,
    interrupt: Arc<AtomicBool>,
    on_added: Option<AddedListener>,
    /// Hears each day summarised (the note's box refreshes).
    on_summary: Option<SummaryListener>,
    /// Hears each weekly report written or not.
    on_report: Option<ReportListener>,
    /// Reads titles of added items while the main connection is busy in the pipeline.
    reader: Option<Connection>,
    /// The memory files as they were at the conversation's first question; kept until the next
    /// new topic, so a note written meanwhile does not change the prompt the server has cached.
    /// The vault is fixed for a worker: a vault switch starts a new one, with no snapshot.
    recall: Option<pla_core::recall::Recall>,
    /// The memory step waits this long after pla.db or a memory file failed (`MEMORY_RETRY_AFTER`).
    memory_retry: Duration,
    /// No memory step before this, after pla.db or a memory file failed.
    memory_paused: Option<Instant>,
    /// When the memory other devices learned was last looked for (`DRAIN_EVERY`).
    last_drain: Option<Instant>,
    /// The last sync round when this worker was made: a round of an earlier run (`others_read`).
    round_before: Option<u64>,
    /// Background work waits this long after the last answer (`CONVERSATION_QUIET`).
    conversation_quiet: Duration,
    /// When the last question ended, or the panel opened and read ahead for the next one.
    last_answer: Option<Instant>,
    /// The notes a question interrupted wait for the conversation to go quiet.
    resume_after_quiet: bool,
    /// Memory files PLA writes are its own: the watcher must not take them for the user's edits.
    self_writes: Option<Arc<crate::watcher::SelfWrites>>,
    /// Whether this device writes the memory files; `None`: `writes_memory` answers.
    memory_writer: Option<MemoryWriter>,
    /// This device, when the session knows it; `None`: read from PLA's own folder when needed.
    device: Option<Device>,
    /// The model file the extractor runs, when known: on the phone a missing one closes the permit.
    model_file: Option<std::path::PathBuf>,
    /// Hears that the phone should start its foreground service (`ModelPermit::wants_service`).
    on_runtime_wanted: Option<Box<dyn Fn() + Send>>,
    /// The device's free memory in MiB, asked before and after a question's vector.
    free_ram: fn() -> Option<u64>,
}

impl Worker {
    pub fn new(vault: Vault, conn: Connection, mut extractor: Option<Box<dyn Extractor + Send>>, notify: Notify) -> Self {
        let model = if extractor.is_some() { ModelState::Off } else { ModelState::NotInstalled };
        let reader = conn.path().and_then(|p| Connection::open(p).ok());
        let interrupt = Arc::new(AtomicBool::new(false));
        let status = WorkerStatus { queued: 0, model, busy: false, last_error: None, added: 0, paused: false };
        let told = Told::new(notify, status.clone());
        if let Some(x) = extractor.as_mut() {
            x.set_interrupt(Arc::clone(&interrupt));
            x.set_start_listener(told.start_listener());
        }
        let round_before = pla_core::sync::cycle::status(&conn).ok().and_then(|s| s.last_sync_ms);
        Self {
            vault,
            conn,
            extractor,
            make_extractor: Box::new(|cfg| Box::new(pla_core::llm::ModelHost::new(cfg, MODEL_IDLE_AFTER)) as Box<dyn Extractor + Send>),
            told,
            clock: Box::new(|| Local::now().fixed_offset()),
            external_delay: EXTERNAL_DELAY,
            later: HashMap::new(),
            edits: Arc::default(),
            taken: Vec::new(),
            deferred: false,
            stops: Stops::default(),
            interrupt,
            on_added: None,
            on_summary: None,
            on_report: None,
            reader,
            recall: None,
            memory_retry: MEMORY_RETRY_AFTER,
            memory_paused: None,
            last_drain: None,
            round_before,
            conversation_quiet: CONVERSATION_QUIET,
            last_answer: None,
            resume_after_quiet: false,
            self_writes: None,
            memory_writer: None,
            device: None,
            model_file: None,
            on_runtime_wanted: None,
            free_ram: crate::platform::available_ram_mb,
            status,
        }
    }

    /// The free memory for tests.
    #[cfg(test)]
    fn with_free_ram(mut self, free_ram: fn() -> Option<u64>) -> Self {
        self.free_ram = free_ram;
        self
    }

    /// `CONVERSATION_QUIET` for tests.
    #[cfg(test)]
    fn with_conversation_quiet(mut self, quiet: Duration) -> Self {
        self.conversation_quiet = quiet;
        self
    }

    /// Whether a conversation may go on: an answer came less than `conversation_quiet` ago.
    fn in_conversation(&self) -> bool {
        self.last_answer.is_some_and(|t| t.elapsed() < self.conversation_quiet)
    }

    /// `MEMORY_RETRY_AFTER` for tests.
    #[cfg(test)]
    fn with_memory_retry(mut self, after: Duration) -> Self {
        self.memory_retry = after;
        self
    }

    pub fn with_added_listener(mut self, listener: AddedListener) -> Self {
        self.on_added = Some(listener);
        self
    }

    pub fn with_summary_listener(mut self, listener: SummaryListener) -> Self {
        self.on_summary = Some(listener);
        self
    }

    pub fn with_report_listener(mut self, listener: ReportListener) -> Self {
        self.on_report = Some(listener);
        self
    }

    pub fn with_extractor_factory(mut self, f: ExtractorFactory) -> Self {
        self.make_extractor = f;
        self
    }

    pub fn with_external_delay(mut self, delay: Duration) -> Self {
        self.external_delay = delay;
        self
    }

    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub fn with_self_writes(mut self, own: Arc<crate::watcher::SelfWrites>) -> Self {
        self.self_writes = Some(own);
        self
    }

    /// Who writes the memory files, instead of the devices' own agreement (`writes_memory`).
    pub fn with_memory_writer(mut self, writer: MemoryWriter) -> Self {
        self.memory_writer = Some(writer);
        self
    }

    /// This device, whose place among the vault's devices says who writes the memory files.
    pub fn with_device(mut self, device: Option<Device>) -> Self {
        self.device = device;
        self
    }

    /// The phone's model permit: model work only while it is open (mobile M3 plan, Task 3.3).
    pub fn with_permit(mut self, permit: Arc<crate::permit::ModelPermit>) -> Self {
        self.stops.permit = Some(permit);
        self
    }

    pub fn with_model_file(mut self, model: Option<std::path::PathBuf>) -> Self {
        self.model_file = model;
        self
    }

    pub fn with_runtime_listener(mut self, listener: Box<dyn Fn() + Send>) -> Self {
        self.on_runtime_wanted = Some(listener);
        self
    }

    /// Background AI is paused from the start (FR-SCH-014): what the worker does first starts no model.
    pub fn with_paused(mut self, paused: bool) -> Self {
        self.status.paused = paused;
        self.stops.pause.store(paused, Ordering::SeqCst);
        self
    }

    pub fn spawn(self) -> WorkerHandle {
        let (tx, rx) = mpsc::channel();
        let (stops, interrupt, edits) = (self.stops.clone(), Arc::clone(&self.interrupt), Arc::clone(&self.edits));
        let join = std::thread::Builder::new().name("pla-worker".into()).spawn(move || self.run(rx)).expect("spawn worker");
        WorkerHandle { tx, edits, stops, interrupt, ask_cancel: Arc::new(Mutex::new(None)), join: Some(join) }
    }

    fn run(mut self, rx: Receiver<Command>) {
        // Catch-up: notes changed while PLA was closed (FR-VLT-014), unfinished work (FR-EXT-022).
        // Claims left by a run that died are this worker's own unfinished notes.
        if let Err(e) = release_claims(&self.conn, DESKTOP_OWNER) {
            self.status.last_error = Some(ue(e));
        }
        let now = (self.clock)();
        if let Err(e) = enqueue_all(&self.vault, &self.conn, now) {
            self.status.last_error = Some(ue(e));
        }
        self.process();
        loop {
            match rx.recv_timeout(TICK) {
                Ok(Command::Enqueue(note)) => {
                    self.later.remove(&note);
                    if let Some(i) = self.taken.iter().position(|n| *n == note) {
                        self.taken.swap_remove(i);
                    } else {
                        let mut edits = self.edits.lock().expect("edits lock");
                        if let Some(i) = edits.iter().position(|n| *n == note) {
                            edits.remove(i);
                        }
                        drop(edits);
                        self.enqueue_now(&note, Channel::Interactive);
                    }
                    self.process();
                }
                Ok(Command::EnqueueExternal(note)) => {
                    self.later.remove(&note);
                    self.enqueue_now(&note, Channel::Auto);
                    self.process();
                }
                Ok(Command::Wake) => self.process(),
                Ok(Command::Trim(level)) => self.trim(level),
                Ok(Command::EnqueueLater(note)) => {
                    self.later.insert(note, Instant::now());
                }
                Ok(Command::Pause(paused)) => {
                    self.stops.pause.store(paused, Ordering::SeqCst);
                    self.status.paused = paused;
                    if !paused {
                        self.process();
                    } else {
                        self.publish();
                    }
                }
                Ok(Command::UseModel(cfg)) => {
                    self.model_file = Some(cfg.model.clone());
                    if let Some(permit) = self.phone_permit() {
                        if permit.block() == Some(crate::runtime_policy::PauseReason::NoModel) {
                            permit.set_block(None);
                        }
                    }
                    let mut extractor = (self.make_extractor)(cfg);
                    extractor.set_interrupt(Arc::clone(&self.interrupt));
                    extractor.set_start_listener(self.told.start_listener());
                    self.told.forget_start();
                    self.extractor = Some(extractor);
                    self.status.model = self.model_state();
                    self.status.last_error = None;
                    self.process();
                }
                Ok(Command::DropModel(done)) => {
                    self.extractor = None; // dropping the host ends llama-server
                    self.told.forget_start();
                    self.stops.dropping.store(false, Ordering::SeqCst);
                    self.status.model = self.model_state();
                    self.status.last_error = None; // the interrupted run's "being removed" is no error
                    self.publish();
                    let _ = done.send(());
                }
                Ok(Command::Ask(job)) => {
                    self.ask(job);
                    self.stops.asking.fetch_sub(1, Ordering::SeqCst);
                    if self.in_conversation() {
                        self.resume_after_quiet = true; // the phone: after the conversation
                    } else {
                        self.process(); // what the question interrupted
                    }
                }
                Ok(Command::Warm { cache_path }) => {
                    self.warm(&cache_path);
                    self.stops.warming.fetch_sub(1, Ordering::SeqCst);
                    self.process();
                }
                Ok(Command::Summarize { only, cache_path }) => {
                    self.summarize(only, &cache_path);
                    self.process(); // what the summaries waited for
                }
                Ok(Command::Infer { cache_path }) => {
                    self.infer(&cache_path);
                    self.process(); // what the inference waited for
                }
                Ok(Command::WeeklyReport { week, cache_path, lang }) => {
                    let outcome = self.weekly_report(week, &cache_path, &lang);
                    if let Some(listener) = &self.on_report {
                        listener(week, &outcome);
                    }
                    self.process();
                }
                Ok(Command::Rescan) => {
                    if let Err(e) = enqueue_all(&self.vault, &self.conn, (self.clock)()) {
                        self.status.last_error = Some(ue(e));
                    }
                    self.process();
                }
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if self.resume_after_quiet && !self.in_conversation() {
                        self.resume_after_quiet = false;
                        self.process();
                    }
                    self.tick();
                }
            }
            if !self.later.is_empty() {
                self.flush_quiet_external_changes();
            }
            self.remember_queued();
        }
    }

    /// MOB-PLT-006: on `Background` a model with no work it may do now is stopped, so Android
    /// does not end PLA for its memory. Work that may go on (the service runs) keeps it.
    fn trim(&mut self, level: TrimLevel) {
        if level != TrimLevel::Background {
            return;
        }
        let may_work = self.phone_permit().is_none_or(|p| p.allows());
        let waiting = self.due();
        if may_work && waiting > 0 && !self.status.paused {
            return;
        }
        if let Some(x) = self.extractor.as_mut() {
            x.stop_model();
        }
        self.status.model = self.model_state();
        self.publish();
    }

    /// The model does not outlive PLA's time in front or its service. Android checks every five
    /// minutes what the processes of an app behind have computed, and for a process an app started
    /// itself it counts everything since that process began, also what it did while PLA was in front.
    /// One answered question is over that limit (25 % of five minutes), so a model that waits here for
    /// the next question gets PLA ended ("excessive cpu"). An edit whose service may still start keeps
    /// the model. Called about a second after leaving, when what the page saves then has arrived.
    fn stop_model_behind(&mut self) {
        let Some(permit) = self.phone_permit() else { return };
        let left_it_running = self.extractor.as_ref().is_some_and(|x| x.is_running()) && !permit.present();
        if left_it_running && !permit.wants_service(has_interactive(&self.conn).unwrap_or(false)) {
            if let Some(x) = self.extractor.as_mut() {
                x.stop_model();
            }
        }
    }

    fn tick(&mut self) {
        if let Some(x) = self.extractor.as_mut() {
            x.tick();
        }
        self.stop_model_behind();
        if self.deferred && self.deferred_may_go_on() {
            self.process();
        }
        if self.last_drain.is_none_or(|t| t.elapsed() >= DRAIN_EVERY) && self.others_read() {
            self.last_drain = Some(Instant::now());
            self.drain_inbox();
        }
        let model = self.model_state();
        if model != self.status.model {
            self.status.model = model;
            self.publish();
        }
    }

    fn flush_quiet_external_changes(&mut self) {
        let due: Vec<String> = self.later.iter().filter(|(_, at)| at.elapsed() >= self.external_delay).map(|(n, _)| n.clone()).collect();
        if due.is_empty() {
            return;
        }
        for note in &due {
            self.later.remove(note);
            self.enqueue_now(note, Channel::Auto);
        }
        self.process();
    }

    fn enqueue_now(&mut self, note: &str, channel: Channel) {
        if let Err(e) = enqueue_on(&self.conn, note, channel, (self.clock)()) {
            self.status.last_error = Some(ue(e));
        }
    }

    /// The permit when it is the phone's (the desktop's never closes).
    fn phone_permit(&self) -> Option<&Arc<crate::permit::ModelPermit>> {
        self.stops.permit.as_ref().filter(|p| !p.is_always())
    }

    /// The phone side of a run (mobile M3 plan, Task 3.3): a model file that is gone closes the
    /// permit (no service starts for it, the queue stays), and an edit made here while PLA is in
    /// front asks for the foreground service, which carries it on in the background. While background
    /// AI is paused nothing would go on there: it is asked for when the user resumes.
    fn check_phone_permit(&mut self) {
        let Some(permit) = self.phone_permit().cloned() else { return };
        if self.extractor.is_some() && self.model_file.as_ref().is_some_and(|m| !m.is_file()) {
            permit.set_block(Some(crate::runtime_policy::PauseReason::NoModel));
            self.extractor = None; // the model must be set up again (FR-SET-010)
        }
        if self.extractor.is_some() && !self.status.paused && permit.wants_service(has_interactive(&self.conn).unwrap_or(false)) {
            if let Some(listener) = &self.on_runtime_wanted {
                listener();
            }
        }
    }

    /// The queue's notes that may be extracted now (not waiting for another device).
    fn due(&self) -> usize {
        pla_core::pipeline::due_count(&self.conn, (self.clock)()).unwrap_or(0)
    }

    fn deferred_may_go_on(&self) -> bool {
        let now = (self.clock)();
        let synced = !pla_core::sync::join::extraction_waits(&self.conn).unwrap_or(false);
        synced && (self.due() > 0 || pla_core::pipeline::next_deferred(&self.conn, now).ok().flatten().is_none_or(|t| t <= now))
    }

    /// Whether queued notes are left that only wait (for a claim, or for the first sync round).
    fn waits_for_sync(&self) -> bool {
        let waits = pla_core::sync::join::extraction_waits(&self.conn).unwrap_or(false);
        let queued = queued_notes(&self.conn).map_or(0, |q| q.len());
        queued > 0 && (waits || queued > self.due())
    }

    fn process(&mut self) {
        self.check_phone_permit();
        if self.status.paused || self.stops.permit_closed() {
            self.status.model = self.model_state();
            self.status.queued = self.due();
            self.publish();
            return; // FR-EXT-026: keep queuing, do not process (the phone: until the permit opens)
        }
        if let Some(extractor) = self.extractor.as_mut() {
            // A new run: an earlier stop is spent. Whoever stops this one sets a lasting flag too
            // (pause, dropping, asking, cancel), which `Cancellable` reads before every call.
            self.interrupt.store(false, Ordering::SeqCst);
            *self.stops.taken.lock().expect("taken lock") = None;
            self.status.busy = true;
            self.status.queued = pla_core::pipeline::due_count(&self.conn, (self.clock)()).unwrap_or(0);
            self.told.send(&self.status); // field borrows: the extractor stays borrowed
            let now = (self.clock)();
            let mut guarded = Cancellable { inner: extractor.as_mut(), stops: &self.stops };
            let (reader, listener, told) = (&self.reader, &self.on_added, &self.told);
            // what is left is published after every note: the phone's runtime notification counts down
            let mut live = self.status.clone();
            // Each note's additions are reported as soon as it is done (FR-EXT-015), not at the end of a long run.
            let mut on_note = |_: &str, outcomes: &[Outcome]| {
                let items: Vec<AddedItem> = outcomes
                    .iter()
                    .filter_map(|o| match o {
                        Outcome::Added(item) => reader.as_ref().and_then(|c| describe(c, item)),
                        _ => None,
                    })
                    .collect();
                live.added += outcomes.iter().filter(|o| matches!(o, Outcome::Added(_))).count();
                live.queued = live.queued.saturating_sub(1);
                told.send(&live);
                if let (Some(listener), false) = (listener, items.is_empty()) {
                    listener(&items);
                }
            };
            let (edits, taken) = (&self.edits, &mut self.taken);
            let mut edited = || {
                let notes = std::mem::take(&mut *edits.lock().expect("edits lock"));
                taken.extend(notes.iter().cloned());
                notes
            };
            let result = process_queue_with(&self.vault, &mut self.conn, &mut guarded, &PipelineSettings::default(), now, &mut edited, &mut on_note);
            self.status.added = live.added;
            match result {
                // pla-core hands the model's failure over as text: the code says what, the text is copied
                Ok(report) => self.status.last_error = report.model_error.map(|reason| model_failure(&self.told, reason)),
                Err(e) => {
                    self.status.last_error = Some(ue(e));
                    self.taken.clear(); // perhaps not queued: their commands do it
                }
            }
            if self.stops.pause.load(Ordering::SeqCst) {
                self.status.paused = true; // stopped by a pause, not by a failure
                self.status.last_error = None;
            }
            let taken = self.stops.taken.lock().expect("taken lock").is_some() || self.stops.permit_closed();
            if taken || self.stops.asking.load(Ordering::SeqCst) > 0 || self.stops.warming.load(Ordering::SeqCst) > 0 {
                self.status.last_error = None; // stopped for a question or by the phone; it goes on afterwards
            }
            self.status.busy = false;
            self.deferred = self.waits_for_sync();
        }
        self.status.model = self.model_state();
        self.status.queued = self.due();
        self.publish();
    }

    /// FR-SCH-007…011: the week's report. Its days without a fresh summary are summarised first
    /// (the model reads summaries, not notes, FR-SCH-008); without a model, or when it fails, the
    /// report still comes with the numbers. Never overwrites (FR-SCH-010).
    fn weekly_report(&mut self, week: pla_core::report::Week, cache_path: &std::path::Path, lang: &str) -> ReportOutcome {
        let lang = pla_core::lang::Lang::from_code(lang);
        use pla_core::report::{self, NoHighlights};
        if report::report_exists(&self.vault, week) {
            return ReportOutcome::Exists;
        }
        if self.status.paused || self.stops.pause.load(Ordering::SeqCst) {
            return ReportOutcome::Busy; // background AI paused (FR-SCH-014): later
        }
        let now = (self.clock)();
        let fail = |conn: &Connection, reason: String| {
            let attempts = pla_core::jobs::record_failure(conn, pla_core::jobs::WEEKLY_REPORT, now, &reason).unwrap_or(2);
            ReportOutcome::Failed { attempts, reason }
        };
        let cache = match pla_core::db::connect(cache_path) {
            Ok(c) => c,
            Err(e) => return fail(&self.conn, ue(e)),
        };
        match report::had_begun(&self.conn, &cache, &self.vault.config.folders, week) {
            Ok(true) => {}
            Ok(false) => return ReportOutcome::NothingYet,
            Err(e) => return fail(&self.conn, ue(e)),
        }
        self.interrupt.store(false, Ordering::SeqCst);
        self.status.busy = true;
        self.told.send(&self.status);
        let folders = self.vault.config.folders.clone();
        // a question, a pause, a model removal or closing: later (final review I3)
        let stops = self.stops.clone(); // read while the model borrows the extractor
        let interrupted = move || stops.any(true);
        let mut highlights: Result<String, NoHighlights> = Err(NoHighlights::NoModel);
        let mut busy = false;
        let mut model_error: Option<String> = None;
        let mut summarised: Vec<String> = Vec::new();
        if let Some(model) = self.extractor.as_mut().and_then(|x| x.chat_model()) {
            // the days before today, as the maintenance does: today is not over (final review M1)
            let last = week.sunday().min(now.date_naive() - chrono::Duration::days(1));
            let mut day = week.monday();
            while day <= last && model_error.is_none() {
                if interrupted() {
                    busy = true;
                    break;
                }
                let fresh = pla_core::summary::get(&cache, &folders, day).ok().flatten().is_some_and(|s| !s.stale);
                if let Ok(sources) = pla_core::summary::sources(&cache, &folders, day) {
                    if !fresh && !sources.notes.is_empty() {
                        match summarize_day(model, &cache, &sources, &self.interrupt, || now) {
                            Ok(DaySummary::Saved) => summarised.push(day.format("%Y-%m-%d").to_string()),
                            Ok(DaySummary::Empty | DaySummary::Unsaved) => {}
                            Err(LlmError::Cancelled) => busy = true,
                            // the model is not answering: no more days (final review I2)
                            Err(e) => model_error = Some(e.to_string()),
                        }
                    }
                }
                if busy {
                    break;
                }
                day += chrono::Duration::days(1);
            }
            if !busy && model_error.is_none() {
                let summaries = report::week_summaries(&cache, week).unwrap_or_default();
                highlights = if summaries.is_empty() {
                    Err(NoHighlights::NoSummaries)
                } else if interrupted() {
                    busy = true;
                    Err(NoHighlights::Failed)
                } else {
                    match model.complete(&report::highlights_request(week, &summaries, lang), &self.interrupt) {
                        Ok(raw) => {
                            report::clean_highlights(&raw).ok_or(NoHighlights::Failed).inspect_err(|_| model_error = Some("no points in the answer".into()))
                        }
                        Err(LlmError::Cancelled) => {
                            busy = true;
                            Err(NoHighlights::Failed)
                        }
                        Err(e) => {
                            model_error = Some(e.to_string());
                            Err(NoHighlights::Failed)
                        }
                    }
                };
            }
        } else if report::week_summaries(&cache, week).map(|s| s.is_empty()).unwrap_or(true) {
            highlights = Err(NoHighlights::NoSummaries);
        }
        // an open note's summary box hears of its day (final review M1)
        if let Some(listener) = &self.on_summary {
            for d in &summarised {
                listener(d, None);
            }
        }
        let first_failure =
            model_error.is_some() && pla_core::jobs::failures_today(&self.conn, pla_core::jobs::WEEKLY_REPORT, now.date_naive()).unwrap_or(0) == 0;
        let outcome = if busy {
            ReportOutcome::Busy
        } else if let (true, Some(reason)) = (first_failure, model_error.clone()) {
            // a model that fails once is asked again later; the second time the numbers come alone
            // (final review I2), so a passing hiccup never leaves a report without its points
            let reason = model_failure(&self.told, reason);
            self.status.last_error = Some(reason.clone());
            fail(&self.conn, reason)
        } else {
            match report::week_stats(&self.conn, week) {
                Err(e) => fail(&self.conn, ue(e)),
                Ok(stats) => {
                    let text = report::render(week, lang, highlights.as_deref().map_err(|e| *e), &stats);
                    match report::write_report(&self.vault, week, &text) {
                        Ok(Some(rel)) => {
                            let _ = pla_core::jobs::record_success(&self.conn, pla_core::jobs::WEEKLY_REPORT, now);
                            ReportOutcome::Written(rel)
                        }
                        Ok(None) => ReportOutcome::Exists,
                        Err(e) => fail(&self.conn, ue(e)),
                    }
                }
            }
        };
        self.status.busy = false;
        self.status.model = self.model_state();
        self.publish();
        outcome
    }

    /// FR-MEM-006/007: one day at a time, newest first; a question, a pause or closing stops it
    /// between two days (the rest waits for the next maintenance). Only cache.db is written.
    fn summarize(&mut self, only: Option<chrono::NaiveDate>, cache_path: &std::path::Path) {
        // a day the user asked for always hears how it went (final review I2)
        let tell = |listener: &Option<SummaryListener>, why: &str| {
            if let (Some(day), Some(l)) = (only, listener) {
                l(&day.format("%Y-%m-%d").to_string(), Some(why));
            }
        };
        if self.status.paused && only.is_none() {
            return; // background AI paused (FR-SCH-014); a day the user asks for still goes
        }
        self.interrupt.store(false, Ordering::SeqCst);
        let Some(model) = self.extractor.as_mut().and_then(|x| x.chat_model()) else {
            tell(&self.on_summary, "no_model");
            return;
        };
        let Ok(cache) = pla_core::db::connect(cache_path) else {
            tell(&self.on_summary, "model");
            return;
        };
        let folders = self.vault.config.folders.clone();
        let today = (self.clock)().date_naive();
        let days = match only {
            Some(d) => vec![d],
            None => pla_core::summary::plan(&cache, &folders, today).unwrap_or_default(),
        };
        for day in days {
            if self.stops.any(only.is_none()) {
                tell(&self.on_summary, "busy");
                break;
            }
            let Ok(sources) = pla_core::summary::sources(&cache, &folders, day) else { continue };
            if sources.notes.is_empty() {
                tell(&self.on_summary, "no_notes");
                continue;
            }
            self.status.busy = true;
            self.told.send(&self.status);
            match summarize_day(model, &cache, &sources, &self.interrupt, &self.clock) {
                Ok(DaySummary::Saved) => {
                    if let Some(listener) = &self.on_summary {
                        listener(&day.format("%Y-%m-%d").to_string(), None);
                    }
                }
                Ok(DaySummary::Unsaved) => {}
                Ok(DaySummary::Empty) => tell(&self.on_summary, "model"),
                Err(LlmError::Cancelled) => {
                    tell(&self.on_summary, "busy");
                    break;
                }
                Err(e) => {
                    // the model is not answering: the next maintenance tries again, and it shows
                    self.status.last_error = Some(ue(e));
                    tell(&self.on_summary, "model");
                    break;
                }
            }
        }
        self.status.busy = false;
        self.status.model = self.model_state();
        self.publish();
    }

    /// Memory plan Task 10: one changed note at a time into the memory's State file, as the day
    /// summaries go: a question, a pause or closing stops it between two notes (the rest waits for
    /// the next maintenance, as the notes stay unread).
    fn infer(&mut self, cache_path: &std::path::Path) {
        use pla_core::recall::infer;
        if !self.writes_memory() {
            return; // with sync one device keeps the memory files (MOB-SYN-011)
        }
        if self.status.paused {
            return; // background AI paused (FR-SCH-014)
        }
        self.interrupt.store(false, Ordering::SeqCst);
        let Some(model) = self.extractor.as_mut().and_then(|x| x.chat_model()) else { return };
        let Ok(cache) = pla_core::db::connect(cache_path) else { return };
        let now = (self.clock)();
        let notes = infer::changed_notes(&cache, &self.conn, &self.vault.config.folders, now, infer::NOTES_PER_WINDOW);
        if notes.is_empty() {
            return;
        }
        // the lines the user deleted since are rejected first, so they are not written again
        if let Err(e) = pla_core::recall::reconcile(&self.vault, &self.conn) {
            self.status.last_error = Some(ue(e));
            self.publish();
            return;
        }
        let lang = crate::notify::ui_language();
        let mut written = 0;
        for note in &notes {
            if self.stops.any(true) {
                break;
            }
            self.status.busy = true;
            self.told.send(&self.status);
            match infer::infer_note(&self.vault, &self.conn, model, note, now, lang, &self.interrupt) {
                Ok(n) => written += n,
                Err(infer::InferError::Model(LlmError::Cancelled)) => break,
                Err(e) => {
                    // the model or a memory file failed: the next maintenance tries again, and it shows
                    self.status.last_error = Some(ue(e));
                    break;
                }
            }
        }
        if written > 0 {
            if let Err(e) = infer::stamp(&self.vault, written, now, lang) {
                self.status.last_error = Some(ue(e));
            }
        }
        self.status.busy = false;
        self.status.model = self.model_state();
        self.publish();
    }

    /// Starts the model and lets it read the shared start of the prompt. Not while paused (it is
    /// work nobody asked for yet); a failure is left to the question, which reports it.
    fn warm(&mut self, cache_path: &std::path::Path) {
        if self.status.paused {
            return;
        }
        self.stops.warm_cancel.store(false, Ordering::SeqCst);
        // after the switch is cleared: PLA may have closed or gone behind before this read-ahead's turn
        if self.stops.cancel.load(Ordering::SeqCst) || self.phone_permit().is_some_and(|p| !p.present()) {
            return;
        }
        let Some(model) = self.extractor.as_mut().and_then(|x| x.chat_model()) else { return };
        let Ok(cache) = pla_core::db::connect(cache_path) else { return };
        // the same snapshot the next question of this conversation reads (a new topic loads again)
        let recall = &*self.recall.get_or_insert_with(|| pla_core::recall::load(&self.vault));
        // only closing and leaving PLA stop it: a question that comes meanwhile wants it finished
        let _ = engine::warm(model, &cache, &crate::qa_cmds::persona(), (self.clock)(), recall, &self.vault.config.folders.memory, &self.stops.warm_cancel);
        // A question is about to come: on the phone a turn left from an earlier run waits too, or
        // its memory step would throw away the prompt the model just read (`CONVERSATION_QUIET`).
        self.last_answer = Some(Instant::now());
        let model = self.model_state();
        if model != self.status.model {
            self.status.model = model;
            self.publish();
        }
    }

    /// FR-QA-003…016 on the worker thread, which owns the model and pla.db (tools write there).
    fn ask(&mut self, job: AskJob) {
        let AskJob { turn_id, question, new_topic, cache_path, memory, cancel, on } = job;
        let fail = |code: &str, detail: String| on(QaEvent::Failed { turn_id: turn_id.clone(), code: code.into(), detail });
        // FR-MEM: the memory is read once per conversation, at its first question
        if new_topic || self.recall.is_none() {
            self.recall = Some(pla_core::recall::load(&self.vault));
        }
        let phone = self.phone_permit().is_some();
        let plan = crate::memory_cmds::vector_plan(phone, self.extractor.as_ref().is_some_and(|x| x.is_running()), (self.free_ram)());
        let Some(model) = self.extractor.as_mut().and_then(|x| x.chat_model()) else {
            fail("no_model", String::new());
            return;
        };
        let cache = match pla_core::db::connect(&cache_path) {
            Ok(c) => c,
            Err(e) => return fail("db", ue(e)),
        };
        let turns = qa::follow_up(&self.conn, new_topic).unwrap_or_default();
        let previous = turns.last().map(|t| t.turn_id.clone()).filter(|_| pla_core::recall::extract::points_back(&question));
        // FR-MEM-003: chunks still waiting are embedded first, at most 10 s (the rest later), then
        // the question's own vector joins the keyword search. The phone leaves the waiting chunks to
        // the indexer and, short of memory, the vector too (MOB-MEM-003).
        // Busy from here on: the panel shows it and the indexer leaves the CPU to the question.
        self.status.busy = true;
        self.told.send(&self.status);
        let mut vector: Option<(Vec<f32>, String)> = None;
        let mut embeds = (plan == VectorPlan::Embed).then(|| memory.lock().expect("embeds lock"));
        if let Some(embedder) = embeds.as_mut().and_then(|e| e.as_mut()) {
            let ahead = Duration::from_secs(if phone { 0 } else { 10 });
            let pending = pla_core::memory::embed_pending(&cache, embedder.as_mut(), 8, Instant::now() + ahead, &cancel);
            // a server that could not start is not asked again for the question (final review I2)
            let server_down = matches!(pending, Err(pla_core::memory::EmbedError::Model(ref e)) if !matches!(e, LlmError::Status(_) | LlmError::Cancelled));
            if !server_down {
                match embedder.embed(&[pla_core::memory::query_text(&question)], &cancel) {
                    Ok(mut v) => vector = v.pop().map(|v| (v, embedder.model_id().to_owned())),
                    Err(LlmError::Cancelled) => {}
                    Err(e) => crate::applog::error(&format!("the question got no vector, searching by words: {e}")),
                }
            }
            // the chat model answers next; both together are the RAM peak, worth a cold start next
            // time only when memory is short (tests always release, to see it happen)
            if cfg!(test) || crate::platform::should_release((self.free_ram)()) {
                embedder.release();
            }
        }
        drop(embeds);
        let memory_arg = vector.as_ref().map(|(v, m)| (v.as_slice(), m.as_str()));
        let now = (self.clock)();
        let env = ToolEnv { vault: &self.vault, pla: &self.conn, cache: &cache, now, validation: PipelineSettings::default().validation };
        let result = engine::answer(
            model,
            &env,
            &engine::Question {
                text: &question,
                turns: &turns,
                memory: memory_arg,
                recall: self.recall.as_ref(),
                ui_lang: crate::notify::ui_lang(),
                persona: &crate::qa_cmds::persona(),
            },
            &cancel,
            &mut |p| {
                let event = match p {
                    Progress::Working(tool) => QaEvent::Working { turn_id: turn_id.clone(), tool },
                    Progress::Tool(record) => QaEvent::Tool { turn_id: turn_id.clone(), record },
                    Progress::Token(text) => QaEvent::Token { turn_id: turn_id.clone(), text },
                };
                on(event);
            },
        );
        let turn = |answer: String, tools: Vec<ToolRecord>, status: &str| Turn {
            turn_id: turn_id.clone(),
            question: question.clone(),
            answer,
            tools,
            created_at: now.to_rfc3339(),
            status: status.into(),
            new_topic,
        };
        let (saved, sources, failure) = match result {
            Ok(a) => (turn(a.text, a.tools, "done"), a.sources, None),
            Err(QaError::Stopped { partial, tools }) => (turn(partial, tools, "stopped"), Vec::new(), None),
            // the reason as a code too: the panel says it (M6 final review)
            Err(QaError::Model { error, tools }) => (turn(String::new(), tools, "failed"), Vec::new(), Some(("model", ue(error)))),
            Err(QaError::Db(e)) => (turn(String::new(), Vec::new(), "failed"), Vec::new(), Some(("db", ue(e)))),
        };
        let _ = qa::save_turn(&self.conn, &saved); // FR-QA-014, also a stopped or failed one
        self.last_answer = Some(Instant::now());
        if saved.status == "done" {
            self.queue_remember(&turn_id, previous.as_deref(), now);
        }
        match failure {
            Some((code, detail)) => fail(code, detail),
            None => on(QaEvent::Done { turn_id: turn_id.clone(), turn: Box::new(saved), sources }),
        }
        self.status.busy = false;
        self.status.model = self.model_state();
        self.publish();
    }

    /// The turn waits in pla.db for its memory step, so it is not lost when PLA closes first.
    fn queue_remember(&mut self, turn_id: &str, previous_id: Option<&str>, said_at: DateTime<FixedOffset>) {
        if let Err(e) = inbox::queue_turn(&self.conn, turn_id, previous_id, said_at) {
            crate::applog::error(&format!("queueing a turn for the memory failed: {e}"));
        }
    }

    /// Assistant memory: the turns waiting to be remembered, one model call each, only while the
    /// model is up and nothing else wants it (a question, a read-ahead, a pause, closing). A call a
    /// question stops keeps its turn first in line, to run again from the start. So does a model
    /// that went away or a result that could not be kept, three times at most (`turn_failed`); an
    /// answer that is no use lets the turn go. The files are reconciled before each turn, so a line
    /// the user deleted meanwhile counts as turned down.
    fn remember_queued(&mut self) {
        loop {
            let running = self.extractor.as_ref().is_some_and(|x| x.is_running());
            if !running || self.stops.reason().is_some() || self.stops.warming.load(Ordering::SeqCst) > 0 {
                return;
            }
            if self.in_conversation() {
                return; // the conversation may go on: its prompt stays in the model's cache
            }
            if self.memory_paused.is_some_and(|until| Instant::now() < until) {
                return;
            }
            let Ok(Some(job)) = inbox::next_turn(&self.conn) else { return };
            if self.memory_route() == MemoryRoute::Wait {
                return;
            }
            self.interrupt.store(false, Ordering::SeqCst);
            if self.stops.reason().is_some() {
                return; // a question came between the two checks: its interrupt was just cleared
            }
            use pla_core::recall::{self, extract};
            let _ = recall::reconcile(&self.vault, &self.conn);
            let topics = extract::known_topics(&recall::load(&self.vault));
            let rejected = recall::rejected(&self.conn);
            let lang = crate::notify::ui_language();
            let body = extract::request(&job.message, job.previous.as_deref(), &topics, &rejected, lang);
            let Some(model) = self.extractor.as_mut().and_then(|x| x.chat_model()) else { return };
            let answer = model.complete(&body, &self.interrupt);
            if matches!(answer, Err(LlmError::Cancelled)) {
                return; // stopped for a question: first in line, from the start
            }
            if let Err(e @ (LlmError::Http(_) | LlmError::Io(_) | LlmError::Exited(_) | LlmError::StartupTimeout(_))) = &answer {
                // The server is gone (Android ends the biggest process first), not the turn at fault.
                // It waits until the model is up again; the model is not started for it.
                self.memory_failed(&job.turn_id, &e.to_string());
                return;
            }
            let raw = answer.ok().and_then(|a| extract::parse(&a).ok()).unwrap_or_default();
            let changes = extract::guard(raw, &job.message, job.previous.as_deref(), &topics, &rejected);
            // The turn leaves the queue after its lines are kept: a crash in between runs it again
            // (`apply` finds the same line), instead of losing what the user said.
            let mut written = Vec::new();
            let done: Result<(), String> = if changes.is_empty() {
                inbox::turn_done(&self.conn, &job.turn_id).map_err(|e| e.to_string())
            } else {
                // asked again: the model took a while, and the devices may have changed meanwhile
                match self.memory_route() {
                    MemoryRoute::Wait => return,
                    MemoryRoute::Propose => inbox::propose_turn(&self.conn, &job, &changes).map(drop).map_err(|e| e.to_string()),
                    MemoryRoute::Write => match recall::apply_said(&self.vault, &self.conn, &changes, job.said_at, (self.clock)(), lang, &self.own_write()) {
                        Ok(lines) => {
                            written = lines;
                            inbox::turn_done(&self.conn, &job.turn_id).map_err(|e| e.to_string())
                        }
                        Err(e) => Err(e.to_string()),
                    },
                }
            };
            self.announce(written);
            if let Err(e) = done {
                self.memory_paused = Some(Instant::now() + self.memory_retry); // the next try asks the model again
                self.memory_failed(&job.turn_id, &e);
                return;
            }
        }
    }

    fn memory_failed(&self, turn_id: &str, why: &str) {
        let left = match inbox::turn_failed(&self.conn, turn_id) {
            Ok(true) => "let go".to_owned(),
            Ok(false) => "tried again later".to_owned(),
            Err(e) => format!("not counted: {e}"),
        };
        crate::applog::error(&format!("a memory step failed ({left}): {why}"));
    }

    /// Whether the other devices' logs were read since this worker started. A proposal still here
    /// may have been written and deleted by the device that was the writer meanwhile. Always so
    /// with sync off.
    fn others_read(&self) -> bool {
        use pla_core::sync::{cycle, join};
        let Ok(status) = cycle::status(&self.conn) else { return false };
        !status.enabled || (status.last_sync_ms != self.round_before && join::is_bootstrapped(&self.conn).unwrap_or(false))
    }

    /// MOB-MEM-001: the writer device writes what the other devices learned into the memory files.
    /// Needs no model.
    fn drain_inbox(&mut self) {
        if inbox::is_empty(&self.conn).unwrap_or(true) || !self.writes_memory() {
            return;
        }
        match inbox::drain(&self.vault, &self.conn, (self.clock)(), crate::notify::ui_language(), &self.own_write()) {
            Ok(written) => self.announce(written),
            Err(e) => {
                // a memory file cannot be read or written: the proposals wait, and it shows
                self.status.last_error = Some(ue(e));
                self.publish();
            }
        }
    }

    /// Tells the watcher that a memory file was written by PLA, not by the user.
    fn own_write(&self) -> impl Fn(&str) {
        let (own, root) = (self.self_writes.clone(), self.vault.root.clone());
        move |rel: &str| {
            if let (Some(own), Ok(text)) = (&own, std::fs::read_to_string(root.join(rel))) {
                own.record_text(rel, &text);
            }
        }
    }

    /// The new memory lines are shown with their Undo.
    fn announce(&mut self, written: Vec<pla_core::recall::Entry>) {
        let items: Vec<AddedItem> = written.into_iter().map(|e| AddedItem { kind: "memory".into(), id: e.id, title: e.text }).collect();
        if let (Some(listener), false) = (&self.on_added, items.is_empty()) {
            self.status.added += items.len();
            listener(&items);
        }
    }

    fn memory_route(&self) -> MemoryRoute {
        if self.writes_memory() {
            return MemoryRoute::Write;
        }
        if !pla_core::sync::outbox::is_enabled(&self.conn).unwrap_or(true) {
            return MemoryRoute::Propose; // turned off just now: `drain_inbox` writes it here
        }
        let level = self.device.clone().or_else(own_device).and_then(|d| writer_level(&self.conn, &self.vault.root, &d, (self.clock)()));
        if level.is_some_and(|l| l >= inbox::READS_INBOX) {
            MemoryRoute::Propose
        } else {
            MemoryRoute::Wait
        }
    }

    fn writes_memory(&self) -> bool {
        match (&self.memory_writer, &self.device) {
            (Some(writer), _) => writer(&self.conn),
            (None, Some(device)) => is_writer(&self.conn, &self.vault.root, device, (self.clock)()).unwrap_or(true),
            (None, None) => writes_memory(&self.conn, &self.vault.root, (self.clock)()),
        }
    }

    fn model_state(&self) -> ModelState {
        self.told.settle(match &self.extractor {
            None => ModelState::NotInstalled,
            Some(x) if x.is_running() => ModelState::Running,
            Some(_) => ModelState::Off,
        })
    }

    fn publish(&self) {
        self.told.send(&self.status);
    }
}

/// Whether this device writes the memory files: always without sync, else `sync::writer`.
pub(crate) fn writes_memory(conn: &Connection, vault_root: &std::path::Path, now: DateTime<FixedOffset>) -> bool {
    if !pla_core::sync::outbox::is_enabled(conn).unwrap_or(false) {
        return true;
    }
    own_device().is_none_or(|device| is_writer(conn, vault_root, &device, now).unwrap_or(true))
}

fn own_device() -> Option<Device> {
    Device::load_or_create(&crate::commands::app_root().ok()?).ok()
}

fn describe(conn: &Connection, item: &ItemRef) -> Option<AddedItem> {
    let (kind, id, sql) = match item {
        ItemRef::Task(id) => ("task", id, "SELECT title FROM task WHERE task_id = ?1"),
        ItemRef::Metric(id) => ("metric", id, "SELECT type FROM metric_record WHERE metric_id = ?1"),
        ItemRef::Routine(id) => ("routine", id, "SELECT title FROM routine WHERE routine_id = ?1"),
    };
    let title: String = conn.query_row(sql, [id], |r| r.get(0)).ok()?;
    Some(AddedItem { kind: kind.to_owned(), id: id.clone(), title })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pla_core::db::open_databases;
    use pla_core::vault::open_vault;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    #[test]
    fn stops_say_why_the_model_waits() {
        // architecture review A4/A5: one place reads the four switches, in one order
        let s = Stops::default();
        assert_eq!(s.reason(), None);
        assert!(!s.any(true));
        s.pause.store(true, Ordering::SeqCst);
        assert_eq!(s.reason(), Some("background AI is paused"));
        assert!(s.any(true) && !s.any(false), "a day the user asks for still goes while paused");
        s.asking.fetch_add(1, Ordering::SeqCst);
        assert!(s.any(false));
        s.cancel.store(true, Ordering::SeqCst);
        assert_eq!(s.reason(), Some("PLA is closing"), "closing comes first");
        let copy = s.clone();
        s.dropping.store(true, Ordering::SeqCst);
        assert!(copy.dropping.load(Ordering::SeqCst), "copies share the switches");
    }

    struct Fixed(&'static str);
    impl Extractor for Fixed {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(self.0.to_owned())
        }
    }

    const TASK: &str = r#"{"items": [{"type": "task", "title": "Dişçi", "when": {"day_offset": 1}}]}"#;

    fn wait_for(statuses: &Arc<Mutex<Vec<WorkerStatus>>>, pred: impl Fn(&WorkerStatus) -> bool) -> WorkerStatus {
        let start = Instant::now();
        loop {
            if let Some(s) = statuses.lock().unwrap().iter().rev().find(|s| pred(s)).cloned() {
                return s;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "status never reached: {:?}", statuses.lock().unwrap());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn setup(extractor: Option<Box<dyn Extractor + Send>>) -> (tempfile::TempDir, WorkerHandle, Arc<Mutex<Vec<WorkerStatus>>>, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(vault.root.join("notes/plan.md"), "Yarın dişçi.").unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let worker =
            Worker::new(vault, conn, extractor, Box::new(move |s| sink.lock().unwrap().push(s.clone()))).with_external_delay(Duration::from_millis(300));
        let handle = worker.spawn();
        (tmp, handle, statuses, data)
    }

    /// Answers each block with a task named after it; closes `close_after` calls in (the phone's
    /// service ending mid-note).
    struct PerBlock {
        calls: Arc<AtomicUsize>,
        close_after: Option<(usize, Arc<crate::permit::ModelPermit>)>,
    }
    impl Extractor for PerBlock {
        fn extract_raw(&mut self, _: NaiveDate, text: &str) -> Result<String, LlmError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            if let Some((after, permit)) = &self.close_after {
                if n == *after {
                    permit.set_foreground(false);
                }
            }
            let title = text.trim_end_matches('.');
            Ok(format!(r#"{{"items": [{{"type": "task", "title": "{title}", "when": {{"day_offset": 1}}}}]}}"#))
        }
    }

    struct Phone {
        _tmp: tempfile::TempDir,
        handle: WorkerHandle,
        statuses: Arc<Mutex<Vec<WorkerStatus>>>,
        data: std::path::PathBuf,
        wanted: Arc<AtomicUsize>,
    }

    /// A worker as the phone runs it: `note` in the vault, the phone's `permit`, a model file that
    /// exists unless `model_gone`.
    fn phone(note: &str, extractor: PerBlock, permit: &Arc<crate::permit::ModelPermit>, model_gone: bool) -> Phone {
        phone_with(note, extractor, permit, model_gone, || None)
    }

    /// [`phone`] with any extractor and `free_ram` MiB of free memory.
    fn phone_with(
        note: &str,
        extractor: impl Extractor + Send + 'static,
        permit: &Arc<crate::permit::ModelPermit>,
        model_gone: bool,
        free_ram: fn() -> Option<u64>,
    ) -> Phone {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(vault.root.join("notes/plan.md"), note).unwrap();
        let model = tmp.path().join("model.gguf");
        if !model_gone {
            std::fs::write(&model, b"GGUF").unwrap();
        }
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let (sink, wanted) = (Arc::clone(&statuses), Arc::new(AtomicUsize::new(0)));
        let heard = Arc::clone(&wanted);
        let handle = Worker::new(vault, conn, Some(Box::new(extractor)), Box::new(move |s| sink.lock().unwrap().push(s.clone())))
            .with_permit(Arc::clone(permit))
            .with_free_ram(free_ram)
            .with_model_file(Some(model))
            .with_runtime_listener(Box::new(move || {
                heard.fetch_add(1, Ordering::SeqCst);
            }))
            .spawn();
        Phone { _tmp: tmp, handle, statuses, data, wanted }
    }

    fn queued_rows(data: &std::path::Path) -> i64 {
        rusqlite::Connection::open(data.join("pla.db")).unwrap().query_row("SELECT COUNT(*) FROM extraction_queue", [], |r| r.get(0)).unwrap()
    }

    /// Waits until the worker has handled everything sent before (and lets go of the model).
    fn settle(handle: &WorkerHandle) {
        let (tx, rx) = mpsc::channel();
        handle.send(Command::DropModel(tx));
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
    }

    #[test]
    fn notes_held_for_the_first_sync_round_are_extracted_once_it_ran() {
        // M5 Task 5.8/5.10: the worker goes on by itself, nobody has to wake it
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(vault.root.join("notes/plan.md"), "Dişçiyi ara.").unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        pla_core::sync::join::enable(&conn).unwrap();
        let (statuses, calls) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)));
        let sink = Arc::clone(&statuses);
        let x = PerBlock { calls: Arc::clone(&calls), close_after: None };
        let _handle = Worker::new(vault, conn, Some(Box::new(x)), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).spawn();
        wait_for(&statuses, |s| s.queued == 1 && !s.busy);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "not before the other devices' logs were read");
        let other = open_databases(&data).unwrap().pla;
        pla_core::sync::cycle::run_once(&other, tmp.path(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1_766_300_000_000).unwrap();
        wait_for(&statuses, |s| s.queued == 0 && !s.busy && s.added == 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn worker_does_not_start_the_model_while_the_permit_is_closed() {
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        let calls = Arc::new(AtomicUsize::new(0));
        let p = phone("Dişçiyi ara.", PerBlock { calls: Arc::clone(&calls), close_after: None }, &permit, false);
        wait_for(&p.statuses, |s| s.queued == 1 && !s.busy);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "in the background without the service: no model");
        assert_eq!(p.statuses.lock().unwrap().last().unwrap().last_error, None, "waiting is no failure");
        permit.set_foreground(true);
        p.handle.send(Command::Wake);
        wait_for(&p.statuses, |s| s.queued == 0 && !s.busy);
        assert_eq!((calls.load(Ordering::SeqCst), task_count(&p.data)), (1, 1));
    }

    #[test]
    fn the_count_of_waiting_notes_goes_down_note_by_note() {
        // the phone's runtime notification reads this count while a run goes on
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        let p = phone("Dişçiyi ara.", PerBlock { calls: Arc::default(), close_after: None }, &permit, false);
        wait_for(&p.statuses, |s| s.queued == 1 && !s.busy);
        std::fs::write(p._tmp.path().join("notes/other.md"), "Raporu yaz.").unwrap();
        p.handle.send(Command::Enqueue("notes/other.md".into()));
        wait_for(&p.statuses, |s| s.queued == 2 && !s.busy);
        permit.set_foreground(true);
        p.handle.send(Command::Wake);
        wait_for(&p.statuses, |s| s.queued == 0 && !s.busy);
        let seen = p.statuses.lock().unwrap().clone();
        assert!(seen.iter().any(|s| s.busy && s.queued == 1 && s.added == 1), "after the first note: {seen:?}");
    }

    /// Tells what it reads and waits to be let go on, block by block.
    struct StepByStep(mpsc::Sender<String>, mpsc::Receiver<()>);
    impl Extractor for StepByStep {
        fn extract_raw(&mut self, _: NaiveDate, text: &str) -> Result<String, LlmError> {
            self.0.send(text.to_owned()).unwrap();
            let _ = self.1.recv_timeout(Duration::from_secs(10));
            Ok(r#"{"items": []}"#.to_owned())
        }
    }

    #[test]
    fn a_note_saved_during_a_run_is_read_next() {
        // User test finding Y9: its command waited in the channel until the whole run was over.
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let write = |name: &str, text: &str| std::fs::write(tmp.path().join(format!("notes/{name}.md")), text).unwrap();
        for name in ["a", "b", "c"] {
            write(name, name);
        }
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let ((said, heard), (go, wait)) = (mpsc::channel(), mpsc::channel());
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let handle = Worker::new(vault, conn, Some(Box::new(StepByStep(said, wait))), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).spawn();
        let next = || heard.recv_timeout(Duration::from_secs(10)).unwrap();
        let first = next();
        write("yeni", "YENI");
        handle.send(Command::Enqueue("notes/yeni.md".into()));
        go.send(()).unwrap();
        assert_eq!(next(), "YENI", "before the two notes the run still has");
        // the user goes on writing it
        write("yeni", "YENI\n\nDAHA");
        handle.send(Command::Enqueue("notes/yeni.md".into()));
        go.send(()).unwrap();
        assert_eq!(next(), "DAHA");
        go.send(()).unwrap();
        let mut rest = vec![first, next()];
        go.send(()).unwrap();
        rest.push(next());
        go.send(()).unwrap();
        rest.sort();
        assert_eq!(rest, ["a", "b", "c"]);
        let (tx, rx) = mpsc::channel();
        handle.send(Command::DropModel(tx));
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(queued_rows(&data), 0, "its commands queue nothing again");
        assert!(heard.try_recv().is_err());
    }

    #[test]
    fn stop_mid_note_keeps_the_rest_queued_without_duplicates() {
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        permit.set_foreground(true);
        let calls = Arc::new(AtomicUsize::new(0));
        let x = PerBlock { calls: Arc::clone(&calls), close_after: Some((1, Arc::clone(&permit))) };
        let p = phone("Dişçiyi ara.\n\nRaporu yaz.\n\nAnnemi ara.\n", x, &permit, false);
        wait_for(&p.statuses, |s| s.queued == 1 && !s.busy && calls.load(Ordering::SeqCst) > 0);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "stopped at the next block");
        assert_eq!((task_count(&p.data), queued_rows(&p.data)), (1, 1), "the first block's item is kept, the note stays queued");
        assert_eq!(p.statuses.lock().unwrap().last().unwrap().last_error, None);
        permit.set_service(true);
        p.handle.send(Command::Wake);
        wait_for(&p.statuses, |s| s.queued == 0 && !s.busy);
        assert_eq!(calls.load(Ordering::SeqCst), 3, "the first block is not asked again");
        assert_eq!(task_count(&p.data), 3, "one item a block, none twice");
    }

    #[test]
    fn missing_model_file_closes_the_permit_and_keeps_the_queue() {
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        permit.set_foreground(true);
        let calls = Arc::new(AtomicUsize::new(0));
        let p = phone("Dişçiyi ara.", PerBlock { calls: Arc::clone(&calls), close_after: None }, &permit, true);
        p.handle.send(Command::Enqueue("notes/plan.md".into()));
        wait_for(&p.statuses, |s| s.queued == 1 && s.model == ModelState::NotInstalled);
        settle(&p.handle);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(permit.block(), Some(crate::runtime_policy::PauseReason::NoModel));
        assert_eq!(p.wanted.load(Ordering::SeqCst), 0, "no service for a model that is not there");
        assert_eq!(queued_rows(&p.data), 1);
    }

    #[test]
    fn an_edit_in_front_asks_for_the_service() {
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        permit.set_foreground(true);
        let calls = Arc::new(AtomicUsize::new(0));
        let p = phone("Dişçiyi ara.", PerBlock { calls: Arc::clone(&calls), close_after: None }, &permit, false);
        wait_for(&p.statuses, |s| s.queued == 0 && !s.busy);
        assert_eq!(p.wanted.load(Ordering::SeqCst), 0, "the catch-up at start is no edit made here");
        std::fs::write(p._tmp.path().join("notes/plan.md"), "Dişçiyi ara.\n\nRaporu yaz.").unwrap();
        p.handle.send(Command::Enqueue("notes/plan.md".into()));
        wait_for(&p.statuses, |s| s.queued == 0 && !s.busy && task_count(&p.data) == 2);
        assert_eq!(p.wanted.load(Ordering::SeqCst), 1);
    }

    fn task_count(data: &std::path::Path) -> i64 {
        rusqlite::Connection::open(data.join("pla.db")).unwrap().query_row("SELECT COUNT(*) FROM task", [], |r| r.get(0)).unwrap()
    }

    /// Gives the same State lines for every note and counts the requests.
    struct States(Arc<Mutex<usize>>);
    impl Extractor for States {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(r#"{"items": []}"#.into())
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for States {
        fn complete(&mut self, _: &serde_json::Value, _: &AtomicBool) -> Result<String, LlmError> {
            *self.0.lock().unwrap() += 1;
            Ok(r#"{"memories":[{"evidence":"Tezin ikinci bölümünü yazıyorum","topic":"tez","text":"Tezin ikinci bölümünü yazıyor."},{"evidence":"Proje bütçesi onaylandı","topic":"butce","text":"Proje bütçesi onaylandı."}]}"#.into())
        }
        fn stream(&mut self, _: &serde_json::Value, _: &AtomicBool, _: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            Err(LlmError::Cancelled)
        }
    }

    #[test]
    fn changed_notes_go_into_the_state_file_once() {
        // memory plan Task 10: each note's own words, read again only when it changes
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let dbs = open_databases(&data).unwrap();
        let recent = Local::now().timestamp_millis() - 86_400_000;
        for (rel, text) in [("notes/tez.md", "# Tez\n\nTezin ikinci bölümünü yazıyorum."), ("notes/butce.md", "# Bütçe\n\nProje bütçesi onaylandı.")]
        {
            std::fs::write(vault.root.join(rel), text).unwrap();
            pla_core::index::index_note(&dbs.cache, rel, text, recent, text.len() as i64).unwrap();
        }
        let state = vault.root.join("memory").join(pla_core::recall::Role::State.file_name(crate::notify::ui_language()));
        let calls = Arc::new(Mutex::new(0));
        let handle = Worker::new(vault, dbs.pla, Some(Box::new(States(Arc::clone(&calls)))), Box::new(|_| {})).spawn();
        let settled = |handle: &WorkerHandle| {
            let (tx, rx) = mpsc::channel();
            handle.send(Command::DropModel(tx)); // the commands before it are done
            rx.recv_timeout(Duration::from_secs(10)).unwrap();
        };
        handle.send(Command::Infer { cache_path: data.join("cache.db") });
        handle.send(Command::Infer { cache_path: data.join("cache.db") });
        settled(&handle);
        assert_eq!(*calls.lock().unwrap(), 2, "two notes, each read once");
        let lines = pla_core::recall::parse(pla_core::recall::Role::State, &std::fs::read_to_string(&state).unwrap());
        let mut sources: Vec<String> = lines.iter().map(|e| e.source.clone().unwrap_or_default().split('#').next().unwrap().to_owned()).collect();
        sources.sort();
        assert_eq!(sources, ["notes/butce.md", "notes/tez.md"], "a line only from the note that says it");
        assert!(lines.iter().all(|e| e.kind == pla_core::recall::Kind::Inferred));
        assert_eq!(task_count(&data), 0, "the inference never writes records");
        handle.shutdown();
    }

    #[test]
    fn a_device_that_is_not_the_writer_infers_nothing() {
        // MOB-SYN-011: two devices writing the State file would leave a sync conflict copy
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let dbs = open_databases(&data).unwrap();
        let (rel, text) = ("notes/tez.md", "# Tez\n\nTezin ikinci bölümünü yazıyorum.");
        std::fs::write(vault.root.join(rel), text).unwrap();
        pla_core::index::index_note(&dbs.cache, rel, text, Local::now().timestamp_millis() - 86_400_000, text.len() as i64).unwrap();
        let memory = vault.root.join("memory");
        let files = || std::fs::read_dir(&memory).map_or(0, |d| d.count());
        let before = files();
        let calls = Arc::new(Mutex::new(0));
        let handle = Worker::new(vault, dbs.pla, Some(Box::new(States(Arc::clone(&calls)))), Box::new(|_| {})).with_memory_writer(Box::new(|_| false)).spawn();
        handle.send(Command::Infer { cache_path: data.join("cache.db") });
        settle(&handle);
        assert_eq!(*calls.lock().unwrap(), 0, "the model is not asked");
        assert_eq!(files(), before, "no memory file is written");
        handle.shutdown();
    }

    /// Extracts slowly (one second a note) and answers questions from a script.
    struct Chatty {
        extract_delay: Duration,
    }
    impl Extractor for Chatty {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            std::thread::sleep(self.extract_delay);
            Ok(TASK.to_owned())
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Chatty {
        fn complete(&mut self, _: &serde_json::Value, _: &AtomicBool) -> Result<String, LlmError> {
            Ok(r#"{"tool":"add_task","args":{"title":"Doktor randevusu","date":"2026-10-07","time":"10:00","remind":true}}"#.into())
        }
        fn stream(&mut self, _: &serde_json::Value, _: &AtomicBool, on: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            on("Hatırlatıcı ");
            on("eklendi.");
            Ok("Hatırlatıcı eklendi.".into())
        }
    }

    /// Keeps the bodies of the chat requests it gets.
    struct Recorder(Arc<Mutex<Vec<serde_json::Value>>>);
    impl Extractor for Recorder {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(r#"{"items":[]}"#.to_owned())
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Recorder {
        fn complete(&mut self, body: &serde_json::Value, _: &AtomicBool) -> Result<String, LlmError> {
            self.0.lock().unwrap().push(body.clone());
            Ok(String::new())
        }
        fn stream(&mut self, body: &serde_json::Value, _: &AtomicBool, _: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            self.0.lock().unwrap().push(body.clone());
            Ok(String::new())
        }
    }

    #[test]
    fn the_open_panel_warms_the_model_unless_paused() {
        // M6 performance: the shared start of the prompt is read while the user types
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let (_tmp, handle, statuses, data) = setup(Some(Box::new(Recorder(Arc::clone(&bodies)))));
        wait_for(&statuses, |s| !s.busy && s.queued == 0);
        handle.warm(data.join("cache.db"));
        // a guess, not a question: a running summary or weekly report is not stopped for it
        assert!(!handle.interrupt.load(Ordering::SeqCst) && handle.stops.asking.load(Ordering::SeqCst) == 0);
        let start = Instant::now();
        while bodies.lock().unwrap().is_empty() {
            assert!(start.elapsed() < Duration::from_secs(10), "no warm request");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(bodies.lock().unwrap()[0]["max_tokens"], 1);

        handle.set_paused(true);
        wait_for(&statuses, |s| s.paused);
        handle.warm(data.join("cache.db"));
        let (tx, rx) = std::sync::mpsc::channel();
        handle.drop_model(tx); // runs after the warm request: by then it was skipped or sent
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(bodies.lock().unwrap().len(), 1, "paused: background AI waits");
    }

    fn ask(handle: &WorkerHandle, data: &std::path::Path, question: &str) -> std::sync::mpsc::Receiver<QaEvent> {
        ask_with(handle, data, question, Arc::new(Mutex::new(None)))
    }

    fn ask_with(handle: &WorkerHandle, data: &std::path::Path, question: &str, memory: crate::memory_cmds::Embeds) -> std::sync::mpsc::Receiver<QaEvent> {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        handle.ask(AskJob {
            turn_id: "t1".into(),
            question: question.into(),
            new_topic: false,
            cache_path: data.join("cache.db"),
            memory,
            cancel: Arc::new(AtomicBool::new(false)),
            on: Box::new(move |e| {
                let _ = tx.lock().unwrap().send(e);
            }),
        });
        rx
    }

    fn until_end(rx: &std::sync::mpsc::Receiver<QaEvent>) -> Vec<QaEvent> {
        let mut events = Vec::new();
        loop {
            let e = rx.recv_timeout(Duration::from_secs(10)).expect("the answer never ended");
            let end = matches!(e, QaEvent::Done { .. } | QaEvent::Failed { .. });
            events.push(e);
            if end {
                return events;
            }
        }
    }

    /// Counts how often it was told to let its server go.
    struct Releases(Arc<std::sync::atomic::AtomicUsize>);
    impl pla_core::memory::Embedder for Releases {
        fn model_id(&self) -> &str {
            "e"
        }
        fn embed(&mut self, texts: &[String], _: &AtomicBool) -> Result<Vec<Vec<f32>>, LlmError> {
            Ok(texts.iter().map(|_| vec![1.0; 768]).collect())
        }
        fn release(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn the_embedding_server_goes_before_the_model_answers() {
        // nl-quality: the two models are not in memory together
        let (_tmp, handle, statuses, data) = setup(Some(Box::new(Chatty { extract_delay: Duration::ZERO })));
        wait_for(&statuses, |s| !s.busy && s.queued == 0);
        let released = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let memory: crate::memory_cmds::Embeds = Arc::new(Mutex::new(Some(Box::new(Releases(Arc::clone(&released))))));
        let events = until_end(&ask_with(&handle, &data, "Yarın 10'da doktor randevum var", memory));
        assert!(matches!(events.last(), Some(QaEvent::Done { .. })), "{events:?}");
        assert_eq!(released.load(Ordering::SeqCst), 1);
    }

    /// A chat model that is up, and counts how often it was stopped.
    struct Up(Chatty, Arc<AtomicUsize>);
    impl Extractor for Up {
        fn extract_raw(&mut self, at: NaiveDate, text: &str) -> Result<String, LlmError> {
            self.0.extract_raw(at, text)
        }
        fn is_running(&self) -> bool {
            true
        }
        fn stop_model(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            self.0.chat_model()
        }
    }

    /// Keeps the texts it was asked to embed.
    struct Texts(Arc<Mutex<Vec<String>>>);
    impl pla_core::memory::Embedder for Texts {
        fn model_id(&self) -> &str {
            "t"
        }
        fn embed(&mut self, texts: &[String], _: &AtomicBool) -> Result<Vec<Vec<f32>>, LlmError> {
            self.0.lock().unwrap().extend_from_slice(texts);
            Ok(texts.iter().map(|_| vec![1.0; 768]).collect())
        }
    }

    /// A question to a phone whose chat model is up: the texts embedded for it, and how often the
    /// chat model was stopped. One chunk of a note waits for its vector all along.
    fn asked_beside_the_chat_model(free_ram: fn() -> Option<u64>) -> (Vec<String>, usize) {
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        permit.set_foreground(true);
        let (stopped, texts) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())));
        let p = phone_with("Dişçi perşembe.", Up(Chatty { extract_delay: Duration::ZERO }, Arc::clone(&stopped)), &permit, false, free_ram);
        wait_for(&p.statuses, |s| !s.busy && s.queued == 0);
        let cache = pla_core::db::connect(&p.data.join("cache.db")).unwrap();
        pla_core::index::sync_vault(&cache, p._tmp.path()).unwrap();
        assert!(pla_core::memory::pending(&cache, "t").unwrap() > 0);
        let memory: crate::memory_cmds::Embeds = Arc::new(Mutex::new(Some(Box::new(Texts(Arc::clone(&texts))))));
        let events = until_end(&ask_with(&p.handle, &p.data, "Yarın 10'da doktor randevum var", memory));
        assert!(matches!(events.last(), Some(QaEvent::Done { .. })), "{events:?}");
        let texts = texts.lock().unwrap().clone();
        (texts, stopped.load(Ordering::SeqCst))
    }

    #[test]
    fn a_running_chat_model_is_never_stopped_for_a_vector() {
        // MOB-MEM-003; the waiting chunk is the indexer's work on the phone, not the question's
        let (texts, stopped) = asked_beside_the_chat_model(|| Some(2200));
        assert_eq!(texts, [pla_core::memory::query_text("Yarın 10'da doktor randevum var")]);
        assert_eq!(stopped, 0);
    }

    #[test]
    fn short_memory_answers_from_keywords() {
        let (texts, stopped) = asked_beside_the_chat_model(|| Some(1600));
        assert!(texts.is_empty(), "{texts:?}");
        assert_eq!(stopped, 0);
    }

    #[test]
    fn a_question_is_answered_with_tools_and_kept() {
        // FR-QA-003/008/014
        let (_tmp, handle, statuses, data) = setup(Some(Box::new(Chatty { extract_delay: Duration::ZERO })));
        wait_for(&statuses, |s| !s.busy && s.queued == 0);
        let events = until_end(&ask(&handle, &data, "Yarın 10'da doktor randevum var, hatırlat"));
        assert!(events.iter().any(|e| matches!(e, QaEvent::Tool { record, .. } if record.tool == "add_task" && record.ok)));
        let QaEvent::Done { turn, .. } = events.last().unwrap() else { panic!("{events:?}") };
        assert_eq!(turn.answer, "Hatırlatıcı eklendi.");
        let conn = rusqlite::Connection::open(data.join("pla.db")).unwrap();
        let origin: String = conn.query_row("SELECT origin FROM task WHERE title = 'Doktor randevusu'", [], |r| r.get(0)).unwrap();
        assert_eq!(origin, "assistant");
        let kept: i64 = conn.query_row("SELECT count(*) FROM qa_turn", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 1);
        handle.shutdown();
    }

    /// Thinks until stopped.
    struct Ponders;
    impl Extractor for Ponders {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(TASK.to_owned())
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Ponders {
        fn complete(&mut self, _: &serde_json::Value, cancel: &AtomicBool) -> Result<String, LlmError> {
            while !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(LlmError::Cancelled)
        }
        fn stream(&mut self, _: &serde_json::Value, _: &AtomicBool, _: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            Err(LlmError::Cancelled)
        }
    }

    #[test]
    fn closing_does_not_wait_for_a_question() {
        // final review C2: a vault switch or quitting stops the answer
        let (_tmp, handle, statuses, data) = setup(Some(Box::new(Ponders)));
        wait_for(&statuses, |s| !s.busy && s.queued == 0);
        let rx = ask(&handle, &data, "uzun düşün");
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        drop(handle);
        assert!(started.elapsed() < Duration::from_secs(2), "closing took {:?}", started.elapsed());
        assert!(rx.try_iter().any(|e| matches!(e, QaEvent::Done { .. })), "the stopped turn still ends");
    }

    #[test]
    fn past_days_are_summarised_into_the_cache_only() {
        // FR-MEM-006/007
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let dbs = open_databases(&data).unwrap();
        let old = Local::now().timestamp_millis() - 3 * 86_400_000;
        pla_core::index::index_note(&dbs.cache, "notes/a.md", "# A\n\nBütçe toplantısı.", old, 10).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, dbs.pla, Some(Box::new(Chatty { extract_delay: Duration::ZERO })), Box::new(|_| {}))
            .with_summary_listener(Box::new(move |d, _| {
                let _ = tx.lock().unwrap().send(d.to_owned());
            }))
            .spawn();
        handle.send(Command::Summarize { only: None, cache_path: data.join("cache.db") });
        let day = rx.recv_timeout(Duration::from_secs(10)).expect("a day was summarised");
        let reader = rusqlite::Connection::open(data.join("cache.db")).unwrap();
        let saved: i64 = reader.query_row("SELECT count(*) FROM daily_summary WHERE date = ?1", [&day], |r| r.get(0)).unwrap();
        assert_eq!(saved, 1);
        assert_eq!(task_count(&data), 0, "a summary never writes records");
        handle.shutdown();
    }

    #[test]
    fn a_weekly_report_is_written_once_even_without_a_model() {
        // FR-SCH-007…010: the numbers come without a model; a second ask finds it there
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let dbs = open_databases(&data).unwrap();
        let tuesday = chrono::DateTime::parse_from_rfc3339("2026-10-06T09:00:00+03:00").unwrap().timestamp_millis();
        pla_core::index::index_note(&dbs.cache, "notes/a.md", "# A", tuesday, 10).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, dbs.pla, None, Box::new(|_| {}))
            .with_clock(Box::new(|| chrono::DateTime::parse_from_rfc3339("2026-10-11T20:05:00+03:00").unwrap()))
            .with_report_listener(Box::new(move |week, outcome| {
                let _ = tx.lock().unwrap().send((week.label(), outcome.clone()));
            }))
            .spawn();
        // the week before the vault's first note has no report (user test)
        let before = pla_core::report::Week::parse("2026-W40").unwrap();
        handle.send(Command::WeeklyReport { week: before, cache_path: data.join("cache.db"), lang: "tr".into() });
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), ("2026-W40".to_owned(), ReportOutcome::NothingYet));
        assert!(!tmp.path().join("reports/weekly/2026-W40.md").exists());
        let week = pla_core::report::Week::parse("2026-W41").unwrap();
        let ask = || Command::WeeklyReport { week, cache_path: data.join("cache.db"), lang: "tr".into() };
        handle.send(ask());
        let (label, outcome) = rx.recv_timeout(Duration::from_secs(10)).expect("an answer");
        assert_eq!((label.as_str(), outcome.clone()), ("2026-W41", ReportOutcome::Written("reports/weekly/2026-W41.md".into())));
        let text = std::fs::read_to_string(tmp.path().join("reports/weekly/2026-W41.md")).unwrap();
        assert!(text.contains("pla_generated: true") && text.contains("# Hafta 41") && text.contains("günlük özet yok"), "{text}");
        handle.send(ask());
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap().1, ReportOutcome::Exists);
        let conn = rusqlite::Connection::open(data.join("pla.db")).unwrap();
        let ok: Option<String> = conn.query_row("SELECT last_success_at FROM job_run WHERE job_type = 'weekly_report'", [], |r| r.get(0)).unwrap();
        assert!(ok.is_some(), "FR-SCH-011");
        handle.shutdown();
    }

    /// A model server that died.
    struct Silent;
    impl Extractor for Silent {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Err(LlmError::Exited("exit code 1".into()))
        }
    }

    #[test]
    fn the_status_bar_hears_a_code_not_an_english_sentence() {
        // FR-I18N-002 (M6 translations): "llama-server exited during startup: …" reached the status bar
        let (_tmp, _handle, statuses, _data) = setup(Some(Box::new(Silent)));
        let s = wait_for(&statuses, |s| s.last_error.is_some());
        let error = s.last_error.unwrap();
        assert!(error.starts_with("model|"), "{error}");
    }

    /// A model host whose server starts at the first request, as `ModelHost` does; `false`: it fails.
    struct Starts {
        works: bool,
        up: bool,
        listener: Option<pla_core::llm::OnStart>,
    }
    impl Extractor for Starts {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            let say = self.listener.as_ref().expect("the worker listens");
            if !self.up {
                say(ServerStart::Starting);
                if !self.works {
                    let e = LlmError::Exited("exit code 1".into());
                    say(ServerStart::Failed(&e));
                    return Err(e);
                }
                self.up = true;
                say(ServerStart::Running);
            }
            Ok(TASK.into())
        }
        fn is_running(&self) -> bool {
            self.up
        }
        fn set_start_listener(&mut self, listener: pla_core::llm::OnStart) {
            self.listener = Some(listener);
        }
    }

    #[test]
    fn a_model_that_cannot_start_is_a_state_with_its_reason() {
        // FR-MDL-014, user test finding O6: a broken file left the note waiting and only the log knew
        let (_tmp, handle, statuses, _data) = setup(Some(Box::new(Starts { works: false, up: false, listener: None })));
        let s = wait_for(&statuses, |s| s.model == ModelState::Failed && !s.busy);
        assert!(s.last_error.as_deref().is_some_and(|e| e.starts_with("model_start|")), "{s:?}");
        assert_eq!(s.queued, 1, "the note waits for a model that works");
        // looking again changes nothing: only a start that works or another model does
        handle.send(Command::Pause(true));
        assert_eq!(wait_for(&statuses, |s| s.paused).model, ModelState::Failed);
        handle.send(Command::DropModel(mpsc::channel().0));
        wait_for(&statuses, |s| s.model == ModelState::NotInstalled && s.last_error.is_none());
        handle.shutdown();
    }

    #[test]
    fn the_status_says_that_the_model_is_starting_and_then_that_it_runs() {
        // user test finding B-20: it said "idle" while llama-server read the file, and to the run's end
        let (_tmp, _handle, statuses, _data) = setup(Some(Box::new(Starts { works: true, up: false, listener: None })));
        wait_for(&statuses, |s| s.model == ModelState::Running && !s.busy);
        let mut seen: Vec<(ModelState, bool)> = statuses.lock().unwrap().iter().map(|s| (s.model, s.busy)).collect();
        seen.dedup();
        assert_eq!(seen, [(ModelState::Off, true), (ModelState::Starting, true), (ModelState::Running, true), (ModelState::Running, false)]);
    }

    /// A model that is there but does not answer (llama-server would not start).
    struct Down;
    impl Extractor for Down {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(r#"{"items":[]}"#.into())
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Down {
        fn complete(&mut self, _: &serde_json::Value, _: &AtomicBool) -> Result<String, LlmError> {
            Err(LlmError::Http("connection refused".into()))
        }
        fn stream(&mut self, _: &serde_json::Value, _: &AtomicBool, _: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            Err(LlmError::Http("connection refused".into()))
        }
    }

    #[test]
    fn a_failed_answer_carries_a_code_not_an_english_sentence() {
        // M6 final review: "request to llama-server failed: connection refused" reached the panel
        let (_tmp, handle, _statuses, data) = setup(Some(Box::new(Down)));
        let events = until_end(&ask(&handle, &data, "Bu hafta ne yaptım?"));
        let Some(QaEvent::Failed { code, detail, .. }) = events.last() else { panic!("{events:?}") };
        assert_eq!(code, "model");
        assert!(detail.starts_with("model|"), "{detail}");
    }

    #[test]
    fn a_failing_model_is_tried_again_before_the_numbers_come_alone() {
        // final review I2: a passing hiccup must not leave a report without its points for good
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let dbs = open_databases(&data).unwrap();
        dbs.cache
            .execute("INSERT INTO daily_summary (date, summary_text, source_paths_json, generated_at, stale, signature) VALUES ('2026-10-06', '- Bütçe onaylandı', '[]', 'x', 0, 's')", [])
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, dbs.pla, Some(Box::new(Down)), Box::new(|_| {}))
            .with_clock(Box::new(|| chrono::DateTime::parse_from_rfc3339("2026-10-11T20:05:00+03:00").unwrap()))
            .with_report_listener(Box::new(move |_, outcome| {
                let _ = tx.lock().unwrap().send(outcome.clone());
            }))
            .spawn();
        let week = pla_core::report::Week::parse("2026-W41").unwrap();
        let ask = || Command::WeeklyReport { week, cache_path: data.join("cache.db"), lang: "tr".into() };
        handle.send(ask());
        assert!(matches!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), ReportOutcome::Failed { attempts: 1, .. }));
        assert!(!tmp.path().join("reports/weekly/2026-W41.md").exists(), "not written after one failure");
        handle.send(ask());
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), ReportOutcome::Written("reports/weekly/2026-W41.md".into()));
        let text = std::fs::read_to_string(tmp.path().join("reports/weekly/2026-W41.md")).unwrap();
        assert!(text.contains("Dil modeli bu hafta için özet yazamadı"), "{text}");
        handle.shutdown();
    }

    #[test]
    fn a_weekly_report_summarises_only_the_past_days_without_a_fresh_summary() {
        // FR-SCH-008: a fresh summary is kept, today is not over, the open notes hear their days
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let dbs = open_databases(&data).unwrap();
        let mtime = Local::now().timestamp_millis();
        for day in ["2026-10-05", "2026-10-06", "2026-10-08"] {
            pla_core::index::index_note(&dbs.cache, &format!("daily/2026/{day}.md"), "# Gün\n\nBütçe toplantısı.", mtime, 10).unwrap();
        }
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-08T12:00:00+03:00").unwrap();
        let monday = pla_core::summary::sources(&dbs.cache, &vault.config.folders, NaiveDate::from_ymd_opt(2026, 10, 5).unwrap()).unwrap();
        pla_core::summary::save(&dbs.cache, &monday, "- Eski özet", now).unwrap();
        let (sum_tx, sum_rx) = std::sync::mpsc::channel();
        let sum_tx = Mutex::new(sum_tx);
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, dbs.pla, Some(Box::new(Chatty { extract_delay: Duration::ZERO })), Box::new(|_| {}))
            .with_clock(Box::new(move || now))
            .with_summary_listener(Box::new(move |d, why| {
                let _ = sum_tx.lock().unwrap().send((d.to_owned(), why.map(str::to_owned)));
            }))
            .with_report_listener(Box::new(move |_, outcome| {
                let _ = tx.lock().unwrap().send(outcome.clone());
            }))
            .spawn();
        let week = pla_core::report::Week::parse("2026-W41").unwrap();
        handle.send(Command::WeeklyReport { week, cache_path: data.join("cache.db"), lang: "tr".into() });
        rx.recv_timeout(Duration::from_secs(10)).expect("an answer");
        let heard: Vec<(String, Option<String>)> = sum_rx.try_iter().collect();
        assert_eq!(heard, [("2026-10-06".to_owned(), None)]);
        let reader = rusqlite::Connection::open(data.join("cache.db")).unwrap();
        let kept: String = reader.query_row("SELECT summary_text FROM daily_summary WHERE date = '2026-10-05'", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, "- Eski özet");
        let today: i64 = reader.query_row("SELECT count(*) FROM daily_summary WHERE date = '2026-10-08'", [], |r| r.get(0)).unwrap();
        assert_eq!(today, 0, "today is not over");
        handle.shutdown();
    }

    #[test]
    fn a_day_asked_for_without_a_model_hears_why() {
        // final review I2: the box must not show "summarising…" forever
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let dbs = open_databases(&data).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, dbs.pla, None, Box::new(|_| {}))
            .with_summary_listener(Box::new(move |d, why| {
                let _ = tx.lock().unwrap().send((d.to_owned(), why.map(str::to_owned)));
            }))
            .spawn();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 5).unwrap();
        handle.send(Command::Summarize { only: Some(day), cache_path: data.join("cache.db") });
        let (d, why) = rx.recv_timeout(Duration::from_secs(5)).expect("an answer");
        assert_eq!((d.as_str(), why.as_deref()), ("2026-10-05", Some("no_model")));
        handle.shutdown();
    }

    #[test]
    fn without_a_model_the_panel_hears_so() {
        // FR-QA-002
        let (_tmp, handle, _statuses, data) = setup(None);
        let events = until_end(&ask(&handle, &data, "merhaba"));
        assert!(matches!(&events[..], [QaEvent::Failed { code, .. }] if code == "no_model"));
        handle.shutdown();
    }

    #[test]
    fn a_question_goes_before_a_long_extraction_which_then_goes_on() {
        // FR-QA-003: the queue waits, nothing is lost and no error is reported for the pause
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        for i in 0..6 {
            std::fs::write(vault.root.join(format!("notes/n{i}.md")), format!("Not {i}: yarın dişçi.")).unwrap();
        }
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let handle = Worker::new(
            vault,
            conn,
            Some(Box::new(Chatty { extract_delay: Duration::from_millis(400) })),
            Box::new(move |s| sink.lock().unwrap().push(s.clone())),
        )
        .spawn();
        wait_for(&statuses, |s| s.busy);
        let started = Instant::now();
        let events = until_end(&ask(&handle, &data, "hatırlat"));
        assert!(matches!(events.last(), Some(QaEvent::Done { .. })));
        assert!(started.elapsed() < Duration::from_secs(2), "answered after {:?}, not after the whole queue", started.elapsed());
        let done = wait_for(&statuses, |s| !s.busy && s.queued == 0);
        assert_eq!(done.last_error, None);
        handle.shutdown();
    }

    #[test]
    fn on_the_phone_notes_a_question_interrupted_wait_for_a_quiet_moment() {
        // mobile M3 Task 3.12: the next question finds the model's prompt cache as the answer left it
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        for i in 0..4 {
            std::fs::write(vault.root.join(format!("notes/n{i}.md")), format!("Not {i}: yarın dişçi.")).unwrap();
        }
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let handle = Worker::new(
            vault,
            conn,
            Some(Box::new(Chatty { extract_delay: Duration::from_millis(300) })),
            Box::new(move |s| sink.lock().unwrap().push(s.clone())),
        )
        .with_conversation_quiet(Duration::from_millis(1500))
        .spawn();
        wait_for(&statuses, |s| s.busy);
        let events = until_end(&ask(&handle, &data, "hatırlat"));
        assert!(matches!(events.last(), Some(QaEvent::Done { .. })));
        let answered = Instant::now();
        let queued = statuses.lock().unwrap().last().unwrap().queued;
        assert!(queued > 0, "the question came before the queue was done");
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(statuses.lock().unwrap().last().unwrap().queued, queued, "nothing processed right after the answer");
        let done = wait_for(&statuses, |s| !s.busy && s.queued == 0);
        assert!(answered.elapsed() >= Duration::from_millis(1500));
        assert_eq!(done.last_error, None);
        handle.shutdown();
    }

    #[test]
    fn catches_up_on_start_and_reports_what_it_added() {
        let (_tmp, tx, statuses, data) = setup(Some(Box::new(Fixed(TASK))));
        let done = wait_for(&statuses, |s| !s.busy && s.added == 1);
        assert_eq!(done.queued, 0);
        assert_eq!(task_count(&data), 1);
        tx.shutdown();
    }

    #[test]
    fn without_a_model_notes_wait_in_the_queue() {
        // Review Focus 4
        let (_tmp, tx, statuses, data) = setup(None);
        let s = wait_for(&statuses, |s| s.queued == 1);
        assert_eq!(s.model, ModelState::NotInstalled);
        assert_eq!(task_count(&data), 0);
        tx.shutdown();
    }

    #[test]
    fn external_changes_wait_for_quiet_before_processing() {
        // Decision 5
        let (tmp, tx, statuses, data) = setup(Some(Box::new(Fixed(TASK))));
        wait_for(&statuses, |s| !s.busy && s.added == 1);
        let before = statuses.lock().unwrap().len();
        std::fs::write(tmp.path().join("notes/plan.md"), "Yarın dişçi var.").unwrap();
        tx.send(Command::EnqueueLater("notes/plan.md".into()));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(statuses.lock().unwrap().len(), before, "nothing happens before the quiet period");
        let start = Instant::now();
        loop {
            {
                let s = statuses.lock().unwrap();
                if s.len() > before && !s.last().unwrap().busy {
                    assert_eq!(s.last().unwrap().queued, 0);
                    assert_eq!(s.last().unwrap().last_error, None);
                    break;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(10), "the external change was never processed");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(task_count(&data), 1, "updated, not duplicated");
        tx.shutdown();
    }

    #[test]
    fn rescan_picks_up_notes_added_outside() {
        // Final review I5
        let (tmp, tx, statuses, data) = setup(Some(Box::new(Fixed(TASK))));
        wait_for(&statuses, |s| !s.busy && s.added == 1);
        std::fs::write(tmp.path().join("notes/ikinci.md"), "Cuma fatura.").unwrap();
        tx.send(Command::Rescan);
        wait_for(&statuses, |s| !s.busy && s.added == 2);
        assert_eq!(task_count(&data), 2);
        tx.shutdown();
    }

    struct Slow;
    impl Extractor for Slow {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            std::thread::sleep(Duration::from_millis(300));
            Ok(r#"{"items": []}"#.to_owned())
        }
    }

    #[test]
    fn shutdown_interrupts_a_long_run_and_keeps_the_rest_queued() {
        // Final review I6: replacing or closing a session must not wait for a whole catch-up
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let body: Vec<String> = (0..30).map(|i| format!("Paragraf {i}.")).collect();
        std::fs::write(vault.root.join("notes/uzun.md"), body.join("\n\n")).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let handle = Worker::new(vault, conn, Some(Box::new(Slow)), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).spawn();
        wait_for(&statuses, |s| s.busy);
        let started = Instant::now();
        handle.shutdown();
        assert!(started.elapsed() < Duration::from_secs(3), "shutdown took {:?}", started.elapsed());
        let queued: i64 =
            rusqlite::Connection::open(data.join("pla.db")).unwrap().query_row("SELECT COUNT(*) FROM extraction_queue", [], |r| r.get(0)).unwrap();
        assert_eq!(queued, 1, "the unfinished note waits for the next start");
    }
    #[test]
    fn reports_what_it_added_with_titles() {
        // FR-EXT-015: the UI shows each automatic addition with an Undo action
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(vault.root.join("notes/plan.md"), "Yarın dişçi.").unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let added = Arc::new(Mutex::new(Vec::<AddedItem>::new()));
        let sink = Arc::clone(&added);
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let status_sink = Arc::clone(&statuses);
        let handle = Worker::new(vault, conn, Some(Box::new(Fixed(TASK))), Box::new(move |s| status_sink.lock().unwrap().push(s.clone())))
            .with_added_listener(Box::new(move |items| sink.lock().unwrap().extend_from_slice(items)))
            .spawn();
        wait_for(&statuses, |s| !s.busy && s.added == 1);
        let got = added.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].kind.as_str(), got[0].title.as_str()), ("task", "Dişçi"));
        handle.shutdown();
    }

    struct SlowTask;
    impl Extractor for SlowTask {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            std::thread::sleep(Duration::from_millis(400));
            Ok(TASK.to_owned())
        }
    }

    #[test]
    fn additions_are_reported_while_a_long_run_continues() {
        // Final review I5: the first note's addition must not wait for the whole catch-up
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(vault.root.join(format!("notes/{name}.md")), format!("Yarın {name}.")).unwrap();
        }
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::<WorkerStatus>::new()));
        let status_sink = Arc::clone(&statuses);
        let busy_when_reported = Arc::new(Mutex::new(Vec::<bool>::new()));
        let (seen, probe) = (Arc::clone(&busy_when_reported), Arc::clone(&statuses));
        let handle = Worker::new(vault, conn, Some(Box::new(SlowTask)), Box::new(move |s| status_sink.lock().unwrap().push(s.clone())))
            .with_added_listener(Box::new(move |_| {
                let busy = probe.lock().unwrap().last().is_some_and(|s| s.busy);
                seen.lock().unwrap().push(busy);
            }))
            .spawn();
        wait_for(&statuses, |s| !s.busy && s.added == 3);
        let reports = busy_when_reported.lock().unwrap().clone();
        assert_eq!(reports.len(), 3, "one report per note: {reports:?}");
        assert!(reports[0], "the first report came while the run was still going");
        handle.shutdown();
    }
    #[test]
    fn pausing_stops_a_running_batch_between_notes() {
        // Final review I3: the tray says "paused", so the CPU must stop too
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        for name in ["a", "b", "c", "d"] {
            std::fs::write(vault.root.join(format!("notes/{name}.md")), format!("Yarın {name}.")).unwrap();
        }
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::<WorkerStatus>::new()));
        let sink = Arc::clone(&statuses);
        let handle = Worker::new(vault, conn, Some(Box::new(SlowTask)), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).spawn();
        wait_for(&statuses, |s| s.busy);
        handle.set_paused(true);
        let s = wait_for(&statuses, |s| s.paused && !s.busy);
        assert!(s.added < 4, "stopped early: {s:?}");
        assert!(s.queued >= 1, "the rest waits: {s:?}");
        assert_eq!(s.last_error, None, "a pause is not an error");
        handle.set_paused(false);
        wait_for(&statuses, |s| !s.paused && !s.busy && s.added == 4);
        handle.shutdown();
    }

    #[test]
    fn paused_work_waits_in_the_queue() {
        // FR-SCH-014 / FR-EXT-026
        let (tmp, tx, statuses, data) = setup(Some(Box::new(Fixed(TASK))));
        wait_for(&statuses, |s| !s.busy && s.added == 1);
        tx.send(Command::Pause(true));
        std::fs::write(tmp.path().join("notes/ikinci.md"), "Cuma fatura.").unwrap();
        tx.send(Command::Rescan);
        let s = wait_for(&statuses, |s| s.paused && s.queued >= 1);
        assert_eq!(s.added, 1);
        tx.send(Command::Pause(false));
        wait_for(&statuses, |s| !s.paused && !s.busy && s.added == 2);
        assert_eq!(task_count(&data), 2);
        tx.shutdown();
    }

    #[test]
    fn a_worker_started_paused_reads_nothing_until_it_is_resumed() {
        // user test O4: the pause lasts over a restart, so the notes changed meanwhile wait too
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(vault.root.join("notes/plan.md"), "Dişçiyi ara.").unwrap();
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let (statuses, calls) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)));
        let sink = Arc::clone(&statuses);
        let x = PerBlock { calls: Arc::clone(&calls), close_after: None };
        let handle = Worker::new(vault, conn, Some(Box::new(x)), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).with_paused(true).spawn();
        wait_for(&statuses, |s| s.queued == 1 && !s.busy);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "the model was not asked");
        assert!(statuses.lock().unwrap().iter().all(|s| s.paused), "and PLA says so from the first word on");
        handle.set_paused(false);
        wait_for(&statuses, |s| !s.paused && s.queued == 0 && !s.busy && s.added == 1);
    }

    #[test]
    fn a_paused_phone_starts_no_service_for_an_edit() {
        // FR-SCH-014: the service would only show "reading your notes" over a queue that waits
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        permit.set_foreground(true);
        let p = phone("", PerBlock { calls: Arc::default(), close_after: None }, &permit, false);
        p.handle.set_paused(true);
        std::fs::write(p._tmp.path().join("notes/plan.md"), "Dişçiyi ara.").unwrap();
        p.handle.send(Command::Enqueue("notes/plan.md".into()));
        let s = wait_for(&p.statuses, |s| s.paused && s.queued == 1);
        assert_eq!((s.added, p.wanted.load(Ordering::SeqCst)), (0, 0));
        p.handle.set_paused(false);
        wait_for(&p.statuses, |s| !s.paused && s.queued == 0 && !s.busy && s.added == 1);
        assert_eq!(p.wanted.load(Ordering::SeqCst), 1, "asked for when it goes on");
    }

    #[test]
    fn a_model_arriving_later_processes_the_waiting_notes() {
        // Model-manager spec § 5, Review Focus 4
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(vault.root.join("notes/plan.md"), "Yarın dişçi.").unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let handle = Worker::new(vault, conn, None, Box::new(move |s| sink.lock().unwrap().push(s.clone())))
            .with_extractor_factory(Box::new(|_| Box::new(Fixed(TASK))))
            .spawn();
        wait_for(&statuses, |s| s.queued == 1 && s.model == ModelState::NotInstalled);
        handle.send(Command::UseModel(pla_core::llm::ServerConfig::new("llama-server.exe".into(), "m.gguf".into())));
        wait_for(&statuses, |s| !s.busy && s.added == 1 && s.queued == 0);
        assert_eq!(task_count(&data), 1);
        handle.shutdown();
    }

    /// Ends like the model host: dropping it is what stops llama-server.
    struct Hosted(Arc<AtomicBool>);
    impl Extractor for Hosted {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(TASK.to_owned())
        }
    }
    impl Drop for Hosted {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    struct Counted(Arc<std::sync::atomic::AtomicUsize>);
    impl Extractor for Counted {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(300));
            Ok(TASK.to_owned())
        }
    }

    #[test]
    fn removing_the_model_does_not_wait_for_the_whole_queue() {
        // settings final review I1: a long catch-up queue must not hold the removal
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        for i in 0..20 {
            std::fs::write(vault.root.join(format!("notes/n{i}.md")), format!("Yarın {i} dişçi.")).unwrap();
        }
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handle = Worker::new(vault, conn, Some(Box::new(Counted(Arc::clone(&calls)))), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).spawn();
        wait_for(&statuses, |s| s.busy);
        let (ack, done) = std::sync::mpsc::channel();
        let asked = Instant::now();
        handle.drop_model(ack);
        done.recv_timeout(Duration::from_secs(5)).expect("answered between two model calls");
        assert!(asked.elapsed() < Duration::from_secs(2), "took {:?}", asked.elapsed());
        assert!(calls.load(Ordering::SeqCst) < 20, "the rest of the queue was not run first");
        let s = wait_for(&statuses, |s| s.model == ModelState::NotInstalled && !s.busy);
        assert_eq!(s.last_error, None, "removing is not an error");
        handle.shutdown();
    }

    /// Counts its model calls and how often it was told to stop its model (Task 3.6).
    struct Trimmable {
        calls: Arc<std::sync::atomic::AtomicUsize>,
        stops: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl Extractor for Trimmable {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            std::thread::sleep(Duration::from_millis(300));
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(TASK.to_owned())
        }
        fn stop_model(&mut self) {
            self.stops.fetch_add(1, Ordering::SeqCst);
        }
    }

    type Counter = Arc<std::sync::atomic::AtomicUsize>;
    type Statuses = Arc<Mutex<Vec<WorkerStatus>>>;

    fn trimmable(notes: usize) -> (tempfile::TempDir, WorkerHandle, Statuses, Counter, Counter) {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        for i in 0..notes {
            std::fs::write(vault.root.join(format!("notes/n{i}.md")), format!("Yarın {i} dişçi.")).unwrap();
        }
        let conn = open_databases(&tmp.path().join(".data")).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let (calls, stops) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        let model = Trimmable { calls: Arc::clone(&calls), stops: Arc::clone(&stops) };
        let handle = Worker::new(vault, conn, Some(Box::new(model)), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).spawn();
        (tmp, handle, statuses, calls, stops)
    }

    fn holds_within(what: impl Fn() -> bool, within: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < within {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        what()
    }

    #[test]
    fn android_trim_levels_map_to_the_two_that_matter() {
        assert_eq!(TrimLevel::from_android(5), None, "TRIM_MEMORY_RUNNING_MODERATE: PLA is in front");
        assert_eq!(TrimLevel::from_android(20), Some(TrimLevel::UiHidden));
        assert_eq!(TrimLevel::from_android(40), Some(TrimLevel::Background));
        assert_eq!(TrimLevel::from_android(80), Some(TrimLevel::Background), "TRIM_MEMORY_COMPLETE");
    }

    #[test]
    fn background_stops_the_model_within_two_seconds() {
        let (_tmp, handle, statuses, _calls, stops) = trimmable(0);
        wait_for(&statuses, |s| !s.busy && s.queued == 0);
        handle.send(Command::Trim(TrimLevel::Background));
        assert!(holds_within(|| stops.load(Ordering::SeqCst) == 1, Duration::from_secs(2)), "the idle model was not stopped");
        handle.shutdown();
    }

    #[test]
    fn ui_hidden_leaves_the_model_to_its_idle_timer() {
        let (_tmp, handle, statuses, _calls, stops) = trimmable(0);
        wait_for(&statuses, |s| !s.busy && s.queued == 0);
        handle.send(Command::Trim(TrimLevel::UiHidden));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(stops.load(Ordering::SeqCst), 0, "MODEL_IDLE_AFTER stops it later");
        handle.shutdown();
    }

    #[test]
    fn trim_while_the_service_works_keeps_the_model() {
        let (_tmp, handle, statuses, calls, stops) = trimmable(3);
        wait_for(&statuses, |s| s.busy);
        handle.send(Command::Trim(TrimLevel::Background));
        wait_for(&statuses, |s| !s.busy && s.queued == 0 && s.added == 3);
        assert_eq!(calls.load(Ordering::SeqCst), 3, "the trim did not cut the work short");
        assert!(holds_within(|| stops.load(Ordering::SeqCst) == 1, Duration::from_secs(2)), "stopped once the work was done");
        handle.shutdown();
    }

    /// A model whose server runs from its first use until it is stopped; it answers a question once
    /// `go` says so (or at once without one) and gives up when cancelled.
    #[derive(Clone, Default)]
    struct Server {
        running: Arc<AtomicBool>,
        thinking: Arc<AtomicBool>,
        hold: Arc<AtomicBool>,
        cancelled: Arc<AtomicBool>,
    }
    impl Server {
        fn think(&self, cancel: &AtomicBool) -> Result<(), LlmError> {
            self.running.store(true, Ordering::SeqCst);
            self.thinking.store(true, Ordering::SeqCst);
            while self.hold.load(Ordering::SeqCst) && !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            self.thinking.store(false, Ordering::SeqCst);
            if cancel.load(Ordering::SeqCst) {
                self.cancelled.store(true, Ordering::SeqCst);
                return Err(LlmError::Cancelled);
            }
            Ok(())
        }
        fn up(&self) -> bool {
            self.running.load(Ordering::SeqCst)
        }
    }
    impl Extractor for Server {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            self.running.store(true, Ordering::SeqCst);
            Ok(r#"{"items":[]}"#.to_owned())
        }
        fn is_running(&self) -> bool {
            self.up()
        }
        fn stop_model(&mut self) {
            self.running.store(false, Ordering::SeqCst);
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Server {
        fn complete(&mut self, _: &serde_json::Value, cancel: &AtomicBool) -> Result<String, LlmError> {
            self.think(cancel).map(|()| r#"{"tool":"answer","args":{}}"#.into())
        }
        fn stream(&mut self, _: &serde_json::Value, cancel: &AtomicBool, on: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            self.think(cancel)?;
            on("Merhaba.");
            Ok("Merhaba.".into())
        }
    }

    /// PLA in front on the phone, its one note read.
    fn phone_in_front() -> (Phone, Server, Arc<crate::permit::ModelPermit>) {
        let permit = Arc::new(crate::permit::ModelPermit::phone());
        permit.set_foreground(true);
        let server = Server::default();
        let p = phone_with("Not.", server.clone(), &permit, false, || None);
        wait_for(&p.statuses, |s| s.queued == 0 && !s.busy);
        (p, server, permit)
    }

    #[test]
    fn leaving_pla_stops_the_model_a_question_left_running() {
        // Android counts all the CPU time the server took while PLA was in front once it is behind,
        // and ends PLA for it ("excessive cpu"): the server must not outlive PLA's time in front
        let (p, server, permit) = phone_in_front();
        until_end(&ask(&p.handle, &p.data, "selam"));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(server.up(), "in front it stays for the next question");
        permit.set_foreground(false);
        p.handle.send(Command::Wake);
        assert!(holds_within(|| !server.up(), Duration::from_secs(3)), "the model outlived PLA's time in front");
        wait_for(&p.statuses, |s| s.model == ModelState::Off);
    }

    #[test]
    fn the_service_keeps_the_model_until_it_ends() {
        let (p, server, permit) = phone_in_front();
        until_end(&ask(&p.handle, &p.data, "selam"));
        permit.set_service(true);
        permit.set_foreground(false);
        p.handle.send(Command::Wake);
        std::thread::sleep(Duration::from_millis(2500));
        assert!(server.up(), "the service carries it");
        permit.set_service(false);
        assert!(holds_within(|| !server.up(), Duration::from_secs(3)), "the model outlived the service");
    }

    #[test]
    fn an_edit_saved_on_leaving_keeps_the_model_for_the_service() {
        let (p, server, permit) = phone_in_front();
        until_end(&ask(&p.handle, &p.data, "selam"));
        permit.set_foreground(false);
        p.handle.send(Command::Wake);
        std::fs::write(p._tmp.path().join("notes/plan.md"), "Not, uzadı.").unwrap();
        p.handle.send(Command::Enqueue("notes/plan.md".into()));
        wait_until("the service is asked for", || p.wanted.load(Ordering::SeqCst) > 0);
        std::thread::sleep(Duration::from_millis(1500));
        assert!(server.up(), "the service is starting: it goes on with this model");
        // refused: once Android no longer allows the start nothing will use the model
        assert!(holds_within(|| !server.up(), Duration::from_secs(5)), "no service came, the model stayed");
    }

    #[test]
    fn a_question_being_answered_wants_the_service_when_pla_is_left() {
        let (p, server, permit) = phone_in_front();
        assert!(!p.handle.left_front(), "nothing asked: no service");
        server.hold.store(true, Ordering::SeqCst);
        let events = ask(&p.handle, &p.data, "selam");
        wait_until("the model thinks", || server.thinking.load(Ordering::SeqCst));
        permit.set_foreground(false);
        assert!(p.handle.left_front());
        server.hold.store(false, Ordering::SeqCst);
        assert!(matches!(until_end(&events).last(), Some(QaEvent::Done { turn, .. }) if turn.status == "done"), "the answer is not cut short");
        wait_until("no question left", || !p.handle.asking());
    }

    #[test]
    fn stopping_the_service_stops_the_question_it_carries() {
        let (p, server, _permit) = phone_in_front();
        server.hold.store(true, Ordering::SeqCst);
        let events = ask(&p.handle, &p.data, "selam");
        wait_until("the model thinks", || server.thinking.load(Ordering::SeqCst));
        p.handle.stop_question();
        assert!(matches!(until_end(&events).last(), Some(QaEvent::Done { turn, .. }) if turn.status == "stopped"));
    }

    #[test]
    fn leaving_pla_ends_the_read_ahead() {
        let (p, server, permit) = phone_in_front();
        server.hold.store(true, Ordering::SeqCst);
        p.handle.warm(p.data.join("cache.db"));
        wait_until("the model reads ahead", || server.thinking.load(Ordering::SeqCst));
        permit.set_foreground(false);
        p.handle.left_front();
        assert!(holds_within(|| server.cancelled.load(Ordering::SeqCst) && !server.up(), Duration::from_secs(4)), "the read-ahead went on behind");
        // one that arrives behind does not start the model
        p.handle.warm(p.data.join("cache.db"));
        std::thread::sleep(Duration::from_millis(500));
        assert!(!server.up());
        // in front again it reads ahead as before
        permit.set_foreground(true);
        p.handle.warm(p.data.join("cache.db"));
        wait_until("the model reads ahead again", || server.thinking.load(Ordering::SeqCst));
        server.hold.store(false, Ordering::SeqCst);
    }

    /// One model call that takes as long as a slow CPU's (30 s) unless the worker interrupts it.
    struct Interruptible(Option<Arc<AtomicBool>>);
    impl Extractor for Interruptible {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(30) {
                if self.0.as_ref().is_some_and(|f| f.load(Ordering::SeqCst)) {
                    return Err(LlmError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(TASK.to_owned())
        }
        fn set_interrupt(&mut self, flag: Arc<AtomicBool>) {
            self.0 = Some(flag);
        }
    }

    #[test]
    fn removing_the_model_interrupts_the_call_in_flight() {
        // architecture review M5: the removal waited out a whole extraction request (up to 120 s)
        let (_tmp, handle, statuses, _data) = setup(Some(Box::new(Interruptible(None))));
        wait_for(&statuses, |s| s.busy);
        std::thread::sleep(Duration::from_millis(200)); // the call is running now
        let (ack, done) = std::sync::mpsc::channel();
        let asked = Instant::now();
        handle.drop_model(ack);
        done.recv_timeout(Duration::from_secs(10)).expect("the model was dropped");
        assert!(asked.elapsed() < Duration::from_secs(2), "took {:?}", asked.elapsed());
        let s = wait_for(&statuses, |s| s.model == ModelState::NotInstalled && !s.busy);
        assert_eq!(s.last_error, None, "removing is not an error");
        handle.shutdown();
    }

    #[test]
    fn a_run_the_phone_ended_is_recorded_with_its_reason() {
        // user test: a block stopped by heat was kept as "stopped by the user"
        use crate::runtime_policy::PauseReason;
        let (_tmp, handle, statuses, data) = setup(Some(Box::new(Interruptible(None))));
        wait_for(&statuses, |s| s.busy);
        std::thread::sleep(Duration::from_millis(200)); // the call is running now
        handle.interrupt_run(PauseReason::Hot.for_the_log());
        handle.interrupt_run("the background service ended"); // it stops because of the heat
        assert_eq!(wait_for(&statuses, |s| !s.busy).last_error, None, "the model did nothing wrong");
        let conn = rusqlite::Connection::open(data.join("pla.db")).unwrap();
        let why: String = conn.query_row("SELECT last_error FROM extraction_queue", [], |r| r.get(0)).unwrap();
        assert_eq!(why, "stopped: the phone is too hot");
        handle.shutdown();
    }

    #[test]
    fn removing_the_model_stops_it_before_saying_so() {
        // FR-MDL-019, settings Review Focus 2: the file can only be deleted once llama-server is gone
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let statuses = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&statuses);
        let dropped = Arc::new(AtomicBool::new(false));
        let handle = Worker::new(vault, conn, Some(Box::new(Hosted(Arc::clone(&dropped)))), Box::new(move |s| sink.lock().unwrap().push(s.clone()))).spawn();
        wait_for(&statuses, |s| s.model == ModelState::Off);
        let (ack, done) = std::sync::mpsc::channel();
        handle.send(Command::DropModel(ack));
        done.recv_timeout(Duration::from_secs(5)).expect("the worker answers");
        assert!(dropped.load(Ordering::SeqCst), "the host was dropped before the answer");
        wait_for(&statuses, |s| s.model == ModelState::NotInstalled);
        std::fs::write(tmp.path().join("notes/sonra.md"), "Yarın dişçi.").unwrap();
        handle.send(Command::Enqueue("notes/sonra.md".into()));
        let s = wait_for(&statuses, |s| s.queued >= 1);
        assert_eq!(s.added, 0, "no model, the note waits");
        handle.shutdown();
    }

    const COFFEE: &str = "Kahveyi sütsüz içerim.";
    const REMEMBERED: &str =
        r#"{"memories":[{"evidence":"Kahveyi sütsüz içerim.","file":"about","person":null,"topic":"kahve","text":"Kahveyi sütsüz içer."}],"forget":[]}"#;

    /// A running model that answers every question plainly and every memory request with
    /// `REMEMBERED`; the first `hold` memory requests think until they are stopped.
    struct Rememberer {
        hold: Arc<AtomicUsize>,
        bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    }
    fn is_memory_request(body: &serde_json::Value) -> bool {
        body["response_format"]["json_schema"]["name"] == "memory"
    }
    impl Extractor for Rememberer {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(r#"{"items":[]}"#.to_owned())
        }
        fn is_running(&self) -> bool {
            true
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Rememberer {
        fn complete(&mut self, body: &serde_json::Value, cancel: &AtomicBool) -> Result<String, LlmError> {
            self.bodies.lock().unwrap().push(body.clone());
            if !is_memory_request(body) {
                return Ok(r#"{"tool":"answer","args":{}}"#.into());
            }
            if self.hold.load(Ordering::SeqCst) > 0 {
                self.hold.fetch_sub(1, Ordering::SeqCst);
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Err(LlmError::Cancelled);
            }
            Ok(REMEMBERED.into())
        }
        fn stream(&mut self, body: &serde_json::Value, _: &AtomicBool, on: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            self.bodies.lock().unwrap().push(body.clone());
            on("Tamam.");
            Ok("Tamam.".into())
        }
    }

    struct Remembering {
        tmp: tempfile::TempDir,
        handle: WorkerHandle,
        data: std::path::PathBuf,
        added: std::sync::mpsc::Receiver<Vec<AddedItem>>,
        bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    }

    fn remembering(hold: usize) -> Remembering {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let model = Rememberer { hold: Arc::new(AtomicUsize::new(hold)), bodies: Arc::clone(&bodies) };
        let (tx, added) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, conn, Some(Box::new(model)), Box::new(|_| {}))
            .with_added_listener(Box::new(move |items| {
                let _ = tx.lock().unwrap().send(items.to_vec());
            }))
            .with_self_writes(Arc::new(crate::watcher::SelfWrites::new()))
            .spawn();
        Remembering { tmp, handle, data, added, bodies }
    }

    fn ask_topic(handle: &WorkerHandle, data: &std::path::Path, turn_id: &str, question: &str, new_topic: bool) -> Vec<QaEvent> {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        handle.ask(AskJob {
            turn_id: turn_id.into(),
            question: question.into(),
            new_topic,
            cache_path: data.join("cache.db"),
            memory: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
            on: Box::new(move |e| {
                let _ = tx.lock().unwrap().send(e);
            }),
        });
        until_end(&rx)
    }

    fn memory_file(tmp: &tempfile::TempDir) -> String {
        std::fs::read_to_string(tmp.path().join("memory").join(pla_core::recall::Role::About.file_name(crate::notify::ui_language()))).unwrap_or_default()
    }

    fn wait_until(what: &str, f: impl Fn() -> bool) {
        let start = Instant::now();
        while !f() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what} never happened");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_question_stops_remembering_and_it_runs_again_after() {
        // assistant memory Task 9: the memory step yields to a question and starts over
        let r = remembering(1);
        assert!(matches!(ask_topic(&r.handle, &r.data, "t1", COFFEE, true).last(), Some(QaEvent::Done { .. })));
        wait_until("the memory step", || r.bodies.lock().unwrap().iter().any(is_memory_request));
        let events = ask_topic(&r.handle, &r.data, "t2", "Bugün ne var?", false);
        assert!(matches!(events.last(), Some(QaEvent::Done { .. })), "the question is answered first: {events:?}");
        assert!(r.added.try_recv().is_err(), "nothing was remembered before the answer");
        let items = r.added.recv_timeout(Duration::from_secs(10)).expect("remembered after the answer");
        assert_eq!(items[0].title, "Kahveyi sütsüz içer.");
        assert!(r.bodies.lock().unwrap().iter().filter(|b| is_memory_request(b)).count() >= 2, "it ran again");
        assert!(memory_file(&r.tmp).contains("Kahveyi sütsüz içer."));
    }

    #[test]
    fn on_the_phone_remembering_waits_for_a_quiet_moment() {
        // mobile M3 Task 3.12: a question that stops background work reads its whole prompt again
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let model = Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::clone(&bodies) };
        let handle = Worker::new(vault, conn, Some(Box::new(model)), Box::new(|_| {})).with_conversation_quiet(Duration::from_millis(1500)).spawn();
        let asked = Instant::now();
        ask_topic(&handle, &data, "t1", COFFEE, true);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!bodies.lock().unwrap().iter().any(is_memory_request), "not right after the answer");
        wait_until("the memory step", || bodies.lock().unwrap().iter().any(is_memory_request));
        assert!(asked.elapsed() >= Duration::from_millis(1500));
    }

    #[test]
    fn a_memory_written_mid_conversation_waits_for_the_next_one() {
        // spec: what the chat writes joins the prompt from the next conversation on
        let r = remembering(0);
        ask_topic(&r.handle, &r.data, "t1", COFFEE, true);
        wait_until("the memory line", || memory_file(&r.tmp).contains("Kahveyi sütsüz içer."));
        let seen =
            |from: usize| r.bodies.lock().unwrap()[from..].iter().filter(|b| !is_memory_request(b)).any(|b| b.to_string().contains("Kahveyi sütsüz içer."));
        let before = r.bodies.lock().unwrap().len();
        ask_topic(&r.handle, &r.data, "t2", "Bugün ne var?", false);
        assert!(!seen(before), "the same conversation keeps the memory it started with");
        let before = r.bodies.lock().unwrap().len();
        ask_topic(&r.handle, &r.data, "t3", "Yarın ne var?", true);
        assert!(seen(before), "a new conversation reads the new line");
    }

    #[test]
    fn remembering_emits_memory_items() {
        let r = remembering(0);
        ask_topic(&r.handle, &r.data, "t1", COFFEE, true);
        let items = r.added.recv_timeout(Duration::from_secs(10)).expect("an item");
        let id = pla_core::recall::parse(pla_core::recall::Role::About, &memory_file(&r.tmp))[0].id.clone();
        assert_eq!(items, [AddedItem { kind: "memory".into(), id, title: "Kahveyi sütsüz içer.".into() }]);
    }

    const PHONE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DESK: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn device(id: &str, platform: &str) -> Device {
        Device { id: id.into(), name: platform.into(), platform: platform.into() }
    }

    /// A worker on a vault a phone and a desktop share; `synced`: a sync round ran since it started.
    struct Shared {
        tmp: tempfile::TempDir,
        data: std::path::PathBuf,
        handle: WorkerHandle,
        /// A second connection to the worker's pla.db.
        db: Connection,
        bodies: Arc<Mutex<Vec<serde_json::Value>>>,
        added: std::sync::mpsc::Receiver<Vec<AddedItem>>,
    }

    fn shared(own: &str, platform: &str, with_model: bool, synced: bool) -> Shared {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        pla_core::sync::join::enable(&conn).unwrap();
        for d in [device(PHONE, "android"), device(DESK, "linux")] {
            pla_core::device::write_heartbeat(&vault.root, &d, Local::now().fixed_offset()).unwrap();
        }
        // a round of an earlier run of PLA
        pla_core::sync::cycle::run_once(&conn, &vault.root, own, 1_766_300_000_000).unwrap();
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let model = Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::clone(&bodies) };
        let extractor = with_model.then(|| Box::new(model) as Box<dyn Extractor + Send>);
        let (tx, added) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, conn, extractor, Box::new(|_| {}))
            .with_device(Some(device(own, platform)))
            .with_added_listener(Box::new(move |items| {
                let _ = tx.lock().unwrap().send(items.to_vec());
            }))
            .spawn();
        let db = pla_core::db::connect(&data.join("pla.db")).unwrap();
        if synced {
            pla_core::sync::cycle::run_once(&db, tmp.path(), own, 1_766_300_060_000).unwrap();
        }
        Shared { tmp, data, handle, db, bodies, added }
    }

    fn rows(db: &Connection, table: &str) -> i64 {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_device_that_is_not_the_writer_proposes_instead_of_writing() {
        // MOB-MEM-001
        let s = shared(PHONE, "android", true, true);
        ask_topic(&s.handle, &s.data, "t1", COFFEE, true);
        wait_until("the proposal", || rows(&s.db, "memory_inbox") == 1);
        std::thread::sleep(Duration::from_millis(1500)); // a tick: the phone does not drain its own
        assert_eq!((rows(&s.db, "memory_inbox"), rows(&s.db, "memory_turn")), (1, 0));
        assert_eq!(memory_file(&s.tmp), "", "no file is written here");
        assert!(s.added.try_recv().is_err(), "nothing to undo here");
        let changes = inbox::waiting(&s.db).unwrap().remove(0).changes;
        assert!(matches!(&changes[..], [pla_core::recall::Change::Add(p)] if p.text == "Kahveyi sütsüz içer."), "{changes:?}");
    }

    #[test]
    fn the_injected_writer_answer_is_enough_to_propose() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let model = Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::default() };
        let handle = Worker::new(vault, conn, Some(Box::new(model)), Box::new(|_| {})).with_memory_writer(Box::new(|_| false)).spawn();
        ask_topic(&handle, &data, "t1", COFFEE, true);
        let db = pla_core::db::connect(&data.join("pla.db")).unwrap();
        wait_until("the proposal", || rows(&db, "memory_inbox") == 1);
        assert_eq!(memory_file(&tmp), "");
    }

    #[test]
    fn a_proposal_waits_for_a_writer_that_can_read_it() {
        // an older PLA marks the unknown table as applied and never reads it again
        let s = shared(PHONE, "android", true, true);
        let beat = s.tmp.path().join(".pla/devices").join(format!("{DESK}.json"));
        let new = std::fs::read_to_string(&beat).unwrap();
        let mut old: serde_json::Value = serde_json::from_str(&new).unwrap();
        old.as_object_mut().unwrap().remove("sync_level").expect("a level");
        std::fs::write(&beat, old.to_string()).unwrap();
        ask_topic(&s.handle, &s.data, "t1", COFFEE, true);
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!((rows(&s.db, "memory_inbox"), rows(&s.db, "memory_turn")), (0, 1), "the turn waits");
        assert!(!s.bodies.lock().unwrap().iter().any(is_memory_request), "and costs no model call");
        std::fs::write(&beat, new).unwrap(); // the desktop was updated
        wait_until("the proposal", || rows(&s.db, "memory_inbox") == 1);
        assert_eq!(rows(&s.db, "memory_turn"), 0);
    }

    fn coffee_proposal(db: &Connection) {
        let change = pla_core::recall::Change::Add(pla_core::recall::Proposal {
            text: "Kahveyi sütsüz içer.".into(),
            topic: "kahve".into(),
            role: pla_core::recall::Role::About,
            person: None,
            kind: pla_core::recall::Kind::Said,
            source: None,
        });
        inbox::propose(db, &[change], Local::now().fixed_offset()).unwrap();
    }

    #[test]
    fn the_writer_writes_what_the_phone_learned_without_a_model() {
        let s = shared(DESK, "linux", false, true);
        coffee_proposal(&s.db);
        let items = s.added.recv_timeout(Duration::from_secs(10)).expect("announced like a line it learned itself");
        let id = pla_core::recall::parse(pla_core::recall::Role::About, &memory_file(&s.tmp))[0].id.clone();
        assert_eq!(items, [AddedItem { kind: "memory".into(), id, title: "Kahveyi sütsüz içer.".into() }]);
        wait_until("the row's deletion", || rows(&s.db, "memory_inbox") == 0);
    }

    #[test]
    fn the_writer_reads_the_other_logs_before_it_writes_a_proposal() {
        // the round of an earlier run is not enough: another device may have been the writer since
        let s = shared(DESK, "linux", false, false);
        coffee_proposal(&s.db);
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!((rows(&s.db, "memory_inbox"), memory_file(&s.tmp).as_str()), (1, ""));
        pla_core::sync::cycle::run_once(&s.db, s.tmp.path(), DESK, 1_766_300_060_000).unwrap();
        wait_until("the line", || memory_file(&s.tmp).contains("Kahveyi sütsüz içer."));
    }

    #[test]
    fn a_turn_survives_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join(".data");
        let start = |quiet: Duration| {
            let conn = open_databases(&data).unwrap().pla;
            let model = Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::default() };
            Worker::new(open_vault(tmp.path()).unwrap(), conn, Some(Box::new(model)), Box::new(|_| {})).with_conversation_quiet(quiet).spawn()
        };
        let first = start(Duration::from_secs(60));
        ask_topic(&first, &data, "t1", COFFEE, true);
        first.shutdown(); // Android ended PLA before the conversation went quiet
        assert_eq!(memory_file(&tmp), "");
        let second = start(Duration::ZERO);
        wait_until("the memory line", || memory_file(&tmp).contains("Kahveyi sütsüz içer."));
        second.shutdown();
        assert_eq!(rows(&open_databases(&data).unwrap().pla, "memory_turn"), 0);
    }

    /// A `Rememberer` that goes down after `idle` without requests, as `ModelHost` does.
    struct Idling {
        inner: Rememberer,
        idle: Duration,
        last_used: Option<Instant>,
        stopped: Arc<AtomicBool>,
    }
    impl Extractor for Idling {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(r#"{"items":[]}"#.to_owned())
        }
        fn is_running(&self) -> bool {
            self.last_used.is_some()
        }
        fn tick(&mut self) {
            if self.last_used.is_some_and(|t| t.elapsed() >= self.idle) {
                self.last_used = None;
                self.stopped.store(true, Ordering::SeqCst);
            }
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Idling {
        fn complete(&mut self, body: &serde_json::Value, cancel: &AtomicBool) -> Result<String, LlmError> {
            let answer = self.inner.complete(body, cancel);
            self.last_used = Some(Instant::now());
            answer
        }
        fn stream(&mut self, body: &serde_json::Value, cancel: &AtomicBool, on: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            let answer = self.inner.stream(body, cancel, on);
            self.last_used = Some(Instant::now());
            answer
        }
    }

    #[test]
    fn the_memory_step_runs_before_the_idle_model_stops() {
        // the phone's own times, twelve times as fast (the tick stays a second)
        let (quiet, idle) = (PHONE_CONVERSATION_QUIET / 12, PHONE_MODEL_IDLE_AFTER / 12);
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let stopped = Arc::new(AtomicBool::new(false));
        let inner = Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::default() };
        let model = Idling { inner, idle, last_used: None, stopped: Arc::clone(&stopped) };
        let handle = Worker::new(vault, conn, Some(Box::new(model)), Box::new(|_| {})).with_conversation_quiet(quiet).spawn();
        ask_topic(&handle, &data, "t1", COFFEE, true);
        wait_until("the memory line or the model's stop", || stopped.load(Ordering::SeqCst) || memory_file(&tmp).contains("Kahveyi sütsüz içer."));
        assert!(!stopped.load(Ordering::SeqCst), "the model went down first");
    }

    #[test]
    fn on_the_phone_a_left_over_turn_waits_when_the_panel_opens() {
        // the prompt just read ahead stays in the model's cache for the question about to come
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        let turn = Turn {
            turn_id: "t0".into(),
            question: COFFEE.into(),
            answer: "Tamam.".into(),
            tools: Vec::new(),
            created_at: Local::now().to_rfc3339(),
            status: "done".into(),
            new_topic: true,
        };
        qa::save_turn(&conn, &turn).unwrap();
        inbox::queue_turn(&conn, "t0", None, Local::now().fixed_offset()).unwrap();
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let model = Idling {
            inner: Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::clone(&bodies) },
            idle: Duration::from_secs(60),
            last_used: None, // off until the panel opens
            stopped: Arc::default(),
        };
        let handle = Worker::new(vault, conn, Some(Box::new(model)), Box::new(|_| {})).with_conversation_quiet(Duration::from_millis(2500)).spawn();
        handle.warm(data.join("cache.db"));
        wait_until("the read-ahead", || !bodies.lock().unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!bodies.lock().unwrap().iter().any(is_memory_request), "not right after the read-ahead");
        wait_until("the memory step", || bodies.lock().unwrap().iter().any(is_memory_request));
    }

    /// A turn from an earlier run of PLA, said `ago`.
    fn left_over(conn: &Connection, id: &str, ago: chrono::TimeDelta) {
        let said = Local::now().fixed_offset() - ago;
        let turn = Turn {
            turn_id: id.into(),
            question: COFFEE.into(),
            answer: "Tamam.".into(),
            tools: Vec::new(),
            created_at: said.to_rfc3339(),
            status: "done".into(),
            new_topic: true,
        };
        qa::save_turn(conn, &turn).unwrap();
        inbox::queue_turn(conn, id, None, said).unwrap();
    }

    #[test]
    fn a_turn_left_over_for_days_does_not_replace_what_was_said_since() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        left_over(&conn, "t0", chrono::TimeDelta::days(2));
        let since = pla_core::recall::Change::Add(pla_core::recall::Proposal {
            text: "Kahveyi sütlü içer.".into(),
            topic: "kahve".into(),
            role: pla_core::recall::Role::About,
            person: None,
            kind: pla_core::recall::Kind::Said,
            source: None,
        });
        let (now, lang) = (Local::now().fixed_offset(), crate::notify::ui_language());
        pla_core::recall::apply_said(&vault, &conn, &[since], now - chrono::TimeDelta::days(1), now, lang, &|_| {}).unwrap();
        let model = Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::default() };
        let (tx, added) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let handle = Worker::new(vault, conn, Some(Box::new(model)), Box::new(|_| {}))
            .with_added_listener(Box::new(move |items| {
                let _ = tx.lock().unwrap().send(items.to_vec());
            }))
            .spawn();
        let db = pla_core::db::connect(&data.join("pla.db")).unwrap();
        wait_until("the memory step", || rows(&db, "memory_turn") == 0);
        handle.shutdown();
        let about = memory_file(&tmp);
        assert!(about.contains("Kahveyi sütlü içer.") && !about.contains("sütsüz"), "{about}");
        assert!(added.try_recv().is_err(), "nothing was added");
    }

    #[test]
    fn a_proposed_turn_travels_with_the_time_it_was_said() {
        let s = shared(PHONE, "android", true, true);
        left_over(&s.db, "t0", chrono::TimeDelta::days(2));
        wait_until("the proposal", || rows(&s.db, "memory_inbox") == 1);
        let age = Local::now().fixed_offset() - inbox::waiting(&s.db).unwrap()[0].said_at;
        assert_eq!(age.num_hours(), 48);
    }

    /// A `Rememberer` whose memory requests fail `failures` times; `dies`: the server goes with
    /// them and comes back with the next question.
    struct Failing {
        inner: Rememberer,
        failures: usize,
        dies: bool,
        up: bool,
    }
    impl Extractor for Failing {
        fn extract_raw(&mut self, _: NaiveDate, _: &str) -> Result<String, LlmError> {
            Ok(r#"{"items":[]}"#.to_owned())
        }
        fn is_running(&self) -> bool {
            self.up
        }
        fn chat_model(&mut self) -> Option<&mut dyn pla_core::qa::ChatModel> {
            Some(self)
        }
    }
    impl pla_core::qa::ChatModel for Failing {
        fn complete(&mut self, body: &serde_json::Value, cancel: &AtomicBool) -> Result<String, LlmError> {
            self.up = true;
            let answer = self.inner.complete(body, cancel);
            if is_memory_request(body) && self.failures > 0 {
                self.failures -= 1;
                self.up = !self.dies;
                return Err(LlmError::Http("connection reset by peer".into()));
            }
            answer
        }
        fn stream(&mut self, body: &serde_json::Value, cancel: &AtomicBool, on: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
            self.inner.stream(body, cancel, on)
        }
    }

    fn failing(
        failures: usize,
        dies: bool,
        prepare: impl Fn(&Connection),
    ) -> (tempfile::TempDir, std::path::PathBuf, Worker, Arc<Mutex<Vec<serde_json::Value>>>) {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join(".data");
        let conn = open_databases(&data).unwrap().pla;
        prepare(&conn);
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let inner = Rememberer { hold: Arc::new(AtomicUsize::new(0)), bodies: Arc::clone(&bodies) };
        let model = Failing { inner, failures, dies, up: true };
        let worker = Worker::new(open_vault(tmp.path()).unwrap(), conn, Some(Box::new(model)), Box::new(|_| {}));
        (tmp, data, worker, bodies)
    }

    fn memory_calls(bodies: &Arc<Mutex<Vec<serde_json::Value>>>) -> usize {
        bodies.lock().unwrap().iter().filter(|b| is_memory_request(b)).count()
    }

    #[test]
    fn a_turn_whose_model_was_killed_is_tried_when_the_model_is_up_again() {
        let (tmp, data, worker, bodies) = failing(1, true, |_| {});
        let handle = worker.spawn();
        let db = pla_core::db::connect(&data.join("pla.db")).unwrap();
        ask_topic(&handle, &data, "t1", COFFEE, true);
        wait_until("the first try", || memory_calls(&bodies) == 1);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!((memory_calls(&bodies), rows(&db, "memory_turn")), (1, 1), "it waits; the model is not started for it");
        ask_topic(&handle, &data, "t2", "Bugün ne var?", false);
        wait_until("the memory line", || memory_file(&tmp).contains("Kahveyi sütsüz içer."));
        wait_until("an empty queue", || rows(&db, "memory_turn") == 0);
    }

    #[test]
    fn a_turn_the_model_always_fails_on_is_let_go() {
        let (_tmp, data, worker, bodies) = failing(usize::MAX, false, |c| left_over(c, "t0", chrono::TimeDelta::zero()));
        let _handle = worker.spawn();
        let db = pla_core::db::connect(&data.join("pla.db")).unwrap();
        wait_until("the end of the turn", || rows(&db, "memory_turn") == 0);
        assert_eq!(memory_calls(&bodies), 3);
    }

    #[test]
    fn a_database_error_after_the_model_does_not_ask_it_again_at_once() {
        // the phone's proposal cannot be written
        let (_tmp, data, worker, bodies) = failing(0, false, |c| {
            left_over(c, "t0", chrono::TimeDelta::zero());
            c.execute_batch("CREATE TEMP TRIGGER full BEFORE INSERT ON main.memory_inbox BEGIN SELECT RAISE(ABORT, 'disk full'); END").unwrap();
        });
        let _handle = worker.with_memory_writer(Box::new(|_| false)).with_memory_retry(Duration::from_millis(2500)).spawn();
        let db = pla_core::db::connect(&data.join("pla.db")).unwrap();
        wait_until("the first try", || memory_calls(&bodies) == 1);
        std::thread::sleep(Duration::from_millis(1800));
        assert_eq!((memory_calls(&bodies), rows(&db, "memory_turn")), (1, 1), "kept, and not again within the pause");
        wait_until("the end of the turn", || rows(&db, "memory_turn") == 0);
        assert_eq!(memory_calls(&bodies), 3, "three tries in all");
    }

    #[test]
    fn a_turn_is_kept_while_a_memory_file_cannot_be_written() {
        let (tmp, data, worker, bodies) = failing(0, false, |c| left_over(c, "t0", chrono::TimeDelta::zero()));
        let rules = tmp.path().join("memory").join(pla_core::recall::Role::Rules.file_name(crate::notify::ui_language()));
        std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
        std::fs::write(&rules, [0xff, 0xfe]).unwrap();
        let _handle = worker.with_memory_retry(Duration::from_millis(500)).spawn();
        let db = pla_core::db::connect(&data.join("pla.db")).unwrap();
        wait_until("the first try", || memory_calls(&bodies) == 1);
        std::fs::remove_file(&rules).unwrap();
        wait_until("the memory line", || memory_file(&tmp).contains("Kahveyi sütsüz içer."));
        wait_until("an empty queue", || rows(&db, "memory_turn") == 0);
    }
}
