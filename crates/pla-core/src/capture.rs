//! Text shared into PLA from another app (MOB-CAP-001…003): one list item per share, with the time
//! and the app it came from, appended to a note (today's daily note unless the settings say
//! `inbox/`). Nothing already in the note is changed, and two shares never overwrite each other.

use std::io;
use std::path::Path;

use chrono::{DateTime, FixedOffset};

use crate::fs_atomic::write_atomic;

/// `- 14:32 · Chrome: text`; without a source `- 14:32 · text`. Further lines of the text are
/// indented under the item, blank ones stay blank, so the share stays one list item.
pub fn capture_line(text: &str, source_app: Option<&str>, at: DateTime<FixedOffset>) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.trim().lines();
    let first = lines.next().unwrap_or_default().trim_end();
    let source = source_app.map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty());
    let mut out = match source {
        Some(app) => format!("- {} · {app}: {first}", at.format("%H:%M")),
        None => format!("- {} · {first}", at.format("%H:%M")),
    };
    for line in lines {
        out.push('\n');
        let line = line.trim_end();
        if !line.is_empty() {
            out.push_str("  ");
            out.push_str(line);
        }
    }
    out
}

/// Appends `line` to the note at `vault/note_rel` on a line of its own. A missing note is created
/// first with `new_note` (the daily template, filled in, for today's note), its folders too.
/// `before_write` sees the note's new text first, so the caller can mark the save as its own.
pub fn append_capture(vault: &Path, note_rel: &str, line: &str, new_note: impl FnOnce() -> String, before_write: impl FnOnce(&str)) -> io::Result<()> {
    let path = vault.join(note_rel);
    let mut text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            new_note()
        }
        Err(e) => return Err(e),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
    text.push('\n');
    before_write(&text);
    write_atomic(&path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hm: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("2026-12-10T{hm}:00+03:00")).unwrap()
    }

    #[test]
    fn capture_line_has_time_and_source() {
        assert_eq!(capture_line("  ığşçöü İ bağlantısı  ", Some("Chrome"), at("14:32")), "- 14:32 · Chrome: ığşçöü İ bağlantısı");
    }

    #[test]
    fn capture_without_source_omits_it() {
        assert_eq!(capture_line("fikir", None, at("09:05")), "- 09:05 · fikir");
        assert_eq!(capture_line("fikir", Some("  "), at("09:05")), "- 09:05 · fikir", "a blank app name is no name");
        assert_eq!(capture_line("x", Some("Bir\nUygulama"), at("09:05")), "- 09:05 · Bir Uygulama: x", "the name stays on one line");
    }

    #[test]
    fn multiline_share_is_indented() {
        let line = capture_line("başlık\r\nikinci satır\n\nüçüncü\n", Some("Notlar"), at("14:32"));
        assert_eq!(line, "- 14:32 · Notlar: başlık\n  ikinci satır\n\n  üçüncü");
    }

    #[test]
    fn two_shares_into_a_missing_daily_note_keep_both() {
        // Review Focus 5: PLA was closed and today's note did not exist yet
        let tmp = tempfile::tempdir().unwrap();
        let rel = "daily/2026/2026-12-10.md";
        let template = || "# 2026-12-10\n\n## Notlar\n".to_owned();
        append_capture(tmp.path(), rel, &capture_line("ilk", Some("Chrome"), at("14:32")), template, |_| {}).unwrap();
        append_capture(tmp.path(), rel, &capture_line("ikinci", None, at("14:33")), || panic!("the note exists now"), |_| {}).unwrap();
        let text = std::fs::read_to_string(tmp.path().join(rel)).unwrap();
        assert_eq!(text, "# 2026-12-10\n\n## Notlar\n- 14:32 · Chrome: ilk\n- 14:33 · ikinci\n");
    }

    #[test]
    fn capture_appends_after_a_note_without_trailing_newline() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("inbox")).unwrap();
        std::fs::write(tmp.path().join("inbox/Gelen.md"), "eski satır").unwrap();
        append_capture(tmp.path(), "inbox/Gelen.md", "- 10:00 · yeni", String::new, |t| assert!(t.ends_with("yeni\n"))).unwrap();
        assert_eq!(std::fs::read_to_string(tmp.path().join("inbox/Gelen.md")).unwrap(), "eski satır\n- 10:00 · yeni\n");
    }
}
