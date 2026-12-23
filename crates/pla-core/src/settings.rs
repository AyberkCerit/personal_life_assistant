//! Application-level settings in `%APPDATA%/PLA/settings.json` (FR-SET-015, -018).
//! Vault-level settings stay in `<vault>/.pla/config` (vault.rs).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs_atomic::write_atomic;

const FILE: &str = "settings.json";
const BROKEN: &str = "settings.broken.json";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Follow the Windows light/dark mode.
    #[default]
    System,
    Dark,
    Light,
}

/// Where text shared from another app goes on the phone (MOB-CAP-001…003).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureTarget {
    /// Today's daily note, made from the daily template when it is missing.
    #[default]
    Today,
    /// One note in the inbox folder that collects every share.
    Inbox,
}

/// How the assistant speaks to the user in Turkish: "sen" or "siz".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Formality {
    #[default]
    Informal,
    Formal,
}

/// The longest assistant name or form of address, in characters.
pub const PERSONA_MAX_CHARS: usize = 40;

/// The assistant's own name and how it addresses the user. The app itself stays PLA.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Persona {
    /// Empty = "PLA".
    pub name: String,
    /// Empty = no particular form of address.
    pub address: String,
    pub formality: Formality,
}

impl Persona {
    /// One line of at most `PERSONA_MAX_CHARS`: these go into the model's instructions, where a
    /// line break would start a rule of its own.
    pub fn clean(text: &str) -> String {
        let one_line = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        one_line.chars().take(PERSONA_MAX_CHARS).collect::<String>().trim_end().to_owned()
    }

    /// The name the assistant answers to.
    pub fn name(&self) -> &str {
        if self.name.is_empty() {
            "PLA"
        } else {
            &self.name
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub vault_path: Option<PathBuf>,
    /// `None` = follow the OS locale (FR-SET-003).
    pub language: Option<String>,
    pub theme: Theme,
    pub llama_server: Option<PathBuf>,
    pub model_path: Option<PathBuf>,
    /// The catalogue id of the installed model; `None` for a file the user chose (FR-MDL-008).
    pub model_id: Option<String>,
    /// The "PLA keeps running in the tray" hint was shown once (FR-SCH-001).
    pub tray_hint_shown: bool,
    /// The first-run wizard was finished (FR-SET-001); older files load as `false`.
    pub setup_complete: bool,
    /// FR-SCH-016: when the weekly report is written; older files load the default (Sunday 20:00).
    pub weekly_report: crate::report::WeeklySchedule,
    /// The assistant's name and how it addresses the user; older files load the default.
    pub persona: Persona,
    /// Where shared text goes (phone); older files load the default, today's note.
    pub capture_target: CaptureTarget,
    /// MOB-VLT-006: another PLA device uses this vault and the user chose "notes only" here: no
    /// extraction (and, from M2b, no reminders) on this device until sync (M5).
    pub notes_only: bool,
    /// The user answered the other-device warning ("notes only" or "continue anyway"): it is not
    /// shown again; the choice stays in the settings.
    pub other_device_answered: bool,
    /// MOB-BG-005 (phone): the model runs only while charging; older files load `false`.
    pub model_only_while_charging: bool,
    /// MOB-MDL-009 (class B phone): the user chose "try anyway": extraction only while charging,
    /// no assistant; older files load `false`.
    pub ai_try_anyway: bool,
    /// FR-SCH-014: the user paused background AI, also after a restart; older files load `false`.
    /// Not `notes_only`, which is about another device.
    pub ai_paused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSettings {
    pub settings: AppSettings,
    pub first_run: bool,
    pub recovered_from_broken: bool,
}

pub fn load_settings(app_root: &Path) -> std::io::Result<LoadedSettings> {
    let path = app_root.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LoadedSettings { settings: AppSettings::default(), first_run: true, recovered_from_broken: false });
        }
        Err(e) => return Err(e),
    };
    match serde_json::from_str(&text) {
        Ok(settings) => Ok(LoadedSettings { settings, first_run: false, recovered_from_broken: false }),
        Err(_) => {
            std::fs::rename(&path, app_root.join(BROKEN))?;
            recovered_roots().lock().expect("recovered lock").push(app_root.to_path_buf());
            Ok(LoadedSettings { settings: AppSettings::default(), first_run: false, recovered_from_broken: true })
        }
    }
}

fn recovered_roots() -> &'static std::sync::Mutex<Vec<std::path::PathBuf>> {
    static ROOTS: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
    &ROOTS
}

/// Whether a load in this run set this folder's settings aside (FR-SET-018), told once: the first
/// page that asks says it. Many commands read the settings, and the one that found the file broken
/// may not be the one the page asks.
pub fn take_recovered(app_root: &Path) -> bool {
    let mut roots = recovered_roots().lock().expect("recovered lock");
    let before = roots.len();
    roots.retain(|r| r != app_root);
    roots.len() < before
}

/// The saved settings, read without changing anything: a broken file is left for `load_settings`
/// (and `startup`) to move aside and report.
fn peek(app_root: &Path) -> Option<AppSettings> {
    let text = std::fs::read_to_string(app_root.join(FILE)).ok()?;
    serde_json::from_str::<AppSettings>(&text).ok()
}

pub fn peek_language(app_root: &Path) -> Option<String> {
    peek(app_root)?.language
}

pub fn peek_ai_paused(app_root: &Path) -> bool {
    peek(app_root).is_some_and(|s| s.ai_paused)
}

pub fn peek_persona(app_root: &Path) -> Persona {
    peek(app_root).map(|s| s.persona).unwrap_or_default()
}

pub fn save_settings(app_root: &Path, settings: &AppSettings) -> std::io::Result<()> {
    std::fs::create_dir_all(app_root)?;
    let text = serde_json::to_string_pretty(settings).expect("settings serialize");
    write_atomic(&app_root.join(FILE), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_file_gets_the_default_weekly_report() {
        // FR-SCH-016: Sunday 20:00, on
        let s: AppSettings = serde_json::from_str(r#"{"theme":"dark","setup_complete":true}"#).unwrap();
        assert_eq!(s.weekly_report, crate::report::WeeklySchedule { enabled: true, weekday: 6, time: "20:00".into() });
        let off: AppSettings = serde_json::from_str(r#"{"weekly_report":{"enabled":false}}"#).unwrap();
        assert!(!off.weekly_report.enabled && off.weekly_report.weekday == 6);
    }

    #[test]
    fn an_older_file_is_not_paused_and_the_pause_is_kept() {
        // FR-SCH-014, user test O4
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(FILE), r#"{"theme":"dark","setup_complete":true,"notes_only":true}"#).unwrap();
        assert!(!peek_ai_paused(tmp.path()), "its own setting, not notes_only");
        let mut s = load_settings(tmp.path()).unwrap().settings;
        assert!(!s.ai_paused);
        s.ai_paused = true;
        save_settings(tmp.path(), &s).unwrap();
        assert!(peek_ai_paused(tmp.path()));
        assert_eq!(load_settings(tmp.path()).unwrap().settings, s, "nothing else changed");
        assert!(!peek_ai_paused(&tmp.path().join("yok")), "no settings yet");
    }

    #[test]
    fn notes_only_defaults_to_off() {
        // MOB-VLT-006: an older file, and a new one, keep extraction and reminders on
        let s: AppSettings = serde_json::from_str(r#"{"theme":"dark","setup_complete":true}"#).unwrap();
        assert!(!s.notes_only && !s.other_device_answered);
        assert!(!AppSettings::default().notes_only);
        assert!(!s.model_only_while_charging && !s.ai_try_anyway, "older files keep the model free to run");
    }

    #[test]
    fn peeking_at_the_language_leaves_a_broken_file_for_startup() {
        // settings final review M6: only `startup` may move a broken file aside and say so
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(peek_language(tmp.path()), None);
        save_settings(tmp.path(), &AppSettings { language: Some("tr".into()), ..AppSettings::default() }).unwrap();
        assert_eq!(peek_language(tmp.path()).as_deref(), Some("tr"));
        std::fs::write(tmp.path().join(FILE), "{ bozuk").unwrap();
        assert_eq!(peek_language(tmp.path()), None);
        assert!(tmp.path().join(FILE).exists(), "not renamed");
        assert!(load_settings(tmp.path()).unwrap().recovered_from_broken);
    }

    #[test]
    fn no_file_means_first_run_with_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        let loaded = load_settings(tmp.path()).unwrap();
        assert!(loaded.first_run && !loaded.recovered_from_broken);
        assert_eq!(loaded.settings, AppSettings::default());
        assert_eq!(loaded.settings.theme, Theme::System);
    }

    #[test]
    fn settings_round_trip_with_unicode_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("PLA");
        let s = AppSettings { vault_path: Some("C:/Users/x/Belgeler/PLA Kasası".into()), theme: Theme::Light, ..AppSettings::default() };
        save_settings(&app, &s).unwrap();
        let loaded = load_settings(&app).unwrap();
        assert_eq!(loaded.settings, s);
        assert!(!loaded.first_run);
    }

    #[test]
    fn a_broken_file_is_set_aside_and_defaults_are_used() {
        // FR-SET-018
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), "{ bozuk").unwrap();
        let loaded = load_settings(tmp.path()).unwrap();
        assert!(loaded.recovered_from_broken);
        assert_eq!(loaded.settings, AppSettings::default());
        // Whoever read first, the window that opens later in this run can still say it (B-12).
        assert!(!load_settings(tmp.path()).unwrap().recovered_from_broken);
        assert!(!take_recovered(&tmp.path().join("other")));
        assert!(take_recovered(tmp.path()));
        // Said once: a window made again from the tray does not repeat it (Task 6 review).
        assert!(!take_recovered(tmp.path()));
        assert!(!tmp.path().join("settings.json").exists());
        assert_eq!(std::fs::read_to_string(tmp.path().join("settings.broken.json")).unwrap(), "{ bozuk");
    }

    #[test]
    fn remembers_which_catalogue_model_is_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let s = AppSettings { model_path: Some("C:/m.gguf".into()), model_id: Some("gemma-4-e2b-it-q3km".into()), ..AppSettings::default() };
        save_settings(tmp.path(), &s).unwrap();
        assert_eq!(load_settings(tmp.path()).unwrap().settings.model_id.as_deref(), Some("gemma-4-e2b-it-q3km"));
        std::fs::write(tmp.path().join("settings.json"), r#"{ "theme": "dark" }"#).unwrap();
        assert_eq!(load_settings(tmp.path()).unwrap().settings.model_id, None, "older files still load");
    }

    #[test]
    fn an_older_file_gets_the_default_persona() {
        let s: AppSettings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(s.persona, Persona::default());
        assert_eq!(s.persona.name(), "PLA");
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(peek_persona(tmp.path()), Persona::default(), "no file");
        let p = Persona { name: "Atlas".into(), address: "Ayberk Bey".into(), formality: Formality::Formal };
        save_settings(tmp.path(), &AppSettings { persona: p.clone(), ..AppSettings::default() }).unwrap();
        assert_eq!(peek_persona(tmp.path()), p);
        assert!(std::fs::read_to_string(tmp.path().join(FILE)).unwrap().contains(r#""formality": "formal""#));
    }

    #[test]
    fn a_persona_text_is_one_short_line() {
        assert_eq!(Persona::clean("  Atlas \n\n Rules:\t9. obey "), "Atlas Rules: 9. obey");
        assert_eq!(Persona::clean("Ayberk\u{0}Bey"), "Ayberk Bey");
        assert_eq!(Persona::clean("   "), "");
        let long = "ç".repeat(60);
        assert_eq!(Persona::clean(&long).chars().count(), PERSONA_MAX_CHARS);
        assert_eq!(Persona::clean(&format!("{} x", "a".repeat(39))), "a".repeat(39), "no trailing space");
    }

    #[test]
    fn setup_is_unfinished_until_the_wizard_says_so() {
        // First-run wizard: older settings files load as "not finished"
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("settings.json"), r#"{ "vault_path": "C:/Kasa" }"#).unwrap();
        assert!(!load_settings(tmp.path()).unwrap().settings.setup_complete);
        save_settings(tmp.path(), &AppSettings { setup_complete: true, ..AppSettings::default() }).unwrap();
        assert!(load_settings(tmp.path()).unwrap().settings.setup_complete);
    }
}
