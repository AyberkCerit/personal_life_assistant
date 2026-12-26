//! The llama.cpp `llama-server` sidecar (FR-MDL-011, -012, -015, -017, -020, -021; NFR-SEC-002).
//! Only the Rust core talks to it; it listens on 127.0.0.1 behind a per-run API key.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use serde_json::Value;

use crate::extraction::{parse_extraction, request_body, RawExtraction};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub server_bin: PathBuf,
    pub model: PathBuf,
    pub ctx_size: u32,
    pub threads: u32,
    pub startup_timeout: Duration,
    /// Run as the embedding server (FR-MEM-004) instead of the chat model.
    pub embedding: bool,
    /// Where the running server's process id is kept, so the next start can end a server a killed
    /// PLA left behind (`ModelHost::cleanup_orphans`, MOB-MDL-007). None: no file.
    pub pid_file: Option<PathBuf>,
}

/// The pid files of the chat and the embedding server, in the folder `with_pid_dir` names.
pub const PID_FILE: &str = "llama.pid";
pub const EMBED_PID_FILE: &str = "llama-embed.pid";

/// NFR-PERF-012: a model uses at most N−1 logical cores (one stays for the editor), and at most
/// four: more gives little on a laptop and heats it. The reference PC has four.
pub fn model_threads(logical_cores: usize) -> u32 {
    logical_cores.saturating_sub(1).clamp(1, 4) as u32
}

fn default_threads() -> u32 {
    model_threads(std::thread::available_parallelism().map_or(4, |n| n.get()))
}

impl ServerConfig {
    pub fn new(server_bin: PathBuf, model: PathBuf) -> Self {
        Self { server_bin, model, ctx_size: 8192, threads: default_threads(), startup_timeout: Duration::from_secs(30), embedding: false, pid_file: None }
    }

    /// EmbeddingGemma: a 2 048-token window, one batch as large as a whole input.
    pub fn embedding(server_bin: PathBuf, model: PathBuf) -> Self {
        Self { server_bin, model, ctx_size: 2048, threads: default_threads(), startup_timeout: Duration::from_secs(30), embedding: true, pid_file: None }
    }

    /// Keeps the server's pid in `dir` (`PID_FILE`, or `EMBED_PID_FILE` for the embedding server).
    pub fn with_pid_dir(mut self, dir: &Path) -> Self {
        self.pid_file = Some(dir.join(if self.embedding { EMBED_PID_FILE } else { PID_FILE }));
        self
    }

    pub fn args(&self, port: u16) -> Vec<String> {
        let mut args: Vec<String> = vec!["-m".into(), self.model.to_string_lossy().into_owned()];
        if self.embedding {
            for (flag, value) in [
                ("-t", self.threads.to_string()),
                ("-c", self.ctx_size.to_string()),
                ("-ngl", "0".into()),
                ("-np", "1".into()),
                ("--host", "127.0.0.1".into()),
                ("--port", port.to_string()),
                ("-ub", self.ctx_size.to_string()),
                ("-b", self.ctx_size.to_string()),
            ] {
                args.push(flag.into());
                args.push(value);
            }
            args.push("--embeddings".into());
            // Repacked, Q8_0 starts in 2.3 s and takes 430 MB of private memory; read as it is, 0.9 s and
            // 68 MB, which lets it start beside the chat model on a phone. Chunks take 2.5 times as long,
            // still well inside the limit (S25 FE, research/mobile-spike/RESULTS.md, M6 Task 6.6).
            if cfg!(target_os = "android") {
                args.push("--no-repack".into());
            }
            args.push("--no-webui".into());
            return args;
        }
        for (flag, value) in [
            ("-t", self.threads.to_string()),
            ("-c", self.ctx_size.to_string()),
            ("-ngl", "0".into()),
            ("-np", "1".into()),
            ("--host", "127.0.0.1".into()),
            ("--port", port.to_string()),
            ("--reasoning", "off".into()),
            ("-fa", "on".into()),
            ("-ctk", "q8_0".into()),
            ("-ctv", "q8_0".into()),
            ("-ub", "256".into()),
            ("-b", "512".into()),
            // nl-quality: the prompt cache defaults to 8 GiB and grew by a gigabyte over a hundred
            // questions; 512 MiB keeps the speed (a repeated prompt in 0.4 s, not 25 s) and a bound
            ("--cache-ram", "512".into()),
        ] {
            args.push(flag.into());
            args.push(value);
        }
        // On x86 the Q4_0 weights repacked for AVX2 live in private memory: 1.51 GB instead of 0.29 GB
        // with the same extraction speed (1.69 s vs 1.73 s per note, Linux, 4 threads, 2026-12-09) and held-out accuracy 0.925 vs 0.93 (McNemar p = 1.0).
        // ARM keeps repacking, which is what makes Q4_0 fast there (mobile M0).
        if cfg!(target_arch = "x86_64") {
            args.push("--no-repack".into());
        }
        // NFR-MOB-PERF-005: mapped and kept resident, Gemma 4 E2B's per-layer embeddings put the model's
        // start-up peak RSS at 2,572–3,874 MiB (up to ~1.4 GB more file pages); read on demand it is
        // 2,477–2,559 MiB with the same prompt and generation speed (S25 FE, 2026-12-14).
        if cfg!(target_os = "android") {
            args.push("-lzm".into());
            args.push("on".into());
        }
        args.push("--no-webui".into());
        args
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("llama-server not found: {0}")]
    MissingBinary(PathBuf),
    #[error("model file not found: {0}")]
    MissingModel(PathBuf),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("random generator failed: {0}")]
    Random(String),
    #[error("llama-server exited during startup: {0}")]
    Exited(String),
    #[error("llama-server was not healthy within {0:?}")]
    StartupTimeout(Duration),
    #[error("request to llama-server failed: {0}")]
    Http(String),
    #[error("llama-server refused the request with status {0}")]
    Status(u16),
    #[error("llama-server did not answer in time")]
    Timeout,
    #[error("unexpected response from llama-server")]
    BadResponse,
    #[error("stopped by the user")]
    Cancelled,
    /// Not by the user: what else needed the model, or why the phone took it away.
    #[error("stopped: {0}")]
    Stopped(&'static str),
    #[error("model answer is not valid extraction JSON: {0}")]
    InvalidJson(#[from] serde_json::Error),
}

impl LlmError {
    /// The server refused this text or gave up on it: the text's own problem. Everything else is an
    /// outage or a stop (FR-EXT-022), and the text is asked about again later.
    pub fn is_about_the_text(&self) -> bool {
        matches!(self, Self::Status(400..=499) | Self::Timeout | Self::BadResponse)
    }
}

/// 256-bit key from the OS CSPRNG, hex encoded. Lives only in memory and the child's environment.
pub fn new_api_key() -> Result<String, LlmError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| LlmError::Random(e.to_string()))?;
    Ok(hex::encode(bytes))
}

pub fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

/// Plain HTTP to 127.0.0.1 only: environment proxies are ignored (NFR-SEC-001).
fn local_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().proxy(None).timeout_global(Some(timeout)).build().into()
}

fn http_agent() -> ureq::Agent {
    local_agent(Duration::from_secs(120))
}

/// A question can take minutes on a slow CPU (an 8k-token prompt, then the answer); Stop ends it.
fn chat_agent() -> ureq::Agent {
    local_agent(Duration::from_secs(600))
}

/// Eight chunks take a few seconds on a CPU; more means the server is stuck (FR-MEM-003).
fn embed_agent() -> ureq::Agent {
    local_agent(Duration::from_secs(30))
}

/// One health probe must not outlive the startup limit (FR-MDL-014).
fn health_agent() -> ureq::Agent {
    local_agent(Duration::from_secs(1))
}

const STDERR_TAIL_LINES: usize = 20;

pub(crate) fn wait_until_healthy(child: &mut Child, health: &ureq::Agent, base_url: &str, timeout: Duration) -> Result<(), LlmError> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Err(LlmError::Exited(status.to_string()));
        }
        if health.get(format!("{base_url}/health")).call().is_ok() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(LlmError::StartupTimeout(timeout));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Ties a child process to PLA's lifetime: when PLA exits for any reason (closed, crashed, killed
/// in Task Manager) Windows ends the child too, so a multi-GB model never lingers (FR-MDL-017).
#[cfg(windows)]
pub(crate) fn kill_with_parent(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    struct Job(HANDLE);
    // SAFETY: a job handle is a kernel handle usable from any thread; it is never closed (lives as long as PLA).
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    let job = JOB.get_or_init(|| {
        // SAFETY: plain Win32 calls with valid arguments; the handle is checked before use.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            (ok != 0).then_some(Job(handle))
        }
    });
    if let Some(Job(handle)) = job {
        // SAFETY: both handles are valid for the duration of the call.
        unsafe {
            AssignProcessToJobObject(*handle, child.as_raw_handle() as HANDLE);
        }
    }
}

#[cfg(not(windows))]
pub(crate) fn kill_with_parent(_child: &Child) {}

/// Linux and Android: the child gets SIGKILL when the thread that started it ends, which is when PLA
/// exits, crashes or is killed (FR-MDL-017, MOB-MDL-007); the worker thread that owns the server
/// stops it itself before it ends. Set before `spawn`, unlike the Windows job object.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn die_with_parent(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: getpid is async-signal-safe; it runs before the fork.
    let parent = unsafe { libc::getpid() };
    // SAFETY: the closure runs in the forked child before exec and calls only async-signal-safe functions.
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // PLA died between the fork and the prctl: the signal will never come, so do not start.
            if libc::getppid() != parent {
                return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
            }
            Ok(())
        });
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) fn die_with_parent(_cmd: &mut Command) {}

/// When a process started, in clock ticks since boot (`/proc/<pid>/stat` field 22): with the pid it
/// names one process, so a pid the system gave to something else since is never killed.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn process_start(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name (field 2) may hold spaces and parentheses: count from its closing one.
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn process_start(_pid: u32) -> Option<u64> {
    None
}

/// Records a running server in `file`: `<pid> <start>`, or `<pid>` where the start time is unknown.
fn write_pid_file(file: &Path, pid: u32) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let line = match process_start(pid) {
        Some(start) => format!("{pid} {start}\n"),
        None => format!("{pid}\n"),
    };
    std::fs::write(file, line)
}

/// Ends the server `file` names if it is still the same process, and removes the file. Returns
/// whether a process was ended. Only Linux and Android can tell that the pid was not reused; on
/// Windows the job object already ends the server with PLA, so the file is only removed.
fn end_orphan(file: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else { return false };
    let mut parts = text.split_whitespace();
    let pid = parts.next().and_then(|p| p.parse::<u32>().ok());
    let start = parts.next().and_then(|s| s.parse::<u64>().ok());
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let ended = match (pid, start) {
        (Some(pid), Some(start)) if pid > 1 && process_start(pid) == Some(start) => {
            // SAFETY: plain syscall; the pid names the very process PLA started (same start time).
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) == 0 }
        }
        _ => false,
    };
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let ended = {
        let _ = (pid, start);
        false
    };
    let _ = std::fs::remove_file(file);
    ended
}

pub struct LlamaServer {
    child: Child,
    base_url: String,
    api_key: String,
    agent: ureq::Agent,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    stderr_reader: Option<JoinHandle<()>>,
    /// A stopped chat request still running in llama-server (`-np 1`): the next request waits for
    /// it, so a resumed extraction does not time out behind it (final review I4).
    in_flight: Mutex<Option<JoinHandle<()>>>,
    /// Removed when the server is stopped.
    pid_file: Option<PathBuf>,
}

impl LlamaServer {
    pub fn start(cfg: &ServerConfig) -> Result<Self, LlmError> {
        if !cfg.server_bin.is_file() {
            return Err(LlmError::MissingBinary(cfg.server_bin.clone()));
        }
        if !cfg.model.is_file() {
            return Err(LlmError::MissingModel(cfg.model.clone()));
        }
        let port = free_port()?;
        let api_key = new_api_key()?;

        let mut cmd = Command::new(&cfg.server_bin);
        cmd.args(cfg.args(port)).env("LLAMA_API_KEY", &api_key).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        die_with_parent(&mut cmd);
        let mut child = cmd.spawn()?;
        kill_with_parent(&child);
        if let Some(file) = &cfg.pid_file {
            // Best effort: without the file only the next start's cleanup is lost, not the server.
            let _ = write_pid_file(file, child.id());
        }

        // Keep the last stderr lines for error messages; the pipe must be drained or the server blocks.
        let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_LINES)));
        let stderr_reader = child.stderr.take().map(|stderr| {
            let tail = Arc::clone(&stderr_tail);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = Vec::new();
                while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                    let mut tail = tail.lock().expect("stderr tail lock");
                    if tail.len() == STDERR_TAIL_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(String::from_utf8_lossy(&line).trim_end().to_owned());
                    line.clear();
                }
            })
        });

        let mut server = Self {
            child,
            base_url: format!("http://127.0.0.1:{port}"),
            api_key,
            agent: http_agent(),
            stderr_tail,
            stderr_reader,
            in_flight: Mutex::new(None),
            pid_file: cfg.pid_file.clone(),
        };
        match wait_until_healthy(&mut server.child, &health_agent(), &server.base_url, cfg.startup_timeout) {
            Ok(()) => Ok(server),
            Err(LlmError::Exited(status)) => {
                if let Some(reader) = server.stderr_reader.take() {
                    let _ = reader.join(); // the pipe closed with the process
                }
                let tail = server.stderr_tail.lock().expect("stderr tail lock").iter().cloned().collect::<Vec<_>>().join(" | ");
                Err(LlmError::Exited(if tail.is_empty() { status } else { format!("{status}: {tail}") }))
            }
            Err(e) => Err(e), // Drop kills the child
        }
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The model's raw JSON answer for one block of text; `LlmError::Cancelled` soon after `cancel`
    /// is set (removing the model must not wait out a slow request, architecture review M5).
    /// Streamed, though nobody reads the tokens: a stopped request closes its connection at the
    /// next token and llama-server stops generating (the phone's Stop, mobile M3 Task 3.5), where
    /// a plain request would run to its end and keep the CPU busy.
    pub fn extract_raw(&self, reference: NaiveDate, text: &str, cancel: &AtomicBool) -> Result<String, LlmError> {
        self.settle();
        let url = format!("{}/v1/chat/completions", self.base_url);
        let mut ignore = |_: &str| {};
        post(self.agent.clone(), url, self.api_key.clone(), request_body(reference, text), cancel, Some(&mut ignore), &self.in_flight)
    }

    /// FR-MEM-004: one vector per text (L2-normalised by the server).
    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, LlmError> {
        self.settle();
        let mut response = embed_agent()
            .post(format!("{}/v1/embeddings", self.base_url))
            .header("Authorization", &format!("Bearer {}", self.api_key))
            .send_json(serde_json::json!({ "input": texts }))
            .map_err(http_error)?;
        let body: Value = response.body_mut().read_json().map_err(|e| LlmError::Http(e.to_string()))?;
        let data = body["data"].as_array().ok_or(LlmError::BadResponse)?;
        let mut out = vec![Vec::new(); texts.len()];
        for item in data {
            let i = item["index"].as_u64().ok_or(LlmError::BadResponse)? as usize;
            let v: Vec<f32> = item["embedding"].as_array().ok_or(LlmError::BadResponse)?.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect();
            *out.get_mut(i).ok_or(LlmError::BadResponse)? = v;
        }
        Ok(out)
    }

    pub fn extract(&self, reference: NaiveDate, text: &str) -> Result<RawExtraction, LlmError> {
        Ok(parse_extraction(&self.extract_raw(reference, text, &AtomicBool::new(false))?)?)
    }
}

/// What a chat request sends back to the waiting thread.
enum Piece {
    Token(String),
    Done(String),
    Failed(LlmError),
}

fn http_error(e: ureq::Error) -> LlmError {
    match e {
        ureq::Error::StatusCode(code) => LlmError::Status(code),
        ureq::Error::Timeout(_) => LlmError::Timeout,
        other => LlmError::Http(other.to_string()),
    }
}

impl LlamaServer {
    /// Waits for a stopped request to leave the server (a stream ends at its next token).
    fn settle(&self) {
        if let Some(handle) = self.in_flight.lock().expect("in-flight lock").take() {
            let _ = handle.join();
        }
    }

    /// FR-QA-003/013: one chat request, stopped within a second once `cancel` is set (see `post`).
    fn chat(&self, body: &Value, cancel: &AtomicBool, on_token: Option<&mut dyn FnMut(&str)>) -> Result<String, LlmError> {
        self.settle();
        let url = format!("{}/v1/chat/completions", self.base_url);
        post(chat_agent(), url, self.api_key.clone(), body.clone(), cancel, on_token, &self.in_flight)
    }
}

/// Runs one request on its own thread and waits for it, looking at `cancel` every 100 ms, so Stop
/// (or removing the model) answers within a second even while the model still reads the prompt.
/// When stopped, the request thread finds no one listening and drops the connection, which ends
/// the generation in llama-server; it is left in `in_flight` for the next request to wait for
/// (`-np 1`). With `on_token`, the answer is streamed.
fn post(
    agent: ureq::Agent,
    url: String,
    key: String,
    mut body: Value,
    cancel: &AtomicBool,
    mut on_token: Option<&mut dyn FnMut(&str)>,
    in_flight: &Mutex<Option<JoinHandle<()>>>,
) -> Result<String, LlmError> {
    let (tx, rx) = std::sync::mpsc::channel::<Piece>();
    let stream = on_token.is_some();
    body["stream"] = Value::Bool(stream);
    let handle = std::thread::spawn(move || {
        let response = agent.post(url).header("Authorization", &format!("Bearer {key}")).send_json(&body);
        let mut response = match response {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(Piece::Failed(http_error(e)));
                return;
            }
        };
        if !stream {
            let piece = match response.body_mut().read_json::<Value>() {
                Ok(v) => v["choices"][0]["message"]["content"].as_str().map_or(Piece::Failed(LlmError::BadResponse), |s| Piece::Done(s.to_owned())),
                Err(e) => Piece::Failed(LlmError::Http(e.to_string())),
            };
            let _ = tx.send(piece);
            return;
        }
        let reader = BufReader::new(response.body_mut().as_reader());
        let mut whole = String::new();
        let mut finished = false;
        for line in reader.lines() {
            let Ok(line) = line else {
                let _ = tx.send(Piece::Failed(LlmError::Http("the answer stream broke off".into())));
                return;
            };
            let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" {
                finished = true;
                break;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else { continue };
            if let Some(token) = chunk["choices"][0]["delta"]["content"].as_str().filter(|t| !t.is_empty()) {
                whole.push_str(token);
                if tx.send(Piece::Token(token.to_owned())).is_err() {
                    return; // stopped: dropping the response closes the connection
                }
            }
        }
        // a stream that ends without [DONE] was cut off (the server died): not a whole answer
        let _ = tx.send(if finished { Piece::Done(whole) } else { Piece::Failed(LlmError::Http("the answer stream broke off".into())) });
    });
    loop {
        if cancel.load(Ordering::SeqCst) {
            *in_flight.lock().expect("in-flight lock") = Some(handle);
            return Err(LlmError::Cancelled);
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Piece::Token(t)) => {
                if let Some(f) = on_token.as_mut() {
                    f(&t);
                }
            }
            Ok(Piece::Done(text)) => return Ok(text),
            Ok(Piece::Failed(e)) => return Err(e),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(LlmError::BadResponse),
        }
    }
}

impl crate::qa::ChatModel for LlamaServer {
    fn complete(&mut self, body: &Value, cancel: &AtomicBool) -> Result<String, LlmError> {
        self.chat(body, cancel, None)
    }

    fn stream(&mut self, body: &Value, cancel: &AtomicBool, on_token: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
        self.chat(body, cancel, Some(on_token))
    }
}

impl Drop for LlamaServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(file) = &self.pid_file {
            let _ = std::fs::remove_file(file);
        }
    }
}

impl crate::pipeline::Extractor for LlamaServer {
    fn extract_raw(&mut self, reference: NaiveDate, text: &str) -> Result<String, LlmError> {
        LlamaServer::extract_raw(self, reference, text, &AtomicBool::new(false))
    }
}

/// What a model host says about starting its server, which takes from seconds to half a minute (FR-MDL-014).
#[derive(Debug)]
pub enum ServerStart<'a> {
    Starting,
    Running,
    /// Also the second try failed, or a file it needs is missing.
    Failed(&'a LlmError),
}

/// Hears `ServerStart`, on the thread whose request started the server.
pub type OnStart = Box<dyn Fn(ServerStart<'_>) + Send>;

/// Owns the sidecar: starts it on first use, retries a failed start once (FR-MDL-014),
/// restarts it after a crash and stops it after `idle_after` without requests (FR-MDL-013).
pub struct ModelHost {
    cfg: ServerConfig,
    idle_after: Duration,
    server: Option<LlamaServer>,
    last_used: Instant,
    start_attempts: u32,
    /// The model file's name: stored with each vector it makes (FR-MEM-013).
    model_id: String,
    /// When the embedding server last failed to start: it is not tried again for a while, so a
    /// question is not held up and the indexer does not spawn it every 2 s (final review I2).
    failed_at: Option<Instant>,
    /// Stops an extraction in flight (`Extractor::set_interrupt`).
    interrupt: Arc<AtomicBool>,
    on_start: Option<OnStart>,
}

/// How long a failed embedding server is left alone.
const EMBED_RETRY_AFTER: Duration = Duration::from_secs(300);

impl ModelHost {
    pub fn new(cfg: ServerConfig, idle_after: Duration) -> Self {
        let model_id = cfg.model.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Self {
            cfg,
            idle_after,
            server: None,
            last_used: Instant::now(),
            start_attempts: 0,
            model_id,
            failed_at: None,
            interrupt: Arc::default(),
            on_start: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.server.is_some()
    }

    /// At startup, before any model runs: ends the chat and embedding servers a previous PLA left in
    /// `pid_dir` (killed or crashed while its model ran, MOB-MDL-007) and removes their pid files.
    /// Returns how many servers were ended.
    pub fn cleanup_orphans(pid_dir: &Path) -> usize {
        [PID_FILE, EMBED_PID_FILE].iter().filter(|name| end_orphan(&pid_dir.join(name))).count()
    }

    pub fn start_attempts(&self) -> u32 {
        self.start_attempts
    }

    /// Also forgets a server that is gone (Android ended it for its memory), so nobody takes it for
    /// running and starts it again for work that only wanted a model that is up.
    pub fn stop_if_idle(&mut self) -> bool {
        if self.server.as_mut().is_some_and(|s| !s.is_alive()) {
            self.server = None;
            return true;
        }
        if self.server.is_some() && self.last_used.elapsed() >= self.idle_after {
            self.server = None;
            return true;
        }
        false
    }

    pub fn stop(&mut self) {
        self.server = None;
    }

    fn tell(&self, step: ServerStart<'_>) {
        if let Some(listener) = &self.on_start {
            listener(step);
        }
    }

    fn server(&mut self) -> Result<&LlamaServer, LlmError> {
        if self.server.as_mut().is_some_and(|s| !s.is_alive()) {
            self.server = None;
        }
        if self.server.is_none() {
            if self.cfg.embedding && self.failed_at.is_some_and(|t| t.elapsed() < EMBED_RETRY_AFTER) {
                return Err(LlmError::Exited("the embedding server failed to start a moment ago".into()));
            }
            self.tell(ServerStart::Starting);
            self.start_attempts += 1;
            let started = match LlamaServer::start(&self.cfg) {
                Err(LlmError::MissingBinary(p)) => Err(LlmError::MissingBinary(p)),
                Err(LlmError::MissingModel(p)) => Err(LlmError::MissingModel(p)),
                Err(_) => {
                    self.start_attempts += 1;
                    LlamaServer::start(&self.cfg)
                }
                ok => ok,
            };
            let started = match started {
                Ok(s) => s,
                Err(e) => {
                    self.failed_at = Some(Instant::now());
                    self.tell(ServerStart::Failed(&e));
                    return Err(e);
                }
            };
            self.failed_at = None;
            self.server = Some(started);
            self.tell(ServerStart::Running);
        }
        Ok(self.server.as_ref().expect("server was just started"))
    }
}

impl crate::memory::Embedder for ModelHost {
    fn model_id(&self) -> &str {
        self.model_id.as_str()
    }

    fn embed(&mut self, texts: &[String], stop: &AtomicBool) -> Result<Vec<Vec<f32>>, LlmError> {
        if stop.load(Ordering::SeqCst) {
            return Err(LlmError::Cancelled);
        }
        let vectors = self.server()?.embed(texts);
        self.last_used = Instant::now();
        vectors
    }

    fn tick(&mut self) {
        self.stop_if_idle();
    }

    fn release(&mut self) {
        self.stop();
    }
}

impl crate::qa::ChatModel for ModelHost {
    fn complete(&mut self, body: &Value, cancel: &AtomicBool) -> Result<String, LlmError> {
        let answer = self.server()?.chat(body, cancel, None);
        self.last_used = Instant::now();
        answer
    }

    fn stream(&mut self, body: &Value, cancel: &AtomicBool, on_token: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
        let answer = self.server()?.chat(body, cancel, Some(on_token));
        self.last_used = Instant::now();
        answer
    }
}

impl crate::pipeline::Extractor for ModelHost {
    fn extract_raw(&mut self, reference: NaiveDate, text: &str) -> Result<String, LlmError> {
        let interrupt = Arc::clone(&self.interrupt);
        let answer = self.server()?.extract_raw(reference, text, &interrupt);
        self.last_used = Instant::now();
        answer
    }

    fn tick(&mut self) {
        self.stop_if_idle();
    }

    fn stop_model(&mut self) {
        self.stop();
    }

    fn is_running(&self) -> bool {
        ModelHost::is_running(self)
    }

    fn set_interrupt(&mut self, flag: Arc<AtomicBool>) {
        self.interrupt = flag;
    }

    fn set_start_listener(&mut self, listener: OnStart) {
        self.on_start = Some(listener);
    }

    fn chat_model(&mut self) -> Option<&mut dyn crate::qa::ChatModel> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::Extractor;

    fn dying_config() -> (tempfile::TempDir, ServerConfig) {
        let tmp = tempfile::tempdir().unwrap();
        let model = tmp.path().join("m.gguf");
        std::fs::write(&model, b"not a model").unwrap();
        let mut cfg = ServerConfig::new(std::env::current_exe().unwrap(), model);
        cfg.startup_timeout = Duration::from_secs(20);
        (tmp, cfg)
    }

    #[test]
    fn startup_failure_reports_what_the_server_printed() {
        // The test binary rejects llama-server's flags and prints why on stderr.
        let (_tmp, cfg) = dying_config();
        let Err(LlmError::Exited(message)) = LlamaServer::start(&cfg) else { panic!("expected Exited") };
        assert!(message.to_lowercase().contains("option"), "stderr tail missing: {message}");
    }

    #[test]
    fn model_host_retries_a_failed_start_once() {
        let (_tmp, cfg) = dying_config();
        let mut host = ModelHost::new(cfg, Duration::from_secs(60));
        let reference = NaiveDate::from_ymd_opt(2026, 10, 6).unwrap();
        assert!(matches!(host.extract_raw(reference, "x"), Err(LlmError::Exited(_))));
        assert_eq!(host.start_attempts(), 2);
        assert!(!host.is_running());
    }

    #[test]
    fn model_host_does_not_retry_a_missing_model() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = ServerConfig::new(std::env::current_exe().unwrap(), tmp.path().join("yok.gguf"));
        let mut host = ModelHost::new(cfg, Duration::from_secs(60));
        let reference = NaiveDate::from_ymd_opt(2026, 10, 6).unwrap();
        assert!(matches!(host.extract_raw(reference, "x"), Err(LlmError::MissingModel(_))));
        assert_eq!(host.start_attempts(), 1);
        assert!(!host.stop_if_idle(), "nothing to stop");
    }

    #[test]
    fn a_host_says_that_its_server_starts_and_how_that_went() {
        // user test finding B-20: the status bar said "idle" for as long as the start took
        let (_tmp, cfg) = dying_config();
        let mut host = ModelHost::new(cfg, Duration::from_secs(60));
        let said = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&said);
        host.set_start_listener(Box::new(move |step| heard.lock().unwrap().push(format!("{step:?}"))));
        let reference = NaiveDate::from_ymd_opt(2026, 10, 6).unwrap();
        assert!(host.extract_raw(reference, "x").is_err());
        let said = said.lock().unwrap();
        assert_eq!(said.len(), 2, "one word for both tries: {said:?}");
        assert_eq!(said[0], "Starting");
        assert!(said[1].starts_with("Failed(Exited("), "{said:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_silent_listener_cannot_stall_startup_past_the_limit() {
        // A port that accepts connections but never answers must not block each probe for minutes.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for conn in listener.incoming() {
                held.push(conn);
            }
        });
        let mut child = Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        let started = Instant::now();
        let result = wait_until_healthy(&mut child, &health_agent(), &format!("http://127.0.0.1:{port}"), Duration::from_secs(3));
        let _ = child.kill();
        assert!(matches!(result, Err(LlmError::StartupTimeout(_))));
        assert!(started.elapsed() < Duration::from_secs(6), "took {:?}", started.elapsed());
    }

    #[test]
    fn a_request_stops_soon_after_it_is_cancelled() {
        // architecture review M5: removing the model must not wait out a 120 s extraction
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://127.0.0.1:{}/v1/chat/completions", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for conn in listener.incoming() {
                held.push(conn); // reads nothing, answers nothing
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
        });
        let in_flight = Mutex::new(None);
        let started = Instant::now();
        let result = post(http_agent(), url, "key".into(), serde_json::json!({}), &cancel, None, &in_flight);
        assert!(matches!(result, Err(LlmError::Cancelled)), "{result:?}");
        assert!(started.elapsed() < Duration::from_secs(2), "took {:?}", started.elapsed());
        assert!(in_flight.lock().unwrap().is_some(), "the next request waits for this one to leave");
    }

    #[test]
    fn api_key_is_256_bit_hex_and_fresh() {
        let a = new_api_key().unwrap();
        let b = new_api_key().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn http_agent_ignores_system_proxies() {
        // NFR-SEC-001: HTTP_PROXY/ALL_PROXY must never route sidecar traffic off the machine.
        // The proxy is read from the environment when the agent is built, so set one for that moment.
        // (Port 9 is "discard": should another test build an agent meanwhile, its requests fail fast.)
        std::env::set_var("ALL_PROXY", "http://127.0.0.1:9");
        let agent = http_agent();
        std::env::remove_var("ALL_PROXY");
        assert!(agent.config().proxy().is_none(), "proxy picked up: {:?}", agent.config().proxy());
    }

    #[test]
    fn free_port_is_nonzero() {
        assert_ne!(free_port().unwrap(), 0);
    }

    #[test]
    fn a_model_leaves_one_core_free() {
        // NFR-PERF-012: the reference PC has 4 logical cores; 4 threads would take them all
        assert_eq!(model_threads(4), 3);
        assert_eq!(model_threads(16), 4);
        assert_eq!(model_threads(2), 1);
        assert_eq!(model_threads(1), 1);
    }

    #[test]
    fn args_bind_localhost_with_low_memory_flags_and_no_key() {
        let cfg = ServerConfig::new("llama-server.exe".into(), "m.gguf".into());
        let args = cfg.args(5555).join(" ");
        for expected in
            ["--host 127.0.0.1", "--port 5555", "-c 8192", "-ngl 0", "-fa on", "-ctk q8_0", "-ctv q8_0", "-ub 256", "-b 512", "--cache-ram 512", "--no-webui"]
        {
            assert!(args.contains(expected), "missing `{expected}` in `{args}`");
        }
        assert!(args.contains(&format!("-t {}", cfg.threads)) && cfg.threads <= 4);
        assert!(!args.contains("api-key"), "API key must not appear on the command line (NFR-SEC-002)");
    }

    #[test]
    fn x86_keeps_the_weights_mapped_instead_of_repacking_them() {
        let args = ServerConfig::new("llama-server".into(), "m.gguf".into()).args(5555);
        assert_eq!(args.iter().any(|a| a == "--no-repack"), cfg!(target_arch = "x86_64"));
    }

    #[test]
    fn android_reads_the_per_layer_embeddings_on_demand() {
        let args = ServerConfig::new("llama-server".into(), "m.gguf".into()).args(5555).join(" ");
        assert_eq!(args.contains("-lzm on"), cfg!(target_os = "android"));
    }

    #[test]
    fn the_embedding_server_has_its_own_flags() {
        // FR-MEM-004: same local-only rules, embedding mode, one batch per input
        let cfg = ServerConfig::embedding("llama-server.exe".into(), "embeddinggemma-300M-Q8_0.gguf".into());
        let args = cfg.args(5556).join(" ");
        for expected in ["--host 127.0.0.1", "--port 5556", "-c 2048", "-ub 2048", "-b 2048", "--embeddings", "-ngl 0"] {
            assert!(args.contains(expected), "missing `{expected}` in `{args}`");
        }
        assert!(!args.contains("--reasoning") && !args.contains("api-key"));
        assert_eq!(args.contains("--no-repack"), cfg!(target_os = "android"), "light enough to start beside the chat model");
        let host = ModelHost::new(cfg, Duration::from_secs(60));
        assert_eq!(crate::memory::Embedder::model_id(&host), "embeddinggemma-300M-Q8_0.gguf");
    }

    #[test]
    fn a_failed_embedding_server_is_left_alone_for_a_while() {
        // final review I2: no respawn every 2 s, no long wait for every question
        let (_tmp, mut cfg) = dying_config();
        cfg.embedding = true;
        let mut host = ModelHost::new(cfg, Duration::from_secs(60));
        let stop = std::sync::atomic::AtomicBool::new(false);
        assert!(crate::memory::Embedder::embed(&mut host, &["x".into()], &stop).is_err());
        let tried = host.start_attempts();
        let started = Instant::now();
        assert!(crate::memory::Embedder::embed(&mut host, &["x".into()], &stop).is_err());
        assert_eq!(host.start_attempts(), tried, "not started again");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn missing_files_are_reported_before_spawning() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = ServerConfig::new(tmp.path().join("nope.exe"), tmp.path().join("nope.gguf"));
        assert!(matches!(LlamaServer::start(&cfg), Err(LlmError::MissingBinary(_))));
    }

    #[test]
    fn a_server_that_dies_at_startup_fails_fast() {
        // Review Focus 4: the test binary itself rejects llama-server's flags and exits at once.
        let tmp = tempfile::tempdir().unwrap();
        let model = tmp.path().join("m.gguf");
        std::fs::write(&model, b"not a model").unwrap();
        let mut cfg = ServerConfig::new(std::env::current_exe().unwrap(), model);
        cfg.startup_timeout = Duration::from_secs(20);
        let started = Instant::now();
        assert!(matches!(LlamaServer::start(&cfg), Err(LlmError::Exited(_))));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(windows)]
    #[test]
    fn child_processes_die_with_their_parent() {
        // Final review C2: a closed, crashed or killed PLA must not leave llama-server behind
        if std::env::var_os("PLA_JOB_PARENT").is_some() {
            let child = Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
            kill_with_parent(&child);
            println!("CHILD_PID={}", child.id());
            std::process::exit(0); // leaves without dropping or killing the child
        }
        // Read the pid line and wait for the parent to exit; do not wait for the pipe to close, because a
        // child that inherited it would keep it open (that is exactly what this test must not depend on).
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "llm::tests::child_processes_die_with_their_parent", "--nocapture", "--test-threads=1"])
            .env("PLA_JOB_PARENT", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(parent.stdout.take().unwrap());
        let mut pid = None;
        let mut line = String::new();
        while pid.is_none() && reader.read_line(&mut line).unwrap() > 0 {
            pid = line.split("CHILD_PID=").nth(1).and_then(|s| s.trim().parse::<u32>().ok());
            line.clear();
        }
        let pid = pid.expect("parent printed the child pid");
        parent.wait().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let list = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
            if !String::from_utf8_lossy(&list.stdout).contains(&pid.to_string()) {
                break;
            }
            assert!(Instant::now() < deadline, "child {pid} outlived its parent");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_server_killed_from_outside_no_longer_counts_as_running() {
        // Android ends the biggest process first: nothing may take the model for one that is up
        let (_tmp, cfg) = dying_config();
        let mut host = ModelHost::new(cfg, Duration::from_secs(60));
        host.server = Some(LlamaServer {
            child: sleeper(),
            base_url: "http://127.0.0.1:9".into(),
            api_key: String::new(),
            agent: http_agent(),
            stderr_tail: Arc::default(),
            stderr_reader: None,
            in_flight: Mutex::new(None),
            pid_file: None,
        });
        Extractor::tick(&mut host);
        assert!(host.is_running());
        let child = &mut host.server.as_mut().unwrap().child;
        child.kill().unwrap();
        child.wait().unwrap();
        Extractor::tick(&mut host);
        assert!(!host.is_running());
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn sleeper() -> Child {
        Command::new("sleep").arg("60").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn orphan_server_from_a_previous_run_is_killed_on_start() {
        // MOB-MDL-007: PLA was killed while its model ran; the next start ends the server it left.
        use std::os::unix::process::ExitStatusExt;
        let tmp = tempfile::tempdir().unwrap();
        let mut orphan = sleeper();
        write_pid_file(&tmp.path().join(PID_FILE), orphan.id()).unwrap();
        assert_eq!(ModelHost::cleanup_orphans(tmp.path()), 1);
        assert_eq!(orphan.wait().unwrap().signal(), Some(libc::SIGKILL));
        assert!(!tmp.path().join(PID_FILE).exists());
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn a_pid_reused_by_another_process_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let mut other = sleeper();
        let start = process_start(other.id()).unwrap();
        // The file names this pid with another start time: the server ended and the pid went to someone else.
        std::fs::write(tmp.path().join(EMBED_PID_FILE), format!("{} {}\n", other.id(), start + 1)).unwrap();
        assert_eq!(ModelHost::cleanup_orphans(tmp.path()), 0);
        assert!(matches!(other.try_wait(), Ok(None)), "the other process still runs");
        assert!(!tmp.path().join(EMBED_PID_FILE).exists());
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn nothing_to_clean_up_is_fine() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(ModelHost::cleanup_orphans(tmp.path()), 0);
        std::fs::write(tmp.path().join(PID_FILE), "not a pid").unwrap();
        assert_eq!(ModelHost::cleanup_orphans(tmp.path()), 0);
        assert!(!tmp.path().join(PID_FILE).exists());
    }

    #[test]
    fn each_server_keeps_its_own_pid_file() {
        let dir = Path::new("data");
        assert_eq!(ServerConfig::new("s".into(), "m".into()).with_pid_dir(dir).pid_file, Some(dir.join(PID_FILE)));
        assert_eq!(ServerConfig::embedding("s".into(), "m".into()).with_pid_dir(dir).pid_file, Some(dir.join(EMBED_PID_FILE)));
    }

    #[test]
    fn a_stopped_server_leaves_no_pid_file() {
        let (tmp, cfg) = dying_config();
        let cfg = cfg.with_pid_dir(tmp.path());
        assert!(LlamaServer::start(&cfg).is_err());
        assert!(!tmp.path().join(PID_FILE).exists());
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn child_processes_die_with_their_parent_on_linux() {
        // The Linux side of final review C2: PR_SET_PDEATHSIG instead of a job object.
        if std::env::var_os("PLA_PDEATH_PARENT").is_some() {
            let mut cmd = Command::new("sleep");
            cmd.arg("60").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            die_with_parent(&mut cmd);
            let child = cmd.spawn().unwrap();
            println!("CHILD_PID={}", child.id());
            std::process::exit(0); // leaves without killing the child
        }
        let mut parent = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "llm::tests::child_processes_die_with_their_parent_on_linux", "--nocapture", "--test-threads=1"])
            .env("PLA_PDEATH_PARENT", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(parent.stdout.take().unwrap());
        let mut pid = None;
        let mut line = String::new();
        while pid.is_none() && reader.read_line(&mut line).unwrap() > 0 {
            pid = line.split("CHILD_PID=").nth(1).and_then(|s| s.trim().parse::<u32>().ok());
            line.clear();
        }
        let pid = pid.expect("parent printed the child pid");
        parent.wait().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        // Gone, or a zombie waiting for its new parent to reap it: either way no longer running.
        while std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| !stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')))
        {
            assert!(Instant::now() < deadline, "child {pid} outlived its parent");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
