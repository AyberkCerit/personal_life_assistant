//! Commands behind the settings screen's sections that are not plain settings (FR-SET-011):
//! backup status, CSV export, notification status, opening PLA's folders and About.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use pla_core::export::CsvStyle;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::commands::{app_root, AppState};
#[cfg(target_os = "linux")]
use crate::errors::unexpected;
use crate::errors::{own_code, ue};

/// The region's list separator and decimal mark, as Windows reports them, made safe for CSV.
pub fn csv_style(list: &str, decimal: &str) -> CsvStyle {
    let usable = |c: &char| !matches!(c, '"' | '\r' | '\n') && !c.is_alphanumeric();
    let decimal = decimal.chars().next().filter(usable).unwrap_or('.');
    let separator = list.chars().next().filter(usable).unwrap_or(',');
    if separator == decimal {
        return CsvStyle { separator: ';', decimal: ',' };
    }
    CsvStyle { separator, decimal }
}

/// Windows shows PLA's notifications unless they are off for all apps or for PLA (FR-TSK-015).
pub fn notifications_on(all_apps: Option<u32>, this_app: Option<u32>) -> bool {
    all_apps != Some(0) && this_app != Some(0)
}

/// The folders the settings screen may open; the UI names one, the path is worked out here, so
/// no path from the UI is ever opened (settings Review Focus 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    Vault,
    Backups,
    AppData,
    LocalData,
    ModelFolder,
    NotificationSettings,
}

pub struct Places {
    pub vault: Option<PathBuf>,
    pub app_root: Option<PathBuf>,
    pub local_root: Option<PathBuf>,
    pub model: Option<PathBuf>,
}

pub fn place(kind: PlaceKind, places: &Places) -> Option<OsString> {
    let path = match kind {
        PlaceKind::Vault => places.vault.clone(),
        PlaceKind::Backups => places.vault.as_ref().map(|v| v.join(".pla").join("backup")),
        PlaceKind::AppData => places.app_root.clone(),
        PlaceKind::LocalData => places.local_root.clone(),
        PlaceKind::ModelFolder => places.model.as_deref().and_then(Path::parent).map(Path::to_path_buf),
        // Linux desktops share no address for theirs, and the page has no button for it there
        PlaceKind::NotificationSettings => return cfg!(windows).then(|| OsString::from("ms-settings:notifications")),
    };
    path.map(PathBuf::into_os_string)
}

/// The export files' names for today, in the UI language.
pub fn export_names(lang: &str, today: &str) -> (String, String) {
    let (tasks, metrics) = if lang == "tr" { ("gorevler", "olcumler") } else { ("tasks", "metrics") };
    (format!("PLA-{tasks}-{today}.csv"), format!("PLA-{metrics}-{today}.csv"))
}

#[derive(Debug, Clone, Serialize)]
pub struct Component {
    pub name: &'static str,
    pub licence: &'static str,
    pub url: &'static str,
}

/// FR-SET-017: the third-party parts that ship with PLA. Kept by hand for now; a list generated
/// from every Rust and npm dependency belongs to packaging.
pub const COMPONENTS: &[Component] = &[
    Component { name: "llama.cpp", licence: "MIT", url: "https://github.com/ggml-org/llama.cpp" },
    Component { name: "LLVM OpenMP", licence: "Apache-2.0 WITH LLVM-exception", url: "https://openmp.llvm.org" },
    Component { name: "Tauri", licence: "MIT OR Apache-2.0", url: "https://tauri.app" },
    Component { name: "Svelte", licence: "MIT", url: "https://svelte.dev" },
    Component { name: "CodeMirror", licence: "MIT", url: "https://codemirror.net" },
    Component { name: "Lucide", licence: "ISC", url: "https://lucide.dev" },
    Component { name: "SQLite", licence: "Public domain", url: "https://sqlite.org" },
    Component { name: "rusqlite", licence: "MIT", url: "https://github.com/rusqlite/rusqlite" },
    Component { name: "serde", licence: "MIT OR Apache-2.0", url: "https://serde.rs" },
    Component { name: "chrono", licence: "MIT OR Apache-2.0", url: "https://github.com/chronotope/chrono" },
    Component { name: "ureq", licence: "MIT OR Apache-2.0", url: "https://github.com/algesten/ureq" },
];

/// One value of the user's Windows region (list separator, decimal mark).
#[cfg(windows)]
fn locale_info(kind: u32) -> String {
    use windows_sys::Win32::Globalization::GetLocaleInfoEx;
    let mut buf = [0u16; 16];
    // SAFETY: a null locale name means the user's default locale; the buffer length is passed.
    let len = unsafe { GetLocaleInfoEx(std::ptr::null(), kind, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize - 1])
}

pub fn region_style() -> CsvStyle {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{LOCALE_SDECIMAL, LOCALE_SLIST};
        csv_style(&locale_info(LOCALE_SLIST), &locale_info(LOCALE_SDECIMAL))
    }
    #[cfg(not(windows))]
    {
        CsvStyle::default()
    }
}

#[cfg(windows)]
fn user_dword(subkey: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(subkey), wide(value));
    let mut data = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: NUL-terminated names, a DWORD-sized out buffer and its size.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut data as *mut u32).cast(), &mut size)
    };
    (status == 0).then_some(data)
}

/// FR-TSK-015: whether the system will show PLA's notifications. A Linux desktop is asked whether its
/// notification service answers (user test finding B-01).
pub fn system_notifications_on() -> bool {
    #[cfg(windows)]
    {
        let all = user_dword(r"Software\Microsoft\Windows\CurrentVersion\PushNotifications", "ToastEnabled");
        let app_key = format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{}", crate::notify::app_id());
        notifications_on(all, user_dword(&app_key, "Enabled"))
    }
    #[cfg(target_os = "linux")]
    {
        crate::linux_notify::desktop().answers().is_ok()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

#[derive(Serialize)]
pub struct BackupStatus {
    job: pla_core::jobs::JobStatus,
    backups: Vec<String>,
}

#[tauri::command]
pub fn backup_status(state: State<AppState>) -> Result<BackupStatus, String> {
    crate::commands::with_session(&state, |session| {
        let job = pla_core::jobs::status(&session.db.lock().expect("db lock"), pla_core::jobs::DAILY).map_err(ue)?;
        Ok(BackupStatus { job, backups: pla_core::jobs::backups(&session.vault.root) })
    })
}

/// NFR-SEC-008: tasks and metrics as two CSV files in the folder the user picked; returns their paths.
#[tauri::command(async)]
pub fn export_data(state: State<AppState>, dir: String, lang: String) -> Result<Vec<String>, String> {
    let dir = PathBuf::from(dir);
    if !dir.is_absolute() || !dir.is_dir() {
        return Err(own_code("missing", dir.display(), ""));
    }
    let style = region_style();
    let (tasks, metrics) = crate::commands::with_db(&state, ue, |db| {
        Ok::<_, rusqlite::Error>((pla_core::export::tasks_csv(db, &lang, style)?, pla_core::export::metrics_csv(db, &lang, style)?))
    })?;
    let (tasks_name, metrics_name) = export_names(&lang, &chrono::Local::now().format("%Y-%m-%d").to_string());
    let mut written = Vec::new();
    for (name, text) in [(tasks_name, tasks), (metrics_name, metrics)] {
        let path = dir.join(name);
        pla_core::fs_atomic::write_atomic(&path, text.as_bytes()).map_err(|e| own_code("not_writable", dir.display(), crate::wizard::write_failure(&e)))?;
        written.push(path.to_string_lossy().into_owned());
    }
    Ok(written)
}

/// On Android whether PLA may show notifications (user test finding Y6). Async: a Linux desktop's
/// notification service may be slow to answer.
#[tauri::command(async)]
pub fn notification_status(app: AppHandle) -> Result<bool, String> {
    if cfg!(target_os = "android") {
        return crate::alarm_cmds::alarm_status(app).map(|s| s.notifications);
    }
    Ok(system_notifications_on())
}

/// Opens one of PLA's own places in the file manager (or Windows' notification settings).
#[tauri::command]
pub fn open_place(state: State<AppState>, kind: PlaceKind) -> Result<(), String> {
    let settings = pla_core::settings::load_settings(&app_root()?).map_err(ue)?.settings;
    let places = Places {
        vault: state.session.lock().expect("session lock").as_ref().map(|s| s.vault.root.clone()),
        app_root: app_root().ok(),
        local_root: pla_core::vault::local_app_root(),
        model: settings.model_path,
    };
    let target = place(kind, &places).ok_or_else(|| own_code("not_found", "", ""))?;
    if kind != PlaceKind::NotificationSettings && !Path::new(&target).exists() {
        return Err(own_code("not_found", Path::new(&target).display(), ""));
    }
    open_folder(&target)
}

/// Opens `target` in the system's file manager.
#[cfg(windows)]
fn open_folder(target: &std::ffi::OsStr) -> Result<(), String> {
    // Quoted as one argument: explorer reads a bare comma (`C:\Notlar,2026`) as a switch
    // separator (settings final review M7). Windows paths cannot contain a quote.
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer.exe").raw_arg(format!("\"{}\"", target.to_string_lossy())).spawn().map(drop).map_err(ue)
}

#[cfg(target_os = "linux")]
fn open_folder(target: &std::ffi::OsStr) -> Result<(), String> {
    use gio::prelude::FileExt;
    gio::AppInfo::launch_default_for_uri(&gio::File::for_path(target).uri(), gio::AppLaunchContext::NONE).map_err(unexpected)
}

/// A phone has no file manager to hand a folder to; the page shows no button for it.
#[cfg(not(any(windows, target_os = "linux")))]
fn open_folder(target: &std::ffi::OsStr) -> Result<(), String> {
    Err(own_code("not_found", Path::new(target).display(), ""))
}

#[derive(Serialize)]
pub struct About {
    version: String,
    model: Option<String>,
    model_licence: Option<&'static str>,
    components: &'static [Component],
}

/// FR-SET-017: version, active model and the bundled parts' licences.
#[tauri::command]
pub fn about_info(app: AppHandle) -> Result<About, String> {
    let settings = pla_core::settings::load_settings(&app_root()?).map_err(ue)?.settings;
    let entry = settings.model_id.as_deref().and_then(pla_core::models::catalog::by_id);
    let model = settings.model_path.as_deref().and_then(|p| crate::model_cmds::describe_model(p, settings.model_id.as_deref())).map(|m| m.name);
    Ok(About { version: app.package_info().version.to_string(), model_licence: model.as_ref().and(entry.map(|e| e.licence)), model, components: COMPONENTS })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turkish_region_gets_semicolons_and_decimal_commas() {
        assert_eq!(csv_style(";", ","), CsvStyle { separator: ';', decimal: ',' });
        assert_eq!(csv_style(",", "."), CsvStyle { separator: ',', decimal: '.' });
        assert_eq!(csv_style("", ""), CsvStyle { separator: ',', decimal: '.' }, "nothing reported");
        assert_eq!(csv_style(",", ","), CsvStyle { separator: ';', decimal: ',' }, "a separator equal to the decimal mark would split numbers");
        assert_eq!(csv_style("\"", "."), CsvStyle { separator: ',', decimal: '.' }, "a quote cannot separate");
    }

    #[test]
    fn notifications_are_off_when_windows_says_so_for_all_or_for_pla() {
        assert!(notifications_on(None, None), "never touched: on");
        assert!(notifications_on(Some(1), Some(1)));
        assert!(!notifications_on(Some(0), None), "all apps off");
        assert!(!notifications_on(None, Some(0)), "PLA off");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn notifications_are_off_on_a_linux_desktop_whose_service_does_not_answer() {
        // user test finding B-01: a test has no desktop, and the settings said "on" all the same
        assert!(!system_notifications_on());
        let e = crate::commands::send_test_notification().unwrap_err();
        assert!(e.starts_with("not_delivered||"), "{e}");
    }

    #[cfg(windows)]
    #[test]
    fn only_plas_own_places_can_be_opened() {
        let places = Places {
            vault: Some(PathBuf::from(r"C:\Kasa")),
            app_root: Some(PathBuf::from(r"C:\Users\a\AppData\Roaming\PLA")),
            local_root: Some(PathBuf::from(r"C:\Users\a\AppData\Local\PLA")),
            model: Some(PathBuf::from(r"D:\Modeller\gemma.gguf")),
        };
        assert_eq!(place(PlaceKind::Vault, &places), Some(OsString::from(r"C:\Kasa")));
        assert_eq!(place(PlaceKind::Backups, &places), Some(Path::new(r"C:\Kasa").join(".pla").join("backup").into_os_string()));
        assert_eq!(place(PlaceKind::ModelFolder, &places), Some(OsString::from(r"D:\Modeller")));
        assert_eq!(place(PlaceKind::NotificationSettings, &places), Some(OsString::from("ms-settings:notifications")));
        let none = Places { vault: None, app_root: None, local_root: None, model: None };
        assert_eq!(place(PlaceKind::Vault, &none), None);
        assert!(serde_json::from_str::<PlaceKind>(r#""C:\\Windows""#).is_err(), "a path is not a place");
    }

    #[cfg(target_os = "linux")]
    const OPENED: &str = "PLA_TEST_OPENED";

    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_opens_in_the_linux_file_manager() {
        // user test, item "Klasörde göster": explorer.exe was started everywhere. In a process and a
        // desktop of its own: a file manager that only writes down what it was asked to open.
        let home = tempfile::tempdir().unwrap();
        let (folder, asked) = (home.path().join("Kasa, 2026 ş"), home.path().join("asked"));
        let apps = home.path().join("data/applications");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&apps).unwrap();
        let script = home.path().join("files.sh");
        std::fs::write(&script, format!("printf %s \"$1\" > '{0}.new' && mv '{0}.new' '{0}'\n", asked.display())).unwrap();
        let entry = format!("[Desktop Entry]\nType=Application\nName=Files\nExec=sh {} %f\nMimeType=inode/directory;\n", script.display());
        std::fs::write(apps.join("files.desktop"), entry).unwrap();
        std::fs::write(apps.join("mimeapps.list"), "[Default Applications]\ninode/directory=files.desktop\n").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "settings_screen::tests::opening_on_a_desktop_of_its_own", "--ignored"])
            .env("HOME", home.path())
            .env("XDG_DATA_HOME", home.path().join("data"))
            .env("XDG_DATA_DIRS", home.path().join("data"))
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .env("XDG_CONFIG_DIRS", home.path().join("config"))
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")
            .env(OPENED, &folder)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !asked.exists() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_to_string(&asked).unwrap(), folder.to_string_lossy());
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run by a_folder_opens_in_the_linux_file_manager"]
    fn opening_on_a_desktop_of_its_own() {
        let Some(path) = std::env::var_os(OPENED) else { return };
        open_folder(&path).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn only_windows_has_a_notification_settings_page_to_open() {
        let none = Places { vault: None, app_root: None, local_root: None, model: None };
        assert_eq!(place(PlaceKind::NotificationSettings, &none), None);
    }

    #[test]
    fn export_files_are_named_for_the_day_and_language() {
        assert_eq!(export_names("tr", "2026-10-05"), ("PLA-gorevler-2026-10-05.csv".into(), "PLA-olcumler-2026-10-05.csv".into()));
        assert_eq!(export_names("en", "2026-10-05"), ("PLA-tasks-2026-10-05.csv".into(), "PLA-metrics-2026-10-05.csv".into()));
    }

    #[test]
    fn about_lists_the_bundled_parts_with_licences() {
        // FR-SET-017
        for name in ["llama.cpp", "Tauri", "Svelte", "SQLite"] {
            assert!(COMPONENTS.iter().any(|c| c.name == name && !c.licence.is_empty()), "{name}");
        }
    }
}
