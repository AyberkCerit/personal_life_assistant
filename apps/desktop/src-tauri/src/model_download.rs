//! One model download at a time, on its own thread (model-manager spec § 5).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use pla_core::models::catalog::CatalogEntry;
use pla_core::models::download::{self as dl, DownloadError, Progress};
use pla_core::models::policy::UrlPolicy;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    pub kind: &'static str,
    pub needed: Option<u64>,
    pub available: Option<u64>,
    /// The HTTP status of a refusing server.
    pub status: Option<u16>,
    pub detail: String,
}

impl From<&DownloadError> for Failure {
    fn from(e: &DownloadError) -> Self {
        let status = if let DownloadError::Http(code) = e { Some(*code) } else { None };
        let (kind, needed, available) = match e {
            DownloadError::Network(_) | DownloadError::Paused => ("network", None, None),
            DownloadError::Http(_) => ("http", None, None),
            DownloadError::HostNotAllowed(_) => ("host", None, None),
            DownloadError::NotHttps => ("https", None, None),
            DownloadError::InsufficientSpace { needed, available } => ("space", Some(*needed), Some(*available)),
            DownloadError::ChecksumMismatch => ("checksum", None, None),
            DownloadError::Io(_) => ("io", None, None),
            DownloadError::Metered => ("metered", None, None),
        };
        Self { kind, needed, available, status, detail: e.to_string() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DownloadState {
    Running {
        progress: Progress,
    },
    /// `metered`: paused because the phone left Wi-Fi (MOB-MDL-003); going on needs the user's yes.
    Paused {
        received: u64,
        total: u64,
        metered: bool,
    },
    Failed {
        failure: Failure,
        received: u64,
        total: u64,
    },
    Done {
        path: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlreadyRunning;

/// Downloads `entry` into `dir` as the app does: progress every second, and a connection silent
/// for a minute gives up with the part kept (FR-MDL-001…007). A phone keeps 1 GiB free
/// (MOB-MDL-002) and stops when `metered` says the network became cellular (MOB-MDL-003).
pub fn download(
    entry: &CatalogEntry,
    dir: &std::path::Path,
    policy: &dyn UrlPolicy,
    cancel: &AtomicBool,
    report: &mut dyn FnMut(Progress),
    metered: &dyn Fn() -> bool,
) -> Result<PathBuf, DownloadError> {
    let spare = if cfg!(target_os = "android") { dl::MOBILE_SPARE_BYTES } else { dl::SPARE_BYTES };
    let req = dl::Request {
        entry,
        dir,
        policy,
        free_space: &dl::free_space,
        cancel,
        progress_every: Duration::from_secs(1),
        stall_after: Duration::from_secs(60),
        spare,
        metered,
    };
    dl::download(&req, report)
}

type Run = dyn FnOnce(&AtomicBool, &mut dyn FnMut(Progress)) -> Result<PathBuf, DownloadError> + Send;

#[derive(Default)]
pub struct ModelDownloads {
    state: Arc<Mutex<Option<DownloadState>>>,
    cancel: Arc<AtomicBool>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Set by the run once its last state is out: the thread is only returning now.
    ending: Arc<AtomicBool>,
}

impl ModelDownloads {
    /// Starts `run` on a thread unless one is still running. `on_event` sees every state change,
    /// `on_done` the verified file.
    pub fn start(
        &self,
        run: impl FnOnce(&AtomicBool, &mut dyn FnMut(Progress)) -> Result<PathBuf, DownloadError> + Send + 'static,
        on_event: impl Fn(&DownloadState) + Send + 'static,
        on_done: impl FnOnce(PathBuf) + Send + 'static,
    ) -> Result<(), AlreadyRunning> {
        let mut thread = self.thread.lock().expect("download thread lock");
        if thread.as_ref().is_some_and(|t| !t.is_finished()) {
            if !self.ending.load(Ordering::SeqCst) {
                return Err(AlreadyRunning);
            }
            // Paused a moment ago and resumed at once: the old run has said its last word.
            let _ = thread.take().map(|t| t.join());
        }
        self.cancel.store(false, Ordering::SeqCst);
        self.ending.store(false, Ordering::SeqCst);
        let (state, cancel, ending) = (Arc::clone(&self.state), Arc::clone(&self.cancel), Arc::clone(&self.ending));
        let run: Box<Run> = Box::new(run);
        *thread = Some(
            std::thread::Builder::new()
                .name("pla-model-download".into())
                .spawn(move || {
                    let set = |s: DownloadState| {
                        *state.lock().expect("download state lock") = Some(s.clone());
                        on_event(&s);
                    };
                    let mut last = (0u64, 0u64);
                    let result = run(&cancel, &mut |p: Progress| {
                        last = (p.received, p.total);
                        set(DownloadState::Running { progress: p });
                    });
                    // From here on only the last state is left to send; a new start may wait for it.
                    ending.store(true, Ordering::SeqCst);
                    match result {
                        Ok(path) => {
                            set(DownloadState::Done { path: path.to_string_lossy().into_owned() });
                            on_done(path);
                        }
                        Err(DownloadError::Paused) => set(DownloadState::Paused { received: last.0, total: last.1, metered: false }),
                        Err(DownloadError::Metered) => set(DownloadState::Paused { received: last.0, total: last.1, metered: true }),
                        Err(e) => set(DownloadState::Failed { failure: Failure::from(&e), received: last.0, total: last.1 }),
                    }
                })
                .expect("spawn model download"),
        );
        Ok(())
    }

    pub fn pause(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn current(&self) -> Option<DownloadState> {
        self.state.lock().expect("download state lock").clone()
    }

    /// On exit: ask the run to stop and wait at most `wait` (a read stuck on a dead connection
    /// must not hold Quit; the `.part` stays for the next start).
    pub fn shutdown(&self, wait: Duration) {
        self.pause();
        let deadline = Instant::now() + wait;
        let mut thread = self.thread.lock().expect("download thread lock");
        while thread.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if thread.as_ref().is_some_and(|t| t.is_finished()) {
            let _ = thread.take().map(|t| t.join());
        }
    }
}

/// After a restart nothing is running, but a `.part` file says how far an earlier download got:
/// show it as paused so the card offers "Resume" (deferred model minor).
pub fn leftover(part: &std::path::Path, total: u64) -> Option<DownloadState> {
    let received = std::fs::metadata(part).ok().filter(|m| m.is_file())?.len();
    (received > 0).then_some(DownloadState::Paused { received, total, metered: false })
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_part_file_from_an_earlier_run_shows_as_paused() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("m.gguf.part");
        assert_eq!(leftover(&part, 1000), None, "nothing started");
        std::fs::write(&part, vec![0u8; 300]).unwrap();
        assert_eq!(leftover(&part, 1000), Some(DownloadState::Paused { received: 300, total: 1000, metered: false }));
        std::fs::write(&part, b"").unwrap();
        assert_eq!(leftover(&part, 1000), None, "an empty part is no progress");
    }
    use super::*;
    use std::sync::mpsc;

    fn progress(received: u64) -> Progress {
        Progress { received, total: 100, bytes_per_sec: 10, eta_secs: Some(1) }
    }

    #[test]
    fn runs_reports_and_finishes() {
        let d = ModelDownloads::default();
        let (tx, rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        d.start(
            |_cancel, report| {
                report(progress(50));
                Ok(PathBuf::from("C:/m.gguf"))
            },
            move |s| tx.send(s.clone()).unwrap(),
            move |p| done_tx.send(p).unwrap(),
        )
        .unwrap();
        assert_eq!(rx.recv().unwrap(), DownloadState::Running { progress: progress(50) });
        assert_eq!(rx.recv().unwrap(), DownloadState::Done { path: "C:/m.gguf".into() });
        assert_eq!(done_rx.recv().unwrap(), PathBuf::from("C:/m.gguf"));
    }

    #[test]
    fn a_second_start_is_refused_while_one_runs() {
        // Review Focus 3
        let d = ModelDownloads::default();
        let (go_tx, go_rx) = mpsc::channel::<()>();
        d.start(
            move |_, _| {
                go_rx.recv().unwrap();
                Ok(PathBuf::from("m"))
            },
            |_| {},
            |_| {},
        )
        .unwrap();
        assert_eq!(d.start(|_, _| Ok(PathBuf::from("n")), |_| {}, |_| {}), Err(AlreadyRunning));
        go_tx.send(()).unwrap();
        d.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn pause_stops_the_run_and_remembers_the_bytes() {
        let d = ModelDownloads::default();
        let (tx, rx) = mpsc::channel();
        d.start(
            |cancel, report| {
                report(progress(40));
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(DownloadError::Paused)
            },
            move |s| tx.send(s.clone()).unwrap(),
            |_| {},
        )
        .unwrap();
        assert!(matches!(rx.recv().unwrap(), DownloadState::Running { .. }));
        d.pause();
        assert_eq!(rx.recv().unwrap(), DownloadState::Paused { received: 40, total: 100, metered: false });
        assert_eq!(d.current(), Some(DownloadState::Paused { received: 40, total: 100, metered: false }));
        d.start(|_, _| Ok(PathBuf::from("m")), |_| {}, |_| {}).expect("a paused download can start again");
        d.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn failures_carry_a_kind_the_ui_can_explain() {
        let d = ModelDownloads::default();
        let (tx, rx) = mpsc::channel();
        d.start(|_, _| Err(DownloadError::InsufficientSpace { needed: 9, available: 3 }), move |s| tx.send(s.clone()).unwrap(), |_| {}).unwrap();
        assert_eq!(
            rx.recv().unwrap(),
            DownloadState::Failed {
                failure: Failure {
                    kind: "space",
                    needed: Some(9),
                    available: Some(3),
                    status: None,
                    detail: "not enough disk space: 9 bytes needed, 3 available".into()
                },
                received: 0,
                total: 0
            }
        );
        for (e, kind) in [
            (DownloadError::Network("x".into()), "network"),
            (DownloadError::HostNotAllowed("h".into()), "host"),
            (DownloadError::NotHttps, "https"),
            (DownloadError::ChecksumMismatch, "checksum"),
            (DownloadError::Io("disk".into()), "io"),
            (DownloadError::Http(503), "http"),
        ] {
            assert_eq!(Failure::from(&e).kind, kind);
        }
        assert_eq!(Failure::from(&DownloadError::Http(404)).status, Some(404));
    }

    #[test]
    fn shutdown_returns_quickly_even_if_the_run_hangs() {
        // Review Focus 1: Quit stays under 5 s (FR-SCH-003)
        let d = ModelDownloads::default();
        d.start(
            |_, _| {
                std::thread::sleep(Duration::from_secs(30));
                Ok(PathBuf::from("m"))
            },
            |_| {},
            |_| {},
        )
        .unwrap();
        let t = std::time::Instant::now();
        d.shutdown(Duration::from_millis(300));
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }
}
