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

/// The id `AlarmPlan.notificationId` (a task) and `ReminderReceiver` (a group) show a notification
/// under: Java's `String.hashCode`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn notification_id(name: &str) -> i32 {
    name.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}

/// Takes the notifications of `names` (`notification_id`) off the screen. `false` without a window:
/// they stay until there is one.
#[cfg(target_os = "android")]
pub fn withdraw(names: &[String]) -> bool {
    use tauri::Manager;
    let Some(window) = crate::session::ui().and_then(|app| app.get_webview_window("main")) else { return false };
    let ids: Vec<i32> = names.iter().map(|name| notification_id(name)).collect();
    window
        .with_webview(move |webview| {
            webview.jni_handle().exec(move |env, activity, _| {
                if let Err(e) = cancel(env, activity, &ids) {
                    let _ = env.exception_clear(); // left behind, it would end the next Java call
                    crate::applog::error(&format!("taking a notification away failed: {e}"));
                }
            });
        })
        .is_ok()
}

/// `NotificationManager.cancel` for each id; one that is not shown is left alone by Android.
#[cfg(target_os = "android")]
fn cancel(env: &mut jni::JNIEnv, context: &jni::objects::JObject, ids: &[i32]) -> jni::errors::Result<()> {
    let service = env.new_string("notification")?; // Context.NOTIFICATION_SERVICE
    let manager = env.call_method(context, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&service).into()])?.l()?;
    for id in ids {
        env.call_method(&manager, "cancel", "(I)V", &[(*id).into()])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::notification_id;

    #[test]
    fn notification_ids_are_the_ones_the_receivers_use() {
        // `"abc".hashCode()` and `"hello".hashCode()` as Java gives them; the rest worked out by its rule
        assert_eq!(notification_id(""), 0);
        assert_eq!(notification_id("abc"), 96_354);
        assert_eq!(notification_id("hello"), 99_162_322);
        assert_eq!(notification_id("pla-reminders-2026-10-06T09:00"), 790_646_106, "past 32 bits it wraps");
        let kotlin = include_str!("../gen/android/app/src/main/java/dev/ayberkcerit/pla/alarms/AlarmPlan.kt");
        assert!(kotlin.contains("fun notificationId(taskId: String): Int = taskId.hashCode()"));
        assert!(kotlin.contains("fun groupOf(at: String): String = \"pla-reminders-$at\""));
    }
}
