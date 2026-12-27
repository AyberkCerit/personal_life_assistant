//! How reminders reach the user: a Windows or Linux desktop notification with Done / Snooze buttons
//! (FR-TSK-012) and, while the window is open, an in-app banner via events (decision 3, FR-TSK-015).
//! A phone's reminders are shown by its alarm receivers (`gen/android`, `alarms/`).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

use pla_core::reminders::DueReminder;
use tauri::{AppHandle, Emitter};

use crate::errors::{ue, UserError};
#[cfg(target_os = "linux")]
use crate::linux_notify::{desktop, Desktop, Toast};
use crate::platform::Notifier;
use crate::scheduler::SchedCommand;

// Toasts, their buttons and the reminder texts exist on a Windows or Linux desktop only.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub struct Strings {
    pub done: &'static str,
    pub snooze: &'static str,
    pub reminder: &'static str,
    pub missed_title: &'static str,
    pub missed_body: &'static str,
    pub problem_title: &'static str,
    pub backup_failed: &'static str,
    pub report_failed: &'static str,
    pub tray_title: &'static str,
    pub tray_body: &'static str,
    pub model_ready_title: &'static str,
    pub model_ready_body: &'static str,
    pub test_title: &'static str,
    pub test_body: &'static str,
    pub tray_open: &'static str,
    pub tray_new_note: &'static str,
    pub tray_pause: &'static str,
    pub pause_failed: &'static str,
    pub tray_autostart: &'static str,
    pub tray_settings: &'static str,
    pub tray_quick_metric: &'static str,
    pub tray_quit: &'static str,
    pub report_ready: &'static str,
    pub report_week: &'static str,
    /// The phone's foreground service (mobile M3 plan, Task 3.5): its channel, title, line, button.
    pub runtime_channel: &'static str,
    pub runtime_title: &'static str,
    /// The title while it carries a question instead of notes.
    pub runtime_answering: &'static str,
    /// `{n}` is the number of notes waiting.
    pub runtime_queued: &'static str,
    pub runtime_stop: &'static str,
    /// The phone's "Today" widget (mobile M6 Task 6.3); its failure text is in `res/values`, as it
    /// is shown when PLA cannot be asked.
    pub widget_title: &'static str,
    pub widget_empty: &'static str,
    pub widget_notes_only: &'static str,
    /// `{n}` is the number of open tasks that did not fit.
    pub widget_more: &'static str,
    /// A task's state, read by a screen reader (a done one says `done`).
    pub widget_todo: &'static str,
    pub widget_overdue: &'static str,
}

const TR: Strings = Strings {
    done: "Tamamlandı",
    snooze: "10 dk ertele",
    reminder: "Hatırlatıcı",
    missed_title: "Kaçırılan hatırlatıcılar",
    missed_body: "PLA kapalıyken zamanı gelen hatırlatıcılar var. Listeyi uygulamada görebilirsin.",
    problem_title: "PLA arka plan işi başarısız oldu",
    backup_failed: "Günlük yedek iki kez alınamadı; yarın yeniden denenecek. Ayrıntılar Ayarlar > Zamanlayıcı'da.",
    report_failed: "Haftalık rapor iki kez yazılamadı; yarın yeniden denenecek.",
    tray_title: "PLA çalışmaya devam ediyor",
    tray_body: "Pencere kapandı ama hatırlatıcılar çalışıyor. Tamamen kapatmak için tepsi simgesinden Çık'ı seç.",
    model_ready_title: "PLA: model hazır",
    model_ready_body: "Yapay zekâ özellikleri açıldı; bekleyen notlar işleniyor.",
    test_title: "PLA deneme bildirimi",
    test_body: "Bu bildirimi görüyorsan hatırlatıcılar da görünecek.",
    tray_open: "Aç",
    tray_new_note: "Yeni not",
    tray_pause: "Arka plan YZ'yi duraklat",
    pause_failed: "Bu seçim kaydedilemedi, bu yüzden değişmedi. Ayarlar > Yapay zekâ'dan yeniden dene.",
    tray_autostart: if cfg!(windows) { "Windows ile başlat" } else { "Oturum açılınca başlat" },
    tray_settings: "Ayarlar",
    tray_quick_metric: "Hızlı ölçüm",
    tray_quit: "Çık",
    report_ready: "Haftalık raporun hazır",
    report_week: "Hafta",
    runtime_channel: "Not işleme",
    runtime_title: "PLA notları işliyor",
    runtime_answering: "PLA cevap hazırlıyor",
    runtime_queued: "Sırada {n} not",
    runtime_stop: "Durdur",
    widget_title: "Bugün",
    widget_empty: "Bugün için görev yok.",
    widget_notes_only: "Bu cihazda yalnız notlar açık.",
    widget_more: "+{n} daha",
    widget_todo: "Yapılacak",
    widget_overdue: "Gecikmiş",
};

const EN: Strings = Strings {
    done: "Done",
    snooze: "Snooze 10 min",
    reminder: "Reminder",
    missed_title: "Missed reminders",
    missed_body: "Some reminders came due while PLA was closed. See the list in the app.",
    problem_title: "A PLA background job failed",
    backup_failed: "The daily backup failed twice; it will be tried again tomorrow. Details in Settings > Scheduler.",
    report_failed: "The weekly report could not be written twice; it will be tried again tomorrow.",
    tray_title: "PLA keeps running",
    tray_body: "The window is closed but reminders still work. To quit, choose Quit from the tray icon.",
    model_ready_title: "PLA: model ready",
    model_ready_body: "AI features are on; waiting notes are being processed.",
    test_title: "PLA test notification",
    test_body: "If you can see this, reminders will show up too.",
    tray_open: "Open",
    tray_new_note: "New note",
    tray_pause: "Pause background AI",
    pause_failed: "This choice could not be saved, so nothing changed. Try again in Settings > AI.",
    tray_autostart: if cfg!(windows) { "Start with Windows" } else { "Start when I sign in" },
    tray_settings: "Settings",
    tray_quick_metric: "Quick measurement",
    tray_quit: "Quit",
    report_ready: "Your weekly report is ready",
    report_week: "Week",
    runtime_channel: "Note processing",
    runtime_title: "PLA is reading your notes",
    runtime_answering: "PLA is preparing an answer",
    runtime_queued: "{n} notes waiting",
    runtime_stop: "Stop",
    widget_title: "Today",
    widget_empty: "No tasks for today.",
    widget_notes_only: "Notes only on this device.",
    widget_more: "+{n} more",
    widget_todo: "To do",
    widget_overdue: "Overdue",
};

/// The language chosen in PLA: 0 = follow the system, 1 = Turkish, 2 = English (FR-SET-003/012).
static UI_LANG: AtomicU8 = AtomicU8::new(0);

/// Called at startup and whenever the language setting changes.
pub fn set_ui_language(lang: Option<&str>) {
    UI_LANG.store(
        match lang {
            Some("tr") => 1,
            Some("en") => 2,
            _ => 0,
        },
        Ordering::SeqCst,
    );
}

/// The saved language wins; without one, Turkish when the system is Turkish, otherwise English.
fn lang_code(saved: u8, os_turkish: bool) -> &'static str {
    match saved {
        1 => "tr",
        2 => "en",
        _ if os_turkish => "tr",
        _ => "en",
    }
}

fn pick(saved: u8, os_turkish: bool) -> &'static Strings {
    if lang_code(saved, os_turkish) == "tr" {
        &TR
    } else {
        &EN
    }
}

fn os_turkish() -> bool {
    #[cfg(windows)]
    {
        // SAFETY: no arguments, returns a LANGID.
        let lang = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        lang & 0x3ff == 0x1f
    }
    #[cfg(target_os = "linux")]
    {
        turkish_locale(["LC_ALL", "LC_MESSAGES", "LANG"].map(|name| std::env::var(name).ok()))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

/// Whether messages are in Turkish: the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set says so.
#[cfg(target_os = "linux")]
fn turkish_locale(values: [Option<String>; 3]) -> bool {
    values.into_iter().flatten().find(|v| !v.is_empty()).is_some_and(|v| v.starts_with("tr"))
}

/// FR-SCH-015: a background job failed twice today. The toast says so in PLA's language (no page is
/// needed); the window hears `<job>||<reason>` and says it itself, the reason only for copying.
pub fn job_failed(app: &AppHandle, job: &str, reason: &str) {
    let s = strings();
    show_info(s.problem_title, if job == "backup" { s.backup_failed } else { s.report_failed });
    let _ = app.emit("background-problem", format!("{job}||{reason}"));
}

/// The tray's pause could not be saved. An open window says why; without one the toast tells.
#[cfg(desktop)]
pub fn pause_failed(app: &AppHandle, reason: &str) {
    let s = strings();
    show_info(s.tray_pause, s.pause_failed);
    let _ = app.emit("background-problem", reason);
}

pub fn strings() -> &'static Strings {
    pick(UI_LANG.load(Ordering::SeqCst), os_turkish())
}

/// The interface language for the texts PLA writes itself (reports, summaries).
pub fn ui_language() -> pla_core::lang::Lang {
    pla_core::lang::Lang::from_code(ui_lang())
}

/// The language PLA speaks, `tr` or `en`, as `strings` picks it (the assistant's fallback).
pub fn ui_lang() -> &'static str {
    // not by comparing `strings()` with `&TR`: references to a const need not share an address
    lang_code(UI_LANG.load(Ordering::SeqCst), os_turkish())
}

/// `tauri.conf.json > identifier`, which the installer writes on the Start menu shortcut as its
/// AppUserModelID: Windows shows a release build's notifications under that name (build.rs).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const IDENTIFIER: &str = env!("PLA_IDENTIFIER");

#[cfg(windows)]
pub(crate) fn app_id() -> &'static str {
    // Decision 8: an unpackaged dev build has no registered app id.
    if cfg!(debug_assertions) {
        tauri_winrt_notification::Toast::POWERSHELL_APP_ID
    } else {
        IDENTIFIER
    }
}

/// Shows a notification without waiting for it; a failure goes to the log.
pub fn show_info(title: &str, body: &str) {
    #[cfg(windows)]
    if let Err(e) = deliver_info(title, body) {
        crate::applog::error(&format!("notification failed: {e}"));
    }
    #[cfg(target_os = "linux")]
    desktop().show(info(title, body));
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (title, body);
    }
}

/// As `show_info`, and says why when nothing was shown.
pub fn deliver_info(title: &str, body: &str) -> Result<(), String> {
    #[cfg(windows)]
    let shown = tauri_winrt_notification::Toast::new(app_id()).title(title).text1(body).show();
    #[cfg(target_os = "linux")]
    let shown = desktop().deliver(info(title, body));
    #[cfg(not(any(windows, target_os = "linux")))]
    let shown: Result<(), &str> = {
        let _ = (title, body);
        Err("no notifications on this system")
    };
    shown.map_err(|e| ue(UserError::new("not_delivered", "").because(e)))
}

#[cfg(target_os = "linux")]
fn info(title: &str, body: &str) -> Toast {
    Toast { title: title.to_owned(), body: body.to_owned(), ..Toast::default() }
}

/// FR-SCH-007: "Your weekly report is ready"; a click shows PLA with the report open.
pub fn report_ready(app: &AppHandle, vault: &std::path::Path, week: pla_core::report::Week, rel: &str) {
    let s = strings();
    let body = format!("{} {} · {}", s.report_week, week.number, pla_core::report::span(week, ui_language()));
    // the vault goes with it: another may be open by the time of the click (final review M6)
    let (app, payload) = (app.clone(), serde_json::json!({ "path": rel, "vault": vault.to_string_lossy() }));
    #[cfg(windows)]
    {
        let shown = tauri_winrt_notification::Toast::new(app_id())
            .title(s.report_ready)
            .text1(&body)
            .on_activated(move |_| {
                crate::tray::to_ui(&app, "open-note", payload.clone());
                Ok(())
            })
            .show();
        if let Err(e) = shown {
            crate::applog::error(&format!("notification failed: {e}"));
        }
    }
    #[cfg(target_os = "linux")]
    desktop().show(Toast {
        actions: vec![("default", s.tray_open)],
        on_action: Some(Box::new(move |_| crate::tray::to_ui(&app, "open-note", payload.clone()))),
        ..info(s.report_ready, &body)
    });
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (app, payload, body);
    }
}

/// Needs no window: a background component may have opened the session (mobile spec §5.2).
pub struct AppNotifier {
    // read by the notifications' buttons, which a phone's receivers handle themselves
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    commands: Mutex<Sender<SchedCommand>>,
    #[cfg(target_os = "linux")]
    desktop: &'static Desktop,
}

impl AppNotifier {
    pub fn new(commands: Sender<SchedCommand>) -> Self {
        Self {
            commands: Mutex::new(commands),
            #[cfg(target_os = "linux")]
            desktop: desktop(),
        }
    }
}

impl Notifier for AppNotifier {
    /// FR-SCH-007: the worker (it has the model and the vault) writes the week's report.
    fn weekly_report(&self, week: pla_core::report::Week) -> bool {
        let guard = crate::session::shared().lock().expect("session lock");
        let Some(session) = guard.as_ref() else { return false };
        session.worker.send(crate::worker::Command::WeeklyReport { week, cache_path: session.cache_path.clone(), lang: ui_lang().to_owned() });
        true
    }

    /// FR-MEM-006: the worker (it has the model) summarises the days that need it, then reads
    /// the changed notes into the memory's State file (memory plan Task 10).
    fn maintenance(&self) -> bool {
        let guard = crate::session::shared().lock().expect("session lock");
        let Some(session) = guard.as_ref() else { return false };
        session.worker.send(crate::worker::Command::Summarize { only: None, cache_path: session.cache_path.clone() });
        session.worker.send(crate::worker::Command::Infer { cache_path: session.cache_path.clone() });
        true
    }

    fn reminder(&self, reminder: &DueReminder) {
        crate::session::emit("reminder-due", reminder);
        #[cfg(windows)]
        {
            let s = strings();
            let tx = self.commands.lock().expect("commands lock").clone();
            let time = reminder.notify_at.get(11..16).unwrap_or_default().to_owned();
            let shown = tauri_winrt_notification::Toast::new(app_id())
                .scenario(tauri_winrt_notification::Scenario::Reminder) // stays until answered
                .title(&reminder.title)
                .text1(&format!("{} · {time}", s.reminder))
                .add_button(s.done, &format!("done:{}", reminder.task_id))
                .add_button(s.snooze, &format!("snooze:{}", reminder.task_id))
                .on_activated(move |action| {
                    match action.as_deref().and_then(|a| a.split_once(':')) {
                        Some(("done", id)) => {
                            let _ = tx.send(SchedCommand::Done(id.to_owned()));
                        }
                        Some(("snooze", id)) => {
                            let _ = tx.send(SchedCommand::Snooze(id.to_owned()));
                        }
                        _ => {}
                    }
                    Ok(())
                })
                .show();
            if let Err(e) = shown {
                crate::applog::error(&format!("notification failed: {e}"));
            }
        }
        #[cfg(target_os = "linux")]
        {
            let s = strings();
            let (tx, id) = (self.commands.lock().expect("commands lock").clone(), reminder.task_id.clone());
            let time = reminder.notify_at.get(11..16).unwrap_or_default();
            self.desktop.show(Toast {
                actions: vec![("default", s.tray_open), ("done", s.done), ("snooze", s.snooze)],
                stays: true,
                name: Some(reminder.task_id.clone()),
                on_action: Some(Box::new(move |action| match action {
                    "done" => drop(tx.send(SchedCommand::Done(id.clone()))),
                    "snooze" => drop(tx.send(SchedCommand::Snooze(id.clone()))),
                    _ => {
                        if let Some(app) = crate::session::ui() {
                            crate::tray::show_main(app);
                        }
                    }
                })),
                ..info(&reminder.title, &format!("{} · {time}", s.reminder))
            });
        }
    }

    fn missed(&self, reminders: &[DueReminder]) {
        crate::session::emit("missed-reminders", reminders);
        let s = strings();
        show_info(&format!("{} ({})", s.missed_title, reminders.len()), s.missed_body);
    }

    /// The scheduler's only job that can fail is the daily backup.
    fn problem(&self, message: &str) {
        match crate::session::ui() {
            Some(app) => job_failed(app, "backup", message),
            None => crate::applog::error(&format!("backup: {message}")),
        }
    }

    fn tasks_changed(&self) {
        crate::session::emit("tasks-changed", ());
    }

    fn backup_changed(&self) {
        crate::session::emit("backup-changed", ());
    }

    /// Android: the phone's alarm follows the reminders (mobile plan Task 2.13).
    fn alarms_changed(&self, _alarms: &[crate::headless::Alarm]) {
        #[cfg(target_os = "android")]
        crate::alarm_cmds::rearm();
    }

    /// Android: a reminder answered in PLA leaves the screen (user test finding O13).
    #[cfg(target_os = "android")]
    fn withdraw(&self, names: &[String]) -> bool {
        crate::alarm_cmds::withdraw(names)
    }

    /// Linux: the same, for one completed on the phone; its buttons would act on an old state.
    #[cfg(target_os = "linux")]
    fn withdraw(&self, names: &[String]) -> bool {
        self.desktop.withdraw(names.to_vec());
        true
    }
}

/// Tells the user the model is ready when they cannot see the window (model-manager spec § 5).
pub fn model_ready(app: &AppHandle) {
    use tauri::Manager;
    let hidden = app.get_webview_window("main").is_none_or(|w| !w.is_visible().unwrap_or(false));
    if hidden {
        let s = strings();
        show_info(s.model_ready_title, s.model_ready_body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_saved_language_wins_over_windows() {
        // FR-SET-012: tray and notifications follow the language chosen in PLA
        assert_eq!(pick(1, false).done, "Tamamlandı");
        assert_eq!(pick(2, true).done, "Done");
        assert_eq!(pick(0, true).done, "Tamamlandı");
        assert_eq!(pick(0, false).done, "Done");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_locale_of_a_linux_desktop_is_the_default_language() {
        let set = |values: [&str; 3]| turkish_locale(values.map(|v| (v != "-").then(|| v.to_owned())));
        assert!(set(["-", "-", "tr_TR.UTF-8"]));
        assert!(set(["", "tr_TR.UTF-8", "en_US.UTF-8"]), "an empty one counts as not set");
        assert!(!set(["C.UTF-8", "tr_TR.UTF-8", "tr_TR.UTF-8"]), "LC_ALL wins");
        assert!(!set(["-", "-", "-"]));
    }

    #[test]
    fn the_tray_names_windows_on_windows_only() {
        for s in [&TR, &EN] {
            assert_eq!(s.tray_autostart.contains("Windows"), cfg!(windows), "{}", s.tray_autostart);
        }
    }

    #[test]
    fn the_language_code_follows_the_same_choice_as_the_strings() {
        // architecture review M4: decided from the setting, never by comparing addresses of consts
        assert_eq!(lang_code(1, false), "tr");
        assert_eq!(lang_code(2, true), "en");
        assert_eq!(lang_code(0, true), "tr");
        assert_eq!(lang_code(0, false), "en");
        for (saved, os) in [(1, false), (2, true), (0, true), (0, false)] {
            assert_eq!(pick(saved, os).done == TR.done, lang_code(saved, os) == "tr");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_linux_reminder_stays_until_it_is_answered_and_the_answer_reaches_the_scheduler() {
        // user test finding B-01: nothing was shown while the window was closed
        use crate::linux_notify::tests::{press, service, PrivateBus, SOON};
        use std::time::Duration;
        let Some(bus) = PrivateBus::start() else { return };
        let (service, shown) = service(&bus, Duration::ZERO);
        let (tx, commands) = std::sync::mpsc::channel();
        let desktop = Box::leak(Box::new(Desktop::start(Some(bus.address.clone()), SOON)));
        let notifier = AppNotifier { commands: Mutex::new(tx), desktop };
        for id in ["t1", "t2"] {
            notifier.reminder(&DueReminder { task_id: id.into(), title: format!("Fatura {id}"), notify_at: "2026-12-23T15:00".into() });
        }
        let (first, second) = (shown.recv_timeout(SOON).unwrap(), shown.recv_timeout(SOON).unwrap());
        assert_eq!(first.title, "Fatura t1");
        assert!(first.body.ends_with("15:00"), "{}", first.body);
        let s = strings();
        assert_eq!(first.actions, ["default", s.tray_open, "done", s.done, "snooze", s.snooze]);
        assert_eq!((first.urgency, first.expires), (Some(2), 0), "critical, never gone by itself");
        press(&service, second.id, "done");
        assert_eq!(commands.recv_timeout(SOON).unwrap(), SchedCommand::Done("t2".into()));
        press(&service, first.id, "default"); // a click only shows PLA
        press(&service, first.id, "snooze");
        assert_eq!(commands.recv_timeout(SOON).unwrap(), SchedCommand::Snooze("t1".into()));
    }
}
