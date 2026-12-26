//! Text shared into PLA from another app, and the launcher shortcuts (MOB-CAP-001…003). The
//! Kotlin side keeps them until the page asks (`mobile_take_captures`); the page saves the open
//! note, then `share_capture` adds one line to today's note or to the inbox's shared note.

use chrono::Local;
use pla_core::capture::{append_capture, capture_line};
use pla_core::settings::{load_settings, CaptureTarget};
use tauri::{AppHandle, Emitter, State};

use crate::commands::{app_root, with_session, AppState};
use crate::errors::{own_code, ue};

pub use pla_android_storage::Capture;

/// The inbox note that collects shares when the settings say so.
pub fn inbox_note_name(lang: &str) -> &'static str {
    if lang == "tr" {
        "Paylaşılanlar"
    } else {
        "Shared"
    }
}

/// The shares and shortcuts that arrived since the page last asked, oldest first.
#[tauri::command]
pub fn mobile_take_captures(app: AppHandle) -> Result<Vec<Capture>, String> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let storage = app.try_state::<pla_android_storage::Storage<tauri::Wry>>().ok_or_else(|| own_code("storage_plugin", "", ""))?;
        storage.take_captures()
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(Vec::new())
    }
}

/// Brings the keyboard up for the text the page just put its cursor in. A web view does that by
/// itself only once its page has been touched, and the widget's plus opens PLA to a page nobody
/// has touched yet. Nothing to do on the desktop.
#[tauri::command]
pub fn mobile_show_keyboard(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let window = app.get_webview_window("main").ok_or_else(|| own_code("no_window", "", ""))?;
        window
            .with_webview(|webview| {
                webview.jni_handle().exec(|env, activity, view| {
                    if let Err(e) = show_keyboard(env, activity, view) {
                        let _ = env.exception_clear(); // left behind, it would end the next Java call
                        crate::applog::error(&format!("showing the keyboard failed: {e}"));
                    }
                });
            })
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

/// `InputMethodManager.showSoftInput` for the web view; Android ignores it when it is already up.
#[cfg(target_os = "android")]
fn show_keyboard(env: &mut jni::JNIEnv, context: &jni::objects::JObject, view: &jni::objects::JObject) -> jni::errors::Result<()> {
    let service = env.new_string("input_method")?; // Context.INPUT_METHOD_SERVICE
    let manager = env.call_method(context, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&service).into()])?.l()?;
    env.call_method(view, "requestFocus", "()Z", &[])?;
    env.call_method(&manager, "showSoftInput", "(Landroid/view/View;I)Z", &[view.into(), 0i32.into()])?;
    Ok(())
}

/// Adds `text` as one line (time, app, text) to today's note, made from the daily template when
/// missing, or to the inbox's shared note. Returns the note's path.
#[tauri::command]
pub fn share_capture(app: AppHandle, state: State<AppState>, text: String, source_app: Option<String>, lang: String) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err(own_code("empty_share", "", ""));
    }
    let target = load_settings(&app_root()?).map_err(ue)?.settings.capture_target;
    let now = Local::now().fixed_offset();
    let (rel, heading) = match target {
        CaptureTarget::Today => (crate::fileops_cmds::open_today(app.clone(), state.clone(), lang)?, String::new()),
        CaptureTarget::Inbox => {
            let name = inbox_note_name(&lang);
            let inbox = with_session(&state, |s| Ok(s.vault.config.folders.inbox.clone()))?;
            (format!("{}/{name}.md", inbox.trim_matches('/')), format!("# {name}\n\n"))
        }
    };
    let line = capture_line(&text, source_app.as_deref(), now);
    let created = with_session(&state, |s| {
        let path = pla_core::files::resolve(&s.vault, &rel).map_err(ue)?;
        let created = !path.exists();
        append_capture(&s.vault.root, &rel, &line, || heading, |t| state.self_writes.record_text(&rel, t)).map_err(ue)?;
        s.worker.send(crate::worker::Command::Enqueue(rel.clone()));
        Ok(created)
    })?;
    if created {
        let _ = app.emit("tree-changed", ());
    }
    Ok(rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inbox_note_is_named_in_the_interface_language() {
        assert_eq!(inbox_note_name("tr"), "Paylaşılanlar");
        assert_eq!(inbox_note_name("en"), "Shared");
    }
}
