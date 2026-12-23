//! Tree actions (FR-EDT-004/013, FR-VLT-009/010/015/018): create, rename, move, delete to the
//! trash, today's note and notes from templates. Errors are `<code>|<detail>|`.

use chrono::Local;
use pla_core::fileops::{self, check_name};
use pla_core::files::{self, FileError};
use pla_core::fs_atomic::write_atomic;
use pla_core::index;
use pla_core::vault::Vault;
use rusqlite::Connection;
use tauri::{AppHandle, Emitter, State};

use crate::commands::{with_session, AppState, Session};
use crate::errors::{own_code, ue, UserError};
use crate::indexer::IndexCommand;

/// A file error as a code the UI turns into a sentence in its language.
pub fn code(e: FileError) -> String {
    ue(e)
}

fn parent_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(p, _)| p)
}

fn join(folder: &str, name: &str) -> String {
    let folder = folder.trim_matches('/');
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// Notes (other than `rel`) with a link to it, by the index.
fn linking_notes(session: &Session, rel: &str) -> Result<Vec<String>, String> {
    let links = index::backlinks(&session.cache.lock().expect("cache lock"), rel).map_err(ue)?;
    let mut sources: Vec<String> = links.into_iter().map(|b| b.source_path).collect();
    sources.dedup();
    Ok(sources)
}

/// FR-EDT-013: how many notes link here, asked before a rename.
#[tauri::command]
pub fn link_count(state: State<AppState>, path: String) -> Result<usize, String> {
    with_session(&state, |s| Ok(linking_notes(s, &path)?.len()))
}

/// For each of `sources`, whether a link by `rel`'s file name leads there and not to a namesake
/// (final review I2; a name resolves from the note it is in).
fn links_by_name(cache: &Connection, sources: &[String], rel: &str) -> Vec<bool> {
    let stem = index::strip_md(rel.rsplit('/').next().unwrap_or_default());
    sources.iter().map(|s| index::resolve_link(cache, stem, Some(s)).ok().flatten().as_deref() == Some(rel)).collect()
}

/// Points the links in `sources` from `old` to `new`, as PLA's own writes. Returns how many changed.
/// `by_name[i]`: in `sources[i]`, a link by the note's name leads to it (not to a namesake).
fn relink(state: &State<AppState>, vault: &Vault, sources: &[String], by_name: &[bool], old: &str, new: &str) -> usize {
    let mut changed = 0;
    for (source, &by_name) in sources.iter().zip(by_name) {
        let Ok(path) = files::resolve(vault, source) else { continue };
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        if let Some(updated) = fileops::rewrite_links(&text, old, new, by_name) {
            state.self_writes.record_text(source, &updated);
            if write_atomic(&path, updated.as_bytes()).is_ok() {
                changed += 1;
            }
        }
    }
    changed
}

/// Moves a note and keeps everything around it: records, index, and (when asked) the links to it.
fn move_note_with_links(state: &State<AppState>, session: &Session, from: &str, to: &str, update_links: bool) -> Result<(), String> {
    let sources = if update_links { linking_notes(session, from)? } else { Vec::new() };
    let by_name = links_by_name(&session.cache.lock().expect("cache lock"), &sources, from);
    let case_only = fileops::same_ignoring_case(from, to);
    if let Ok(text) = std::fs::read_to_string(files::resolve(&session.vault, from).map_err(code)?) {
        state.self_writes.record_text(to, &text); // the note itself is not an outside change
        if case_only {
            state.self_writes.record_text(from, &text); // Windows still reads it under the old case (I1)
        }
    }
    fileops::move_note(&session.vault, &session.db.lock().expect("db lock"), from, to).map_err(code)?;
    if pla_core::notes::is_excluded(to, &session.vault.config.folders) {
        // into templates/ or reports/: its items lose their source (architecture review M6); the
        // watcher stays quiet about PLA's own move, so the worker is told here
        session.worker.send(crate::worker::Command::Enqueue(to.to_owned()));
    }
    relink(state, &session.vault, &sources, &by_name, from, to);
    if case_only {
        // the old name still opens the file, so a touch would keep it in the index: walk the disk
        session.indexer.send(IndexCommand::Rescan);
        return Ok(());
    }
    for rel in [from, to].iter().copied().chain(sources.iter().map(String::as_str)) {
        session.indexer.send(IndexCommand::Touch(rel.to_owned()));
    }
    Ok(())
}

#[tauri::command]
pub fn rename_note(app: AppHandle, state: State<AppState>, path: String, name: String, update_links: bool) -> Result<String, String> {
    let name = name.trim().to_owned();
    check_name(&name).map_err(code)?;
    let to = join(parent_of(&path), &format!("{name}.md"));
    with_session(&state, |s| move_note_with_links(&state, s, &path, &to, update_links))?;
    let _ = app.emit("tree-changed", ());
    Ok(to)
}

/// Drag and drop or "Move…": a note or a folder into `folder` (`""` = the vault root).
#[tauri::command]
pub fn move_entry(app: AppHandle, state: State<AppState>, path: String, folder: String) -> Result<String, String> {
    let name = path.rsplit('/').next().unwrap_or_default().to_owned();
    let to = join(&folder, &name);
    if to == path {
        return Ok(to);
    }
    with_session(&state, |s| {
        if files::resolve(&s.vault, &path).map_err(code)?.is_dir() {
            move_folder_quietly(&state, s, &path, &to)
        } else {
            // a move keeps the name: only links written with the path change
            move_note_with_links(&state, s, &path, &to, true)
        }
    })?;
    let _ = app.emit("tree-changed", ());
    Ok(to)
}

/// Moves a folder; the notes inside are PLA's own writes at their new paths, so the open one does
/// not show a conflict when the watcher sees them (final review I3).
fn move_folder_quietly(state: &State<AppState>, session: &Session, from: &str, to: &str) -> Result<(), String> {
    let root = files::resolve(&session.vault, from).map_err(code)?;
    let case_only = fileops::same_ignoring_case(from, to);
    for note in pla_core::vault::walk_vault(&root).filter(|e| !e.is_dir && pla_core::vault::is_note_name(&e.rel)) {
        if let Ok(text) = std::fs::read_to_string(&note.path) {
            state.self_writes.record_text(&format!("{to}/{}", note.rel), &text);
            if case_only {
                state.self_writes.record_text(&format!("{from}/{}", note.rel), &text);
            }
        }
    }
    fileops::move_folder(&session.vault, &session.db.lock().expect("db lock"), from, to).map_err(code)?;
    session.indexer.send(IndexCommand::Rescan);
    if pla_core::notes::is_excluded(&format!("{to}/x.md"), &session.vault.config.folders) {
        session.worker.send(crate::worker::Command::Rescan); // as for a note moved there
    }
    Ok(())
}

#[tauri::command]
pub fn rename_folder(app: AppHandle, state: State<AppState>, path: String, name: String) -> Result<String, String> {
    let name = name.trim().to_owned();
    check_name(&name).map_err(code)?;
    let to = join(parent_of(&path), &name);
    with_session(&state, |s| move_folder_quietly(&state, s, &path, &to))?;
    let _ = app.emit("tree-changed", ());
    Ok(to)
}

/// What may be deleted: a note or a folder inside the vault, never a system folder or the root.
pub fn deletable(vault: &Vault, rel: &str) -> Result<std::path::PathBuf, String> {
    if rel.trim_matches('/').is_empty() || fileops::is_system_folder(&vault.config.folders, rel) {
        return Err(own_code("bad_path", rel, ""));
    }
    let path = files::resolve(vault, rel).map_err(code)?;
    if !path.exists() {
        return Err(own_code("missing", "", ""));
    }
    Ok(path)
}

/// FR-VLT-015: to the trash, never deleted for good.
#[tauri::command]
pub fn delete_entry(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    with_session(&state, |s| {
        to_trash(&s.vault, &path)?;
        s.indexer.send(IndexCommand::Rescan);
        Ok(())
    })?;
    let _ = app.emit("tree-changed", ());
    Ok(())
}

/// Moves the note or folder `rel` to the system's trash, or to the vault's own (`.pla/trash`) where
/// the system has none (Android, user test finding Y2).
pub(crate) fn to_trash(vault: &Vault, rel: &str) -> Result<(), String> {
    let path = deletable(vault, rel)?;
    #[cfg(any(windows, target_os = "linux"))]
    let moved = to_recycle_bin(&path);
    #[cfg(not(any(windows, target_os = "linux")))]
    let moved = fileops::move_to_vault_trash(vault, rel, Local::now().fixed_offset())
        .map(drop)
        .map_err(|e| ue(UserError::new("recycle_bin", path.display().to_string()).because(e)));
    moved
}

#[cfg(windows)]
fn to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };
    // a list of paths, each NUL-terminated, ended by one more NUL
    let from: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: std::ptr::null(),
        // NUKEWARNING: where there is no Recycle Bin (a USB or network drive, a full bin), Windows
        // asks before deleting for good instead of doing it silently (final review I4)
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI | FOF_WANTNUKEWARNING) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };
    // SAFETY: a valid, double-NUL-terminated path list that outlives the call.
    let result = unsafe { SHFileOperationW(&mut op) };
    if result != 0 || op.fAnyOperationsAborted != 0 {
        return Err(ue(UserError::new("recycle_bin", path.display().to_string()).because(format!("SHFileOperationW {result}"))));
    }
    Ok(())
}

/// The desktop's own trash (user test finding B-06), from where its file manager puts things back.
/// Where there is none (some network and system mounts) the file stays and the user is told.
#[cfg(target_os = "linux")]
fn to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
    use gio::prelude::FileExt;
    gio::File::for_path(path).trash(gio::Cancellable::NONE).map_err(|e| ue(UserError::new("recycle_bin", path.display().to_string()).because(e)))
}

#[tauri::command]
pub fn create_folder(app: AppHandle, state: State<AppState>, parent: String, name: String) -> Result<String, String> {
    let name = name.trim().to_owned();
    check_name(&name).map_err(code)?;
    let rel = join(&parent, &name);
    with_session(&state, |s| {
        let path = files::resolve(&s.vault, &rel).map_err(code)?;
        if path.exists() {
            return Err(own_code("exists", &rel, ""));
        }
        std::fs::create_dir_all(&path).map_err(ue)
    })?;
    let _ = app.emit("tree-changed", ());
    Ok(rel)
}

/// The note templates in `templates/`, by name.
#[tauri::command]
pub fn list_templates(state: State<AppState>) -> Result<Vec<String>, String> {
    with_session(&state, |s| {
        let dir = files::resolve(&s.vault, &s.vault.config.folders.templates).map_err(code)?;
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| pla_core::vault::is_note_name(n) && !n.starts_with('.'))
                    .map(|n| index::strip_md(&n).to_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        Ok(names)
    })
}

/// Writes a new note at `rel` (it must not exist), as PLA's own write.
fn write_new(state: &State<AppState>, vault: &Vault, rel: &str, text: &str) -> Result<(), String> {
    let path = files::resolve(vault, rel).map_err(code)?;
    if path.exists() {
        return Err(own_code("exists", rel, ""));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(ue)?;
    }
    state.self_writes.record_text(rel, text);
    write_atomic(&path, text.as_bytes()).map_err(ue)
}

/// FR-VLT-009/FR-EDT-018: a note in `folder`, empty or from a template.
#[tauri::command]
pub fn create_note_in(app: AppHandle, state: State<AppState>, folder: String, title: String, template: Option<String>) -> Result<String, String> {
    let rel = with_session(&state, |s| {
        let Some(template) = template else {
            let rel = files::create_note(&s.vault, &folder, &title).map_err(code)?;
            state.self_writes.record_text(&rel, "");
            return Ok(rel);
        };
        let title = title.trim();
        check_name(title).map_err(code)?;
        let source = files::resolve(&s.vault, &join(&s.vault.config.folders.templates, &format!("{template}.md"))).map_err(code)?;
        let body = std::fs::read_to_string(source).map_err(|_| own_code("missing", &template, ""))?;
        let rel = join(&folder, &format!("{title}.md"));
        write_new(&state, &s.vault, &rel, &fileops::fill_template(&body, title, Local::now().fixed_offset()))?;
        Ok(rel)
    })?;
    let _ = app.emit("tree-changed", ());
    Ok(rel)
}

/// The daily template PLA writes once if there is none (the user edits it as they like).
pub fn default_daily_template(lang: &str) -> (&'static str, &'static str) {
    if lang == "tr" {
        ("Günlük", "# {{date}}\n\n## Yapılacaklar\n\n\n## Notlar\n\n")
    } else {
        ("Daily", "# {{date}}\n\n## To do\n\n\n## Notes\n\n")
    }
}

/// FR-VLT-010: today's daily note, created from the daily template when it is not there yet.
#[tauri::command]
pub fn open_today(app: AppHandle, state: State<AppState>, lang: String) -> Result<String, String> {
    let now = Local::now().fixed_offset();
    let (rel, created) = with_session(&state, |s| {
        let rel = fileops::daily_note_rel(&s.vault.config.folders, now.date_naive());
        if files::resolve(&s.vault, &rel).map_err(code)?.exists() {
            return Ok((rel, false));
        }
        let (name, default) = default_daily_template(&lang);
        let template_rel = join(&s.vault.config.folders.templates, &format!("{name}.md"));
        let template_path = files::resolve(&s.vault, &template_rel).map_err(code)?;
        let body = match std::fs::read_to_string(&template_path) {
            Ok(text) => text,
            Err(_) => {
                write_new(&state, &s.vault, &template_rel, default)?;
                default.to_owned()
            }
        };
        let title = now.format("%Y-%m-%d").to_string();
        write_new(&state, &s.vault, &rel, &fileops::fill_template(&body, &title, now))?;
        Ok((rel, true))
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
    fn a_rename_takes_a_link_by_name_only_where_the_name_leads_to_the_note() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = pla_core::db::open_databases(tmp.path()).unwrap().cache;
        for (rel, text) in
            [("inbox/OpenCV.md", ""), ("notes/OpenCV.md", ""), ("notes/a.md", "[[OpenCV]]"), ("inbox/b.md", "[[OpenCV]]"), ("daily/c.md", "[[OpenCV]]")]
        {
            index::index_note(&cache, rel, text, 1, 1).unwrap();
        }
        let sources = ["notes/a.md".to_owned(), "inbox/b.md".to_owned(), "daily/c.md".to_owned()];
        assert_eq!(links_by_name(&cache, &sources, "notes/OpenCV.md"), vec![true, false, false]);
        assert_eq!(links_by_name(&cache, &sources, "inbox/OpenCV.md"), vec![false, true, true]);
    }

    #[test]
    fn file_errors_become_codes_for_the_ui() {
        assert_eq!(code(FileError::BadName('?')), "bad_name|?|");
        assert_eq!(code(FileError::Exists("inbox/a.md".into())), "exists|inbox/a.md|");
        assert_eq!(code(FileError::Missing), "missing||");
    }

    #[test]
    fn system_folders_and_hidden_places_cannot_be_deleted() {
        // FR-VLT-004/015, Review Focus 1/4
        let tmp = tempfile::tempdir().unwrap();
        let vault = pla_core::vault::open_vault(tmp.path()).unwrap();
        std::fs::write(vault.root.join("notes/a.md"), "a").unwrap();
        assert!(deletable(&vault, "notes/a.md").is_ok());
        assert_eq!(deletable(&vault, "inbox").unwrap_err(), "bad_path|inbox|");
        assert_eq!(deletable(&vault, "").unwrap_err(), "bad_path||", "never the vault itself");
        assert!(deletable(&vault, ".obsidian").is_err());
        assert!(deletable(&vault, "../dışarı.md").is_err());
        assert_eq!(deletable(&vault, "notes/yok.md").unwrap_err(), "missing||");
    }

    /// What `a_note_goes_to_the_linux_trash` runs in a process of its own.
    #[cfg(target_os = "linux")]
    const TRASHED: &str = "PLA_TEST_TRASHED";

    #[cfg(target_os = "linux")]
    #[test]
    fn a_note_goes_to_the_linux_trash() {
        // user test finding B-06. In a process of its own with its own home: the trash is found
        // from HOME and XDG_DATA_HOME once per process, and the user's own must stay as it is.
        let home = tempfile::tempdir().unwrap();
        let note = home.path().join("notes/Silinecek ş.md");
        std::fs::create_dir(home.path().join("notes")).unwrap();
        std::fs::write(&note, "metin").unwrap();
        let child = || {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "fileops_cmds::tests::trashing_in_a_home_of_its_own", "--ignored"])
                .env("HOME", home.path())
                .env("XDG_DATA_HOME", home.path().join("data"))
                .env(TRASHED, &note)
                .output()
                .unwrap()
        };
        let out = child();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(!note.exists());
        assert_eq!(std::fs::read_to_string(home.path().join("data/Trash/files/Silinecek ş.md")).unwrap(), "metin");
        assert!(!child().status.success(), "a note that is not there is an error, not a silent success");
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run by a_note_goes_to_the_linux_trash"]
    fn trashing_in_a_home_of_its_own() {
        let Some(path) = std::env::var_os(TRASHED) else { return };
        to_recycle_bin(std::path::Path::new(&path)).unwrap();
    }

    #[test]
    fn the_daily_template_speaks_the_ui_language() {
        assert_eq!(default_daily_template("tr").0, "Günlük");
        assert!(default_daily_template("en").1.contains("{{date}}"));
    }
}
