//! The tray icon (FR-SCH-001/002, FR-SET-016): PLA keeps running with the window closed.
//! The tray, its menu and sign-in start are desktop only; on a phone the window queue and
//! `show_main` remain, and the rest does nothing (Android plan Task 1.3).

use std::sync::Mutex;

#[cfg(desktop)]
use crate::errors::ue;
#[cfg(desktop)]
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
#[cfg(desktop)]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
#[cfg(desktop)]
use tauri::Wry;
use tauri::{AppHandle, Emitter, Manager};
#[cfg(desktop)]
use tauri_plugin_autostart::ManagerExt;

/// The check items of the current menu, so a change made in the window also updates the tray
/// (final review I4); replaced when the menu is rebuilt in another language.
#[cfg(desktop)]
#[derive(Default)]
struct TrayItems(Mutex<Option<(CheckMenuItem<Wry>, CheckMenuItem<Wry>)>>);

pub fn set_pause_checked(app: &AppHandle, paused: bool) {
    #[cfg(mobile)]
    let _ = (app, paused);
    #[cfg(desktop)]
    if let Some((pause, _)) = app.try_state::<TrayItems>().and_then(|items| items.0.lock().expect("tray lock").clone()) {
        let _ = pause.set_checked(paused);
    }
}

#[cfg(desktop)]
pub fn set_autostart_checked(app: &AppHandle, on: bool) {
    if let Some((_, autostart)) = app.try_state::<TrayItems>().and_then(|items| items.0.lock().expect("tray lock").clone()) {
        let _ = autostart.set_checked(on);
    }
}

/// The simplified logo (no dot, thicker P): sharp at the tray's 16 px (design spec § 8).
#[cfg(desktop)]
fn tray_icon() -> tauri::image::Image<'static> {
    tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png")).expect("bundled tray icon")
}

/// What the window is asked to do while its page is not listening yet (being made, or loading
/// after a reopen): it hears it once the page asks (`take_ui_events`), as an event emitted before
/// then would be lost. The flag says the page listens; both live under one lock, so nothing falls
/// between the page asking and the next request.
#[derive(Default)]
pub struct UiQueue(Mutex<(Vec<(String, serde_json::Value)>, bool)>);

impl UiQueue {
    /// Queues `event` unless the page listens; returns it back when it does (to emit at once).
    #[cfg_attr(mobile, allow(dead_code))] // only `to_ui` asks; phone notifications reach it in M2
    pub fn offer(&self, event: &str, payload: serde_json::Value) -> Option<(String, serde_json::Value)> {
        let mut q = self.0.lock().expect("ui queue lock");
        if q.1 {
            return Some((event.to_owned(), payload));
        }
        q.0.push((event.to_owned(), payload));
        None
    }

    /// The page listens now: what waited for it.
    pub fn take(&self) -> Vec<(String, serde_json::Value)> {
        let mut q = self.0.lock().expect("ui queue lock");
        q.1 = true;
        std::mem::take(&mut q.0)
    }

    /// The page is gone or being made again: queue until it asks.
    pub fn not_listening(&self) {
        self.0.lock().expect("ui queue lock").1 = false;
    }
}

/// The title bar, in logical pixels (about 32 on Windows and on Linux desktops): the sizes a window is
/// made with are those of its inside, and the bar comes on top of them.
#[cfg(desktop)]
const TITLE_BAR: f64 = 32.0;
/// No screen is this low; below it the numbers are wrong, and the window must still be one.
#[cfg(desktop)]
const LEAST_HEIGHT: f64 = 200.0;

/// The config's window sizes are a wish: at 200% scaling the 1024×600 minimum is 2048×1200 pixels
/// and does not fit a 1920×1080 screen (IR-UI-009). With its title bar the window may not exceed the
/// work area `(w, h)`, in logical pixels.
#[cfg(desktop)]
fn fit_window(window: &mut tauri::utils::config::WindowConfig, (w, h): (f64, f64)) {
    let h = (h - TITLE_BAR).max(LEAST_HEIGHT);
    window.width = window.width.min(w);
    window.height = window.height.min(h);
    window.min_width = window.min_width.map(|min| min.min(w));
    window.min_height = window.min_height.map(|min| min.min(h));
}

/// The work area of the screen the window opens on (the screen less the taskbar), logical.
#[cfg(desktop)]
fn work_area(app: &AppHandle) -> Option<(f64, f64)> {
    let monitor = app.primary_monitor().ok().flatten().or_else(|| app.available_monitors().ok()?.into_iter().next())?;
    let size = monitor.work_area().size.to_logical::<f64>(monitor.scale_factor());
    (size.width > 0.0 && size.height > 0.0).then_some((size.width, size.height))
}

/// The main window, made again when it is gone: in the tray PLA keeps no WebView at all (NFR-PERF-006,
/// M6 performance decision a). Returns whether it was there already.
pub fn show_main(app: &AppHandle) -> bool {
    let existed = app.get_webview_window("main").is_some();
    if !existed {
        if let Some(queue) = app.try_state::<UiQueue>() {
            queue.not_listening();
        }
    }
    let window = match app.get_webview_window("main") {
        Some(w) => Some(w),
        None => app.config().app.windows.first().and_then(|cfg| {
            #[cfg_attr(mobile, allow(unused_mut))]
            let mut cfg = cfg.clone();
            #[cfg(desktop)]
            if let Some(area) = work_area(app) {
                fit_window(&mut cfg, area);
            }
            tauri::WebviewWindowBuilder::from_config(app, &cfg).ok()?.build().ok()
        }),
    };
    if let Some(window) = window {
        let _ = window.show();
        #[cfg(desktop)]
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    existed
}

/// Shows the window and tells it `event`: at once when its page listens, once it is up otherwise.
#[cfg_attr(mobile, allow(dead_code))] // the tray and Windows notifications call it; phone notifications in M2
pub fn to_ui(app: &AppHandle, event: &str, payload: serde_json::Value) {
    show_main(app);
    let ready = match app.try_state::<UiQueue>() {
        Some(queue) => queue.offer(event, payload),
        None => Some((event.to_owned(), payload)),
    };
    if let Some((event, payload)) = ready {
        let _ = app.emit(&event, payload);
    }
}

/// How long Quit waits for an open window to save its note and answer with `quit_app`.
#[cfg(desktop)]
const QUIT_GRACE: std::time::Duration = std::time::Duration::from_secs(4);

/// Quit from the tray. An open window holds the note being written, which saves 2 s after the last
/// key: it is asked to save first and answers with `quit_app` (code review 2026-11-14). A window
/// that does not answer in time (still loading, or stuck) is not waited for any longer.
#[cfg(desktop)]
fn quit(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        app.exit(0);
        return;
    };
    let _ = window.emit("quit-requested", ());
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_GRACE);
        app.exit(0);
    });
}

/// Whether PLA starts at sign-in (FR-SET-016); never on a phone.
pub fn autostart_on(app: &AppHandle) -> bool {
    #[cfg(desktop)]
    return app.autolaunch().is_enabled().unwrap_or(false);
    #[cfg(mobile)]
    {
        let _ = app;
        false
    }
}

/// A phone has no start at sign-in: the setting is refused.
#[cfg(mobile)]
pub fn apply_autostart(_app: &AppHandle, _on: bool) -> Result<(), String> {
    Err(crate::errors::own_code("invalid_setting", "autostart", ""))
}

/// FR-SET-016: one path for the tray item and the settings screen, so both agree.
#[cfg(desktop)]
pub fn apply_autostart(app: &AppHandle, on: bool) -> Result<(), String> {
    let manager = app.autolaunch();
    if on { manager.enable() } else { manager.disable() }.map_err(ue)?;
    set_autostart_checked(app, on);
    let _ = app.emit("autostart-changed", on);
    Ok(())
}

/// The menu in the current UI language, with the checks as they are now.
#[cfg(desktop)]
fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let s = crate::notify::strings();
    let paused = app.state::<crate::commands::AppState>().paused.load(std::sync::atomic::Ordering::SeqCst);
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let open = MenuItem::with_id(app, "open", s.tray_open, true, None::<&str>)?;
    let new_note = MenuItem::with_id(app, "new_note", s.tray_new_note, true, None::<&str>)?;
    let quick_metric = MenuItem::with_id(app, "quick_metric", s.tray_quick_metric, true, None::<&str>)?;
    let pause = CheckMenuItem::with_id(app, "pause", s.tray_pause, true, paused, None::<&str>)?;
    let autostart = CheckMenuItem::with_id(app, "autostart", s.tray_autostart, true, autostart_on, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", s.tray_settings, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", s.tray_quit, true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &new_note, &quick_metric, &separator, &pause, &autostart, &settings, &separator, &quit])?;
    *app.state::<TrayItems>().0.lock().expect("tray lock") = Some((pause, autostart));
    Ok(menu)
}

/// Rebuilds the menu after a language change (FR-SET-012).
pub fn refresh(app: &AppHandle) {
    #[cfg(mobile)]
    let _ = app;
    #[cfg(desktop)]
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("pla"), menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

#[cfg(desktop)]
fn checked(app: &AppHandle, pick: impl Fn(&(CheckMenuItem<Wry>, CheckMenuItem<Wry>)) -> &CheckMenuItem<Wry>) -> bool {
    let items = app.state::<TrayItems>().0.lock().expect("tray lock").clone();
    items.as_ref().is_some_and(|i| pick(i).is_checked().unwrap_or(false))
}

/// On a phone only the window queue is set up: there is no tray.
#[cfg(mobile)]
pub fn build(app: &AppHandle) -> tauri::Result<()> {
    app.manage(UiQueue::default());
    Ok(())
}

#[cfg(desktop)]
pub fn build(app: &AppHandle) -> tauri::Result<()> {
    app.manage(TrayItems::default());
    app.manage(UiQueue::default());
    let menu = menu(app)?;
    TrayIconBuilder::with_id("pla")
        .icon(tray_icon())
        .tooltip("PLA")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "open" => {
                show_main(app);
            }
            "new_note" => to_ui(app, "new-note", serde_json::Value::Null),
            "quick_metric" => to_ui(app, "open-quick-metric", serde_json::Value::Null),
            "settings" => to_ui(app, "open-settings", serde_json::Value::Null),
            "pause" => {
                let on = checked(app, |i| &i.0);
                if let Err(e) = crate::commands::user_pause(app, on) {
                    set_pause_checked(app, !on); // the check shows what goes on, now and after a restart
                    crate::notify::pause_failed(app, &e);
                }
            }
            "autostart" => {
                let on = checked(app, |i| &i.1);
                if apply_autostart(app, on).is_err() {
                    set_autostart_checked(app, !on); // the check shows what Windows really has
                }
            }
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                let _ = show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_window_is_never_larger_than_the_work_area() {
        // User test finding B-17 (IR-UI-009): at 200% the 1024×600 minimum is 2048×1200 pixels
        let wish =
            || tauri::utils::config::WindowConfig { width: 1280.0, height: 720.0, min_width: Some(1024.0), min_height: Some(600.0), ..Default::default() };
        let sizes = |area| {
            let mut c = wish();
            super::fit_window(&mut c, area);
            (c.width, c.height, c.min_width.unwrap(), c.min_height.unwrap())
        };
        // 1920×1080 with a 48 px taskbar at 200%: 960×516 logical, 32 of it for the title bar
        assert_eq!(sizes((960.0, 516.0)), (960.0, 484.0, 960.0, 484.0));
        // at 150%: only the start size and nothing of the minimum's width gives way
        assert_eq!(sizes((1280.0, 688.0)), (1280.0, 656.0, 1024.0, 600.0));
        // a large screen keeps the config's numbers
        assert_eq!(sizes((2560.0, 1392.0)), (1280.0, 720.0, 1024.0, 600.0));
        // a height no screen reports still leaves a window
        assert_eq!(sizes((960.0, 10.0)).1, super::LEAST_HEIGHT);
    }

    use super::UiQueue;
    use serde_json::json;

    #[test]
    fn a_request_waits_until_the_page_listens() {
        // M6 final review: a click right after a reopen reached a page still loading and was lost
        let q = UiQueue::default();
        assert!(q.offer("open-note", json!(1)).is_none(), "no page yet");
        assert_eq!(q.take(), vec![("open-note".to_owned(), json!(1))]);
        assert_eq!(q.offer("new-note", json!(2)), Some(("new-note".to_owned(), json!(2))), "the page listens");
        assert!(q.take().is_empty());
        q.not_listening(); // to the tray, or made again
        assert!(q.offer("open-settings", json!(3)).is_none());
        assert_eq!(q.take().len(), 1);
    }
}
