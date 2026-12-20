//! Daily notes written on two devices at once (spec §9.5): the file sync tool keeps both, naming
//! one `<name>.sync-conflict-<when>-<who>.md` (Syncthing's form). PLA never extracts such a copy
//! (`notes::is_excluded`) and offers to merge it into the note.

use std::path::Path;

use serde::Serialize;

use crate::vault::{is_under, walk_vault, Vault};

/// The name part a file sync tool puts in a conflict copy.
pub const SYNC_CONFLICT: &str = ".sync-conflict";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConflictCopy {
    /// The daily note, vault-relative.
    pub note: String,
    /// The conflict copy next to it.
    pub copy: String,
}

/// The note a conflict copy belongs to: `daily/2026-12-21.sync-conflict-x-y.md` → `daily/2026-12-21.md`.
pub fn original_of(rel: &str) -> Option<String> {
    let at = rel.find(SYNC_CONFLICT)?;
    let ext = Path::new(rel).extension()?.to_str()?;
    Some(format!("{}.{ext}", &rel[..at]))
}

/// The conflict copies under the daily folder, in name order.
pub fn conflicts(vault: &Vault) -> Vec<ConflictCopy> {
    let daily = &vault.config.folders.daily;
    let mut out: Vec<ConflictCopy> = walk_vault(&vault.root)
        .filter(|e| !e.is_dir && is_under(&e.rel, daily) && e.rel.ends_with(".md"))
        .filter_map(|e| Some(ConflictCopy { note: original_of(&e.rel)?, copy: e.rel }))
        .collect();
    out.sort_by(|a, b| a.copy.cmp(&b.copy));
    out
}

/// Merges a conflict copy into its note: the note keeps its text and gains the copy's lines it does
/// not have, in the copy's order; then the copy is removed. A missing note becomes the copy.
pub fn merge(vault: &Vault, conflict: &ConflictCopy) -> std::io::Result<()> {
    let copy_path = vault.root.join(&conflict.copy);
    let copy = std::fs::read_to_string(&copy_path)?;
    let note_path = vault.root.join(&conflict.note);
    let note = match std::fs::read_to_string(&note_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let have: std::collections::HashSet<&str> = note.lines().map(str::trim_end).collect();
    let mut merged = note.clone();
    let mut added = false;
    for line in copy.lines().filter(|l| !l.trim().is_empty() && !have.contains(l.trim_end())) {
        if !added && !merged.is_empty() && !merged.ends_with('\n') {
            merged.push('\n');
        }
        added = true;
        merged.push_str(line);
        merged.push('\n');
    }
    if added || note.is_empty() {
        let text = if note.is_empty() { copy.as_str() } else { merged.as_str() };
        crate::fs_atomic::write_atomic(&note_path, text.as_bytes())?;
    }
    std::fs::remove_file(copy_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::open_vault;

    const COPY: &str = "daily/2026-12-21.sync-conflict-20261221-101010-ABCDEF1.md";

    #[test]
    fn a_conflict_copy_is_found_and_merged() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(tmp.path().join("daily/2026-12-21.md"), "# 21 Aralık\n- su içtim\n- koşu").unwrap();
        std::fs::write(tmp.path().join(COPY), "# 21 Aralık\n- su içtim\n- dişçi 15:00\n").unwrap();
        std::fs::write(tmp.path().join("notes/a.sync-conflict-1-2.md"), "x").unwrap();
        let found = conflicts(&vault);
        assert_eq!(found, [ConflictCopy { note: "daily/2026-12-21.md".into(), copy: COPY.into() }], "only the daily folder");
        assert!(crate::notes::is_excluded(COPY, &vault.config.folders), "never extracted");
        merge(&vault, &found[0]).unwrap();
        assert_eq!(std::fs::read_to_string(tmp.path().join("daily/2026-12-21.md")).unwrap(), "# 21 Aralık\n- su içtim\n- koşu\n- dişçi 15:00\n");
        assert!(!tmp.path().join(COPY).exists());
        assert!(conflicts(&vault).is_empty());
    }

    #[test]
    fn a_copy_without_its_note_becomes_the_note() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = open_vault(tmp.path()).unwrap();
        std::fs::write(tmp.path().join(COPY), "- dişçi\n").unwrap();
        merge(&vault, &conflicts(&vault)[0]).unwrap();
        assert_eq!(std::fs::read_to_string(tmp.path().join("daily/2026-12-21.md")).unwrap(), "- dişçi\n");
    }
}
