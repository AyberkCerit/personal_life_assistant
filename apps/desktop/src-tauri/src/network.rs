//! The phone's network for the model download (mobile M3 Task 3.2, MOB-MDL-003): a metered
//! network (cellular, a hotspot) needs the user's yes, and a download that finds itself on one
//! halfway pauses and asks again. A PC is treated as connected and unmetered.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::AppHandle;

use crate::errors::own_code;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NetworkStatus {
    pub connected: bool,
    pub metered: bool,
}

/// How often a running download asks Android again (each ask crosses into Kotlin).
const ASK_EVERY: Duration = Duration::from_secs(5);

#[cfg(target_os = "android")]
pub fn status(app: &AppHandle) -> NetworkStatus {
    use tauri::Manager;
    let unknown = NetworkStatus { connected: true, metered: false };
    let Some(service) = app.try_state::<pla_android_runtime::RuntimeService<tauri::Wry>>() else { return unknown };
    service.network_status().map(|n| NetworkStatus { connected: n.connected, metered: n.metered }).unwrap_or(unknown)
}

#[cfg(not(target_os = "android"))]
pub fn status(_app: &AppHandle) -> NetworkStatus {
    NetworkStatus { connected: true, metered: false }
}

/// For `Request::metered`: asks `read` at most every `ASK_EVERY`, the answer in between kept.
pub fn throttled(read: impl Fn() -> bool + Send, every: Duration) -> impl Fn() -> bool + Send {
    let last: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    move || {
        let mut last = last.lock().expect("network lock");
        match *last {
            Some((at, metered)) if at.elapsed() < every => metered,
            _ => {
                let metered = read();
                *last = Some((Instant::now(), metered));
                metered
            }
        }
    }
}

/// Whether a model download may start on `network` (MOB-MDL-003): `offline`, or `metered` without the
/// user's yes, says why not.
pub fn may_download(network: NetworkStatus, allowed: bool) -> Result<(), String> {
    if !network.connected {
        return Err(own_code("offline", "", ""));
    }
    if network.metered && !allowed {
        return Err(own_code("metered", "", ""));
    }
    Ok(())
}

/// The check a model download runs with: never once the user allowed a metered download.
pub fn metered_check(app: &AppHandle, allowed: bool) -> Box<dyn Fn() -> bool + Send> {
    if allowed || cfg!(not(target_os = "android")) {
        return Box::new(|| false);
    }
    let app = app.clone();
    Box::new(throttled(move || status(&app).metered, ASK_EVERY))
}

#[tauri::command]
pub fn network_status(app: AppHandle) -> NetworkStatus {
    status(&app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn a_metered_network_needs_a_yes_for_every_model() {
        let on = |connected, metered| NetworkStatus { connected, metered };
        assert!(may_download(on(true, false), false).is_ok());
        assert!(may_download(on(true, true), false).unwrap_err().starts_with("metered"));
        assert!(may_download(on(true, true), true).is_ok());
        assert!(may_download(on(false, false), true).unwrap_err().starts_with("offline"));
    }

    #[test]
    fn a_running_download_asks_android_only_now_and_then() {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let check = throttled(move || count.fetch_add(1, Ordering::SeqCst) > 0, Duration::from_millis(200));
        assert!(!check(), "the first answer");
        assert!(!check(), "kept between asks");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        std::thread::sleep(Duration::from_millis(250));
        assert!(check(), "asked again: now metered");
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }
}
