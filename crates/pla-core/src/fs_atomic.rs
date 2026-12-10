//! FR-VLT-011: a crash leaves either the old or the new file, never half of one.

use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        sweep_once(dir);
    }
    write_until(path, bytes, usize::MAX, true)
}

/// When this process started writing, as far as this module knows: copies older than that were
/// left by an earlier process that died while saving (MOB-VLT-008, Android may kill PLA at any time).
fn process_start() -> SystemTime {
    static START: OnceLock<SystemTime> = OnceLock::new();
    *START.get_or_init(SystemTime::now)
}

/// The first save into `dir` in this process removes what saves of earlier processes left there:
/// `.tmp` + 6 letters or digits (tempfile's names), made before this process began. PLA is one
/// process per device (MOB-PLT-010), so such a copy belongs to no save in progress. Once per folder,
/// so a folder of thousands of notes is not listed at every save.
fn sweep_once(dir: &Path) {
    static SWEPT: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    let start = process_start();
    if !SWEPT.get_or_init(Default::default).lock().expect("sweep lock").insert(dir.to_owned()) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.filter_map(|e| e.ok()) {
        if !is_leftover_name(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let made = entry.metadata().and_then(|m| m.modified());
        if matches!(made, Ok(t) if t < start) && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A copy `write_until` makes: `.tmp` and tempfile's 6 random letters or digits, nothing more.
fn is_leftover_name(name: &str) -> bool {
    name.strip_prefix(".tmp").is_some_and(|rest| rest.len() == 6 && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The save, stoppable where a crash or a power cut could stop it (NFR-REL-001, tested a thousand
/// times): the copy beside the note gets `upto` bytes and takes the note's place only when `rename`.
/// A stop leaves the copy behind as a dying process would; it is hidden (`.tmp…`), and the note is
/// the old one.
fn write_until(path: &Path, bytes: &[u8], upto: usize, rename: bool) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent folder"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&bytes[..upto.min(bytes.len())])?;
    if upto < bytes.len() || !rename {
        tmp.keep().map_err(|e| e.error)?;
        return Ok(());
    }
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_content_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        write_atomic(&path, "eski".as_bytes()).unwrap();
        write_atomic(&path, "yeni içerik".as_bytes()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "yeni içerik");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_thousand_interrupted_saves_leave_the_old_note_or_the_new_one() {
        // NFR-REL-001 (M6 acceptance): stopped while the copy is half written, after it is written
        // but before it takes the note's place, or not at all
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.md");
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let text = |n: u64, len: u64| -> Vec<u8> { format!("# Not {n}\n\n{}", "ğüşiöç kelime ".repeat(len as usize)).into_bytes() };
        let mut current = text(0, 3);
        write_atomic(&path, &current).unwrap();
        for i in 1..=1000u64 {
            let new = text(i, 1 + next(400));
            let upto = match next(3) {
                0 => next(new.len() as u64) as usize, // half written
                1 => new.len(),                       // written, not yet in place
                _ => usize::MAX,                      // finished
            };
            let renamed = upto == usize::MAX;
            write_until(&path, &new, upto, renamed).unwrap();
            let on_disk = std::fs::read(&path).unwrap();
            if renamed {
                assert_eq!(on_disk, new, "save {i} finished");
                current = new;
            } else {
                assert_eq!(on_disk, current, "save {i} was stopped: the note is as it was");
            }
        }
        // what the stops left behind is hidden (`.tmp…`): the index and the tree skip it
        for e in std::fs::read_dir(dir.path()).unwrap() {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            assert!(name == "note.md" || name.starts_with('.'), "{name}");
        }
    }

    #[test]
    fn only_tempfiles_own_names_count_as_leftovers() {
        assert!(is_leftover_name(".tmpA1b2C3"));
        for name in [".tmp", ".tmpA1b2C", ".tmpA1b2C3.md", ".tmp-1b2C3", "tmpA1b2C3", ".syncthing.note.md.tmp", ".obsidian"] {
            assert!(!is_leftover_name(name), "{name}");
        }
    }

    #[test]
    fn a_dead_processs_copy_goes_at_the_first_save_into_its_folder() {
        // MOB-VLT-008: a copy from before this process began is removed; anything else stays
        let dir = tempfile::tempdir().unwrap();
        let old = SystemTime::now() - std::time::Duration::from_secs(3600);
        let leftover = dir.path().join(".tmpAbC123");
        std::fs::write(&leftover, "yarım").unwrap();
        std::fs::File::options().write(true).open(&leftover).unwrap().set_modified(old).unwrap();
        let other = dir.path().join(".tmpzzz.md");
        std::fs::write(&other, "başka bir şey").unwrap();
        std::fs::File::options().write(true).open(&other).unwrap().set_modified(old).unwrap();
        process_start(); // as if PLA had been running for a while
                         // file times come from the kernel's coarse clock, up to a tick (≤ 10 ms) behind
        std::thread::sleep(std::time::Duration::from_millis(50));
        let fresh = dir.path().join(".tmpNew999");
        std::fs::write(&fresh, "şu an yazılıyor").unwrap();
        write_atomic(&dir.path().join("note.md"), "yeni".as_bytes()).unwrap();
        assert!(!leftover.exists(), "left by a process that died");
        assert!(other.exists(), "not one of our copies");
        assert!(fresh.exists(), "made by this process: maybe a save in progress");
    }
}
