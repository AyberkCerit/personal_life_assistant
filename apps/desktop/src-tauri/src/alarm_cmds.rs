//! The page's side of the phone's reminders (mobile plan Task 2.13, MOB-NTF-005, -006): whether
//! notifications and exact alarms are allowed, and the system screens that allow them. The alarms
//! themselves are set by the app's Kotlin receivers (`gen/android`, `alarms/`).

use tauri::AppHandle;

pub use pla_android_alarms::AlarmStatus;

#[cfg(target_os = "android")]
use crate::errors::own_code;

#[cfg(target_os = "android")]
fn alarms(app: &AppHandle) -> Result<tauri::State<'_, pla_android_alarms::Alarms<tauri::Wry>>, String> {
    use tauri::Manager;
    app.try_state::<pla_android_alarms::Alarms<tauri::Wry>>().ok_or_else(|| own_code("alarms_plugin", "", ""))
}

/// What the phone allows. The desktop shows its reminders itself: both always true there.
#[tauri::command]
pub fn alarm_status(app: AppHandle) -> Result<AlarmStatus, String> {
    #[cfg(target_os = "android")]
    return alarms(&app)?.status();
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(AlarmStatus { notifications: true, exact: true })
    }
}

/// MOB-NTF-005: asked when the first reminder is saved. Async: it waits on the user.
#[tauri::command(async)]
pub fn request_notification_permission(app: AppHandle) -> Result<AlarmStatus, String> {
    #[cfg(target_os = "android")]
    return alarms(&app)?.request_notifications();
    #[cfg(not(target_os = "android"))]
    alarm_status(app)
}

/// MOB-NTF-006: the system screen that allows exact alarms. Async: it waits on the user.
#[tauri::command(async)]
pub fn open_exact_alarm_settings(app: AppHandle) -> Result<AlarmStatus, String> {
    #[cfg(target_os = "android")]
    return alarms(&app)?.open_exact_settings();
    #[cfg(not(target_os = "android"))]
    alarm_status(app)
}

/// The reminders changed (the scheduler noticed): the phone sets its next alarm again. Without the
/// window there is no plugin; the receivers set the alarms after their own calls anyway.
#[cfg(target_os = "android")]
pub fn rearm() {
    let Some(app) = crate::session::ui() else { return };
    if let Err(e) = alarms(app).and_then(|a| a.rearm()) {
        crate::applog::error(&format!("setting the alarms again failed: {e}"));
    }
}
