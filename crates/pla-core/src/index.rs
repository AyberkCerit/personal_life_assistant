//! The note index in `cache.db` (SRS §3.3, M3): titles, aliases and tags, wikilinks with their line,
//! and full-text search. Rebuildable from the vault at any time; it never changes a note.

use std::path::Path;

use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::util::content_hash;

/// A wikilink as written in a note: its normalised target and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Lower-case, `/` separators, without `.md` and without `#heading`.
    pub target: String,
    /// 1-based line number.
    pub line: usize,
    pub line_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedNote {
    pub title: String,
    pub aliases: Vec<String>,
    /// Lower-case, without `#`; nested tags keep their `/`.
    pub tags: Vec<String>,
    pub links: Vec<Link>,
    /// The text without frontmatter, for full-text search.
    pub body: String,
}

/// Lower-case the way note names and tags are compared: `İ` becomes `i` (not `i̇`), the rest as Unicode.
fn fold(s: &str) -> String {
    s.replace('İ', "i").to_lowercase()
}

/// How names and tags are matched: like `fold`, and Turkish `ı` equals `i`, so `Işık`, `ışık` and
/// `ISIK` are one (links final review I2).
pub fn key(s: &str) -> String {
    fold(s).replace('ı', "i")
}

/// The words of `text` as `key` reads them, punctuation dropped (the assistant's and the guard's
/// word matching; search keeps `_` in a word, see `fts_query`).
pub(crate) fn key_words(text: &str) -> Vec<String> {
    split_words(&key(text))
}

/// Like `key_words`, with Turkish diacritics dropped too ("deneyecegim" is "deneyeceğim").
pub(crate) fn loose_words(text: &str) -> Vec<String> {
    split_words(&loose(text))
}

fn split_words(folded: &str) -> Vec<String> {
    folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

/// `key` without the Turkish diacritics FTS5 also drops (ç ğ ş ö ü), for finding the matching line.
pub(crate) fn loose(s: &str) -> String {
    key(s)
        .chars()
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ş' => 's',
            'ö' => 'o',
            'ü' => 'u',
            'â' => 'a',
            'î' => 'i',
            'û' => 'u',
            c => c,
        })
        .collect()
}

/// How a link target or note name is compared: lower-case, `/` separators, no `.md`, no `#heading`.
pub fn normalize_name(name: &str) -> String {
    let name = name.split('#').next().unwrap_or_default().trim().replace('\\', "/");
    key(strip_md(name.trim()).trim())
}

/// `name` without a final `.md` in any case.
pub fn strip_md(name: &str) -> &str {
    match name.len().checked_sub(3) {
        Some(at) if name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(".md") => &name[..at],
        _ => name,
    }
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !list.contains(&item) {
        list.push(item);
    }
}

/// `text` with inline code spans blanked out, so their `#` and `[[` do not count.
fn without_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_code = false;
    for c in line.chars() {
        if c == '`' {
            in_code = !in_code;
            out.push(' ');
        } else {
            out.push(if in_code { ' ' } else { c });
        }
    }
    out
}

fn tags_in(line: &str, out: &mut Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let after_word = i > 0 && (chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '#' | '&' | '/'));
        if chars[i] != '#' || after_word {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < chars.len() && (chars[end].is_alphanumeric() || matches!(chars[end], '_' | '-' | '/')) {
            end += 1;
        }
        let tag: String = chars[start..end].iter().collect::<String>().trim_end_matches('/').to_owned();
        let valid = !tag.is_empty() && !tag.starts_with('/') && !tag.chars().all(|c| c.is_ascii_digit());
        if valid {
            push_unique(out, fold(&tag));
        }
        i = end.max(i + 1);
    }
}

/// Up to `CONTEXT` characters each side of a link: a megabyte line is not stored per link (I5).
const CONTEXT: usize = 100;

fn links_in(line: &str, number: usize, original: &str, out: &mut Vec<Link>) {
    let original: Vec<char> = original.trim_end().chars().collect();
    for link in crate::markdown::wikilinks(line) {
        let inner = link.inner.replace("\\|", "|"); // a pipe escaped in a table
        let target = normalize_name(inner.split('|').next().unwrap_or_default());
        // `![[Not]]` counts as a link too (Obsidian's backlinks list embeds); an image embed
        // resolves to no note, so it never draws an edge or a backlink
        if !target.is_empty() {
            // `line` and `original` have the same characters (code spans are blanked one for one)
            let at = line[..link.start].chars().count();
            let end = at + line[link.start..link.end].chars().count();
            let from = at.saturating_sub(CONTEXT);
            let to = (end + CONTEXT).min(original.len());
            let mut text: String = original[from..to].iter().collect();
            if from > 0 {
                text.insert(0, '…');
            }
            if to < original.len() {
                text.push('…');
            }
            out.push(Link { target, line: number, line_text: text });
        }
    }
}

pub fn parse_note(rel: &str, text: &str) -> ParsedNote {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.lines().collect();
    let title = std::path::Path::new(rel).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let body_start = crate::markdown::frontmatter_end(&lines).unwrap_or(0);
    // FR-EDT-006/007: the same reading as the properties strip; invalid YAML gives none (its lines
    // are still not the body)
    let front = crate::media::read_frontmatter(text);
    let aliases = front.aliases;
    let mut tags: Vec<String> = Vec::new();
    for t in front.tags {
        push_unique(&mut tags, fold(&t));
    }
    let mut links = Vec::new();
    let mut fences = crate::markdown::Fences::default();
    for (i, line) in lines.iter().enumerate().skip(body_start) {
        if fences.is_code(line) {
            continue;
        }
        let plain = without_inline_code(line);
        tags_in(&plain, &mut tags);
        links_in(&plain, i + 1, line, &mut links);
    }
    ParsedNote { title, aliases, tags, links, body: lines[body_start..].join("\n") }
}

// ---------------------------------------------------------------- storage

/// Puts one note into the index, replacing what was there (one transaction).
pub fn index_note(conn: &Connection, rel: &str, text: &str, mtime: i64, size: i64) -> rusqlite::Result<()> {
    let note = parse_note(rel, text);
    let tag_keys: Vec<String> = note.tags.iter().map(|t| key(t)).collect();
    let tx = conn.unchecked_transaction()?;
    delete_rows(&tx, rel)?;
    tx.execute(
        "INSERT INTO note_index (note_path, title, aliases, tags, mtime, size, content_hash, tag_keys) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            rel,
            note.title,
            serde_json::to_string(&note.aliases).expect("strings serialize"),
            serde_json::to_string(&note.tags).expect("strings serialize"),
            mtime,
            size,
            content_hash(text.as_bytes()),
            serde_json::to_string(&tag_keys).expect("strings serialize")
        ],
    )?;
    tx.execute("INSERT INTO note_fts (note_path, title, body) VALUES (?1, ?2, ?3)", params![rel, note.title, note.body])?;
    crate::memory::sync_chunks(&tx, rel, &note.title, &note.body)?; // FR-MEM-002: only changed chunks lose their vector
    for link in &note.links {
        tx.execute(
            "INSERT INTO link (source_path, target_path, line_text, line) VALUES (?1, ?2, ?3, ?4)",
            params![rel, link.target, link.line_text, link.line as i64],
        )?;
    }
    tx.commit()
}

fn delete_rows(conn: &Connection, rel: &str) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM note_index WHERE note_path = ?1", [rel])?;
    conn.execute("DELETE FROM note_fts WHERE note_path = ?1", [rel])?;
    conn.execute("DELETE FROM link WHERE source_path = ?1", [rel])?;
    Ok(())
}

pub fn remove_note(conn: &Connection, rel: &str) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    delete_rows(&tx, rel)?;
    crate::memory::drop_chunks(&tx, rel)?;
    tx.commit()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    /// Not UTF-8 or not readable: left out of the index.
    pub unreadable: usize,
}

/// Every `.md` file of the vault outside hidden folders, as `/`-separated relative paths. Links and
/// junctions are not followed.
fn markdown_files(root: &Path) -> Vec<String> {
    let notes = crate::vault::walk_vault(root).filter(|e| !e.is_dir && crate::vault::is_note_name(&e.rel));
    let mut out: Vec<String> = notes.map(|e| e.rel).collect();
    out.sort();
    out
}

/// A note for `target` straight from the disk, for when the index does not know it yet (at the
/// first open, during a long sync, or a note made a moment ago): path, then name; shortest wins.
pub fn find_on_disk(root: &Path, target: &str) -> Option<String> {
    let wanted = normalize_name(target);
    let name = wanted.rsplit('/').next().unwrap_or_default().to_owned();
    if wanted.is_empty() {
        return None;
    }
    let files = markdown_files(root);
    let shortest = |hits: Vec<&String>| hits.into_iter().min_by_key(|p| (p.len(), (*p).clone())).cloned();
    shortest(files.iter().filter(|p| normalize_name(p) == wanted).collect())
        .or_else(|| shortest(files.iter().filter(|p| normalize_name(p).rsplit('/').next() == Some(name.as_str()) && !wanted.contains('/')).collect()))
}

fn stamp(meta: &std::fs::Metadata) -> (i64, i64) {
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
    (mtime, meta.len() as i64)
}

enum Refresh {
    Indexed,
    Unchanged,
    Removed,
    Unreadable,
}

/// Re-reads one note if its size, time or content changed; removes it when it is gone or unreadable.
fn refresh(conn: &Connection, root: &Path, rel: &str, known: Option<(i64, i64, String)>) -> rusqlite::Result<Refresh> {
    let path = root.join(rel);
    let Ok(meta) = std::fs::metadata(&path).map_err(drop).and_then(|m| if m.is_file() { Ok(m) } else { Err(()) }) else {
        if known.is_some() {
            remove_note(conn, rel)?;
            return Ok(Refresh::Removed);
        }
        return Ok(Refresh::Unchanged);
    };
    let (mtime, size) = stamp(&meta);
    if known.as_ref().is_some_and(|(m, s, _)| *m == mtime && *s == size) {
        return Ok(Refresh::Unchanged);
    }
    let Ok(text) = std::fs::read(&path).map_err(drop).and_then(|b| String::from_utf8(b).map_err(drop)) else {
        if known.is_some() {
            remove_note(conn, rel)?;
        }
        return Ok(Refresh::Unreadable);
    };
    // size -1: a migration asks for the note to be parsed again though its text is the same
    if known.as_ref().is_some_and(|(_, size, hash)| *size >= 0 && *hash == content_hash(text.as_bytes())) {
        conn.execute("UPDATE note_index SET mtime = ?2, size = ?3 WHERE note_path = ?1", params![rel, mtime, size])?;
        return Ok(Refresh::Unchanged);
    }
    index_note(conn, rel, &text, mtime, size)?;
    Ok(Refresh::Indexed)
}

fn known_stamp(conn: &Connection, rel: &str) -> rusqlite::Result<Option<(i64, i64, String)>> {
    conn.query_row("SELECT mtime, size, content_hash FROM note_index WHERE note_path = ?1", [rel], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()
}

/// At vault open: re-reads what changed since the last run and drops what is gone (Review Focus 3).
pub fn sync_vault(conn: &Connection, root: &Path) -> rusqlite::Result<SyncReport> {
    sync_vault_until(conn, root, &AtomicBool::new(false))
}

/// `sync_vault` that stops between two notes once `stop` is set (a vault switch must not wait, I4).
pub fn sync_vault_until(conn: &Connection, root: &Path, stop: &AtomicBool) -> rusqlite::Result<SyncReport> {
    sync_vault_changes(conn, root, stop).map(|(report, _)| report)
}

/// `sync_vault_until` that also names the notes whose index changed (re-read, gone, or no longer
/// readable): the phone's rescan on resume treats them as watcher events it missed (MOB-VLT-008).
pub fn sync_vault_changes(conn: &Connection, root: &Path, stop: &AtomicBool) -> rusqlite::Result<(SyncReport, Vec<String>)> {
    let mut report = SyncReport::default();
    let mut changed = Vec::new();
    if stop.load(Ordering::SeqCst) {
        return Ok((report, changed));
    }
    let files = markdown_files(root);
    let indexed: Vec<String> = conn.prepare("SELECT note_path FROM note_index")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for gone in indexed.iter().filter(|p| files.binary_search(p).is_err()) {
        remove_note(conn, gone)?;
        report.removed += 1;
        changed.push(gone.clone());
    }
    for rel in &files {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let known = known_stamp(conn, rel)?;
        let was_known = known.is_some();
        match refresh(conn, root, rel, known)? {
            Refresh::Indexed => report.indexed += 1,
            Refresh::Unchanged => {
                report.unchanged += 1;
                continue;
            }
            Refresh::Removed => report.removed += 1,
            Refresh::Unreadable => {
                report.unreadable += 1;
                if !was_known {
                    continue;
                }
            }
        }
        changed.push(rel.clone());
    }
    Ok((report, changed))
}

/// A watcher event for one path: re-index, or remove when it is gone. Returns whether the index changed.
pub fn touch(conn: &Connection, root: &Path, rel: &str) -> rusqlite::Result<bool> {
    if crate::vault::is_hidden_rel(rel) || !crate::vault::is_note_name(rel) {
        return Ok(false);
    }
    Ok(matches!(refresh(conn, root, rel, known_stamp(conn, rel)?)?, Refresh::Indexed | Refresh::Removed))
}

// ---------------------------------------------------------------- queries

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchHit {
    pub note_path: String,
    pub title: String,
    /// Matched words between U+0002 and U+0003; plain text otherwise (Review Focus 5).
    pub snippet: String,
    /// The first line holding a searched word, to select when the note opens.
    pub line_text: Option<String>,
    /// Nothing matched what was typed: this is a near word's result, and the list says so.
    pub similar: bool,
}

/// User text as an FTS5 query: every word quoted (so no operator survives), the last one a prefix.
fn fts_query(text: &str) -> Option<String> {
    all_of(&typed_words(text).into_iter().map(|w| vec![w]).collect::<Vec<_>>())
}

fn typed_words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(fold).collect()
}

/// Every group must match, by any of its words; the words of the last group are prefixes.
fn all_of(groups: &[Vec<String>]) -> Option<String> {
    let last = groups.len().checked_sub(1)?;
    let groups: Vec<String> = groups
        .iter()
        .enumerate()
        .map(|(n, words)| {
            let star = if n == last { "*" } else { "" };
            let variants: Vec<String> = words.iter().flat_map(|w| i_variants(w)).map(|v| format!("\"{}\"{star}", v.replace('"', "\"\""))).collect();
            format!("({})", variants.join(" OR "))
        })
        .collect();
    Some(groups.join(" AND "))
}

/// B-16: the typed words with, beside each of five letters or more, the title words one typo from
/// it; `None` when there is none. Titles only, so it stays quick in a large vault. The near words
/// come back loosely folded too, for finding the line to select.
fn near_query(conn: &Connection, text: &str) -> rusqlite::Result<Option<(String, Vec<String>)>> {
    let typed = typed_words(text);
    let long: Vec<(usize, Vec<char>)> =
        typed.iter().enumerate().map(|(n, w)| (n, loose(w).chars().collect::<Vec<_>>())).filter(|(_, w)| forgives_a_typo(w)).collect();
    if long.is_empty() {
        return Ok(None);
    }
    let mut titles = std::collections::BTreeSet::new();
    let mut st = conn.prepare("SELECT title FROM note_index")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        titles.extend(typed_words(&r.get::<_, String>(0)?));
    }
    let mut groups: Vec<Vec<String>> = typed.iter().map(|w| vec![w.clone()]).collect();
    let mut near = Vec::new();
    for title in titles {
        let letters: Vec<char> = loose(&title).chars().collect();
        for (n, word) in &long {
            // a handful is plenty, and keeps the query short
            if groups[*n].len() <= 8 && one_typo(word, &letters) {
                groups[*n].push(title.clone());
                near.push(letters.iter().collect());
            }
        }
    }
    Ok(if near.is_empty() { None } else { all_of(&groups).map(|q| (q, near)) })
}

/// The spellings of `word` with each `i` or `ı` either way: FTS5 keeps `ı` apart from `i`, but a
/// Turkish word may be written with an `I` that folds to `i` (`Işık` → `işık`). At most 16.
fn i_variants(word: &str) -> Vec<String> {
    let positions: Vec<usize> = word.char_indices().filter(|(_, c)| matches!(c, 'i' | 'ı')).map(|(i, _)| i).take(4).collect();
    let mut out: Vec<String> = Vec::new();
    for mask in 0..(1u32 << positions.len()) {
        let mut v = String::with_capacity(word.len());
        for (i, c) in word.char_indices() {
            match positions.iter().position(|p| *p == i) {
                Some(bit) => v.push(if mask & (1 << bit) == 0 { 'i' } else { 'ı' }),
                None => v.push(c),
            }
        }
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// SQL that is true when `folder` is the note's folder or one above it (no LIKE wildcards involved).
const IN_FOLDER: &str = "(?2 IS NULL OR substr(n.note_path, 1, length(?2) + 1) = ?2 || '/')";
const HAS_TAG: &str = "(?3 IS NULL OR EXISTS (SELECT 1 FROM json_each(n.tag_keys) WHERE value = ?3 OR substr(value, 1, length(?3) + 1) = ?3 || '/'))";

/// A note's text for the assistant's context (FR-MEM-009).
#[derive(Debug, Clone, PartialEq)]
pub struct NoteText {
    pub note_path: String,
    pub title: String,
    pub body: String,
    /// Last change, milliseconds since the epoch.
    pub mtime: i64,
}

/// Words that say nothing about what is asked (Turkish and English question words and fillers).
const STOPWORDS: &[&str] = &[
    "ben", "bana", "beni", "benim", "bir", "bu", "şu", "ve", "ile", "için", "ama", "gibi", "kadar", "daha", "çok", "mi", "mı", "mu", "mü", "ne", "neler",
    "nedir", "nasıl", "neden", "niye", "hangi", "kaç", "var", "yok", "olan", "oldu", "olarak", "da", "de", "ki", "the", "and", "for", "what", "which", "how",
    "why", "when", "where", "who", "did", "does", "was", "were", "are", "have", "has", "with", "about", "from", "that", "this", "you", "your", "my", "me",
    "can", "will",
];

/// The question's words for retrieval: folded, at least three letters, no filler words.
fn retrieval_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.split(|c: char| !(c.is_alphanumeric() || c == '_')).map(fold) {
        if w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// An FTS5 query matching any of the question's words (Turkish i/ı either way, as a prefix).
pub(crate) fn or_query(question: &str) -> Option<String> {
    let words = retrieval_words(question);
    if words.is_empty() {
        return None;
    }
    Some(
        words
            .iter()
            .map(|w| {
                let variants: Vec<String> = i_variants(w).into_iter().map(|v| format!("\"{}\"*", v.replace('"', "\"\""))).collect();
                format!("({})", variants.join(" OR "))
            })
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

/// FR-MEM-005 (keyword half): notes sharing any of the question's words, best first. Unlike
/// `search`, a note does not need every word (a question is not a search box).
pub fn retrieve(conn: &Connection, question: &str, limit: usize) -> rusqlite::Result<Vec<NoteText>> {
    let Some(query) = or_query(question) else { return Ok(Vec::new()) };
    conn.prepare(
        "SELECT f.note_path, n.title, f.body, n.mtime FROM note_fts f JOIN note_index n ON n.note_path = f.note_path
         WHERE note_fts MATCH ?1 ORDER BY bm25(note_fts, 0.0, 8.0, 1.0) LIMIT ?2",
    )?
    .query_map(params![query, limit as i64], |r| Ok(NoteText { note_path: r.get(0)?, title: r.get(1)?, body: r.get(2)?, mtime: r.get(3)? }))?
    .collect()
}

/// FR-MEM-009: the notes changed since `since_ms` (milliseconds since the epoch), newest first.
pub fn recent(conn: &Connection, since_ms: i64, limit: usize) -> rusqlite::Result<Vec<NoteText>> {
    conn.prepare(
        "SELECT n.note_path, n.title, f.body, n.mtime FROM note_index n JOIN note_fts f ON f.note_path = n.note_path
         WHERE n.mtime >= ?1 ORDER BY n.mtime DESC LIMIT ?2",
    )?
    .query_map(params![since_ms, limit as i64], |r| Ok(NoteText { note_path: r.get(0)?, title: r.get(1)?, body: r.get(2)?, mtime: r.get(3)? }))?
    .collect()
}

/// FR-EDT-014/015: ranked full-text results; `folder` and `tag` narrow them. A tag alone lists its notes.
pub fn search(conn: &Connection, text: &str, folder: Option<&str>, tag: Option<&str>, limit: usize) -> rusqlite::Result<Vec<SearchHit>> {
    let folder = folder.map(|f| f.trim_matches('/').to_owned()).filter(|f| !f.is_empty());
    let tag = tag.map(|t| key(t.trim().trim_start_matches('#'))).filter(|t| !t.is_empty());
    let mut words: Vec<String> = text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(loose).collect();
    let matching = |query: &str| -> rusqlite::Result<Vec<(String, String, String, String)>> {
        conn.prepare(&format!(
            "SELECT f.note_path, n.title, snippet(note_fts, 2, char(2), char(3), '…', 12), f.body
                 FROM note_fts f JOIN note_index n ON n.note_path = f.note_path
                 WHERE note_fts MATCH ?1 AND {IN_FOLDER} AND {HAS_TAG}
                 ORDER BY bm25(note_fts, 0.0, 8.0, 1.0) LIMIT ?4"
        ))?
        .query_map(params![query, folder, tag, limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect()
    };
    let mut similar = false;
    let rows: Vec<(String, String, String, String)> = match fts_query(text) {
        Some(query) => {
            let mut rows = matching(&query)?;
            // The index already drops the Turkish dots; what is left to forgive is a typo.
            if rows.is_empty() {
                if let Some((query, near)) = near_query(conn, text)? {
                    rows = matching(&query)?;
                    similar = !rows.is_empty();
                    words.extend(near);
                }
            }
            rows
        }
        None if tag.is_some() || folder.is_some() => conn
            .prepare(&format!(
                "SELECT n.note_path, n.title, substr(f.body, 1, 120), f.body
                 FROM note_index n JOIN note_fts f ON f.note_path = n.note_path
                 WHERE ?1 IS NULL AND {IN_FOLDER} AND {HAS_TAG} ORDER BY n.mtime DESC LIMIT ?4"
            ))?
            .query_map(params![None::<String>, folder, tag, limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?,
        None => Vec::new(),
    };
    // The line to select: one holding a word that starts like a searched one (M2), loosely compared.
    let matches_line = |l: &str| {
        l.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(loose).any(|w| words.iter().any(|q| w.starts_with(q.as_str())))
    };
    Ok(rows
        .into_iter()
        .map(|(note_path, title, snippet, body)| {
            let line_text = body.lines().find(|l| matches_line(l)).map(str::to_owned);
            SearchHit { note_path, title, snippet, line_text, similar }
        })
        .collect())
}

/// A note as links and quick open see it: path, title, aliases, last change.
type Name = (String, String, Vec<String>, i64);

fn names(conn: &Connection) -> rusqlite::Result<Vec<Name>> {
    conn.prepare("SELECT note_path, title, aliases, mtime FROM note_index")?
        .query_map([], |r| {
            let aliases: String = r.get(2)?;
            Ok((r.get(0)?, r.get(1)?, serde_json::from_str(&aliases).unwrap_or_default(), r.get(3)?))
        })?
        .collect()
}

/// The folder part of a vault path, `""` at the root.
fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Among several notes of one name: the one in the linking note's folder (Obsidian resolves a link
/// from the note it is in), else the shortest path, then the first by path.
fn closest<'a>(paths: impl IntoIterator<Item = &'a str>, from: Option<&str>) -> Option<&'a str> {
    let here = from.map(folder_of);
    paths.into_iter().min_by_key(|p| (here != Some(folder_of(p)), p.len(), *p))
}

/// FR-EDT-008: like Obsidian, the exact vault path first, then the file name, then an alias; among
/// several notes of one name the one next to `from` (the linking note), else the shortest path.
pub fn resolve_link(conn: &Connection, target: &str, from: Option<&str>) -> rusqlite::Result<Option<String>> {
    let target = normalize_name(target);
    if target.is_empty() {
        return Ok(None);
    }
    let all = names(conn)?;
    let pick = |hits: Vec<&String>| closest(hits.into_iter().map(String::as_str), from).map(str::to_owned);
    if let Some(p) = pick(all.iter().map(|n| &n.0).filter(|p| normalize_name(p) == target).collect()) {
        return Ok(Some(p));
    }
    if let Some(p) = pick(all.iter().filter(|n| key(&n.1) == target).map(|n| &n.0).collect()) {
        return Ok(Some(p));
    }
    Ok(pick(all.iter().filter(|n| n.2.iter().any(|a| key(a) == target)).map(|n| &n.0).collect()))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Backlink {
    pub source_path: String,
    pub source_title: String,
    pub line: usize,
    pub line_text: String,
}

/// FR-EDT-011: every line of another note whose link resolves to `rel`.
pub fn backlinks(conn: &Connection, rel: &str) -> rusqlite::Result<Vec<Backlink>> {
    let Some((_, title, aliases, _)) = names(conn)?.into_iter().find(|n| n.0 == rel) else { return Ok(Vec::new()) };
    let mut candidates = vec![normalize_name(rel), key(&title)];
    candidates.extend(aliases.iter().map(|a| key(a)));
    let mut out = Vec::new();
    // a name resolves the same from every note of one folder
    let mut resolved: std::collections::HashMap<(String, String), Option<String>> = std::collections::HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT l.source_path, COALESCE(n.title, ''), l.line, COALESCE(l.line_text, ''), l.target_path
         FROM link l LEFT JOIN note_index n ON n.note_path = l.source_path
         WHERE l.target_path = ?1 AND l.source_path <> ?2 ORDER BY l.source_path, l.line",
    )?;
    for name in candidates.iter().collect::<std::collections::BTreeSet<_>>() {
        let rows = stmt.query_map(params![name, rel], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
        })?;
        for row in rows {
            let (source_path, source_title, line, line_text, target) = row?;
            let at = (target, folder_of(&source_path).to_owned());
            let goes_to = match resolved.get(&at) {
                Some(p) => p.clone(),
                None => {
                    let p = resolve_link(conn, &at.0, Some(&source_path))?;
                    resolved.insert(at, p.clone());
                    p
                }
            };
            if goes_to.as_deref() == Some(rel) {
                out.push(Backlink { source_path, source_title, line: line as usize, line_text });
            }
        }
    }
    out.sort_by(|a, b| (a.source_path.as_str(), a.line).cmp(&(b.source_path.as_str(), b.line)));
    out.dedup();
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphNode {
    pub path: String,
    pub title: String,
}

/// The whole vault as the graph view draws it: every note, and one edge per pair of notes that link
/// each other (either way), as indexes into `nodes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<(usize, usize)>,
}

/// Resolves many links from one read of the names, the way `resolve_link` does one: path, then
/// title, then alias; a tie goes to the linking note's folder, then the shortest path.
struct Resolver {
    /// Sorted by path; the indexes below point into it.
    names: Vec<Name>,
    /// Every note of each name; `resolve` picks among them for the linking note.
    by_path: std::collections::HashMap<String, Vec<usize>>,
    by_title: std::collections::HashMap<String, Vec<usize>>,
    by_alias: std::collections::HashMap<String, Vec<usize>>,
    index_of: std::collections::HashMap<String, usize>,
}

impl Resolver {
    fn new(conn: &Connection) -> rusqlite::Result<Self> {
        use std::collections::HashMap;
        let mut names = names(conn)?;
        names.sort_by(|a, b| a.0.cmp(&b.0));
        let mut by_path: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_alias: HashMap<String, Vec<usize>> = HashMap::new();
        let put = |map: &mut HashMap<String, Vec<usize>>, k: String, i: usize| {
            let hits = map.entry(k).or_default();
            if !hits.contains(&i) {
                hits.push(i);
            }
        };
        for (i, (path, title, aliases, _)) in names.iter().enumerate() {
            put(&mut by_path, normalize_name(path), i);
            put(&mut by_title, key(title), i);
            for alias in aliases {
                put(&mut by_alias, key(alias), i);
            }
        }
        let index_of = names.iter().enumerate().map(|(i, n)| (n.0.clone(), i)).collect();
        Ok(Self { names, by_path, by_title, by_alias, index_of })
    }

    /// The note a stored (already normalised) link target in note `from` goes to.
    fn resolve(&self, target: &str, from: Option<&str>) -> Option<usize> {
        let hits = self.by_path.get(target).or_else(|| self.by_title.get(target)).or_else(|| self.by_alias.get(target))?;
        let best = closest(hits.iter().map(|&i| self.names[i].0.as_str()), from)?;
        self.index_of.get(best).copied()
    }

    /// The notes `i` links to and, with `incoming`, the notes linking to it; each once, without `i`.
    fn linked(&self, conn: &Connection, i: usize, incoming: bool) -> rusqlite::Result<std::collections::BTreeSet<usize>> {
        let (path, title, aliases, _) = &self.names[i];
        let mut out = std::collections::BTreeSet::new();
        let targets: Vec<String> =
            conn.prepare("SELECT DISTINCT target_path FROM link WHERE source_path = ?1")?.query_map([path], |r| r.get(0))?.collect::<Result<_, _>>()?;
        out.extend(targets.iter().filter_map(|t| self.resolve(t, Some(path))));
        // a link to this note is written as its path, title or an alias
        let mut written: std::collections::BTreeSet<String> = [normalize_name(path), key(title)].into();
        written.extend(aliases.iter().map(|a| key(a)));
        let mut stmt = conn.prepare("SELECT DISTINCT source_path FROM link WHERE target_path = ?1")?;
        for name in written.iter().filter(|_| incoming) {
            for source in stmt.query_map([name], |r| r.get::<_, String>(0))? {
                let source = source?;
                if self.resolve(name, Some(&source)) == Some(i) {
                    out.extend(self.index_of.get(&source).copied()); // not when the name leads that note to a namesake
                }
            }
        }
        out.remove(&i);
        Ok(out)
    }
}

/// Every note with the links between them, each link resolved like `resolve_link`. Links to notes
/// that do not exist yet and notes linking themselves are left out.
pub fn graph(conn: &Connection) -> rusqlite::Result<Graph> {
    let r = Resolver::new(conn)?;
    let mut edges = std::collections::BTreeSet::new();
    let mut stmt = conn.prepare("SELECT DISTINCT source_path, target_path FROM link")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (source, target) = row?;
        let Some(&from) = r.index_of.get(&source) else { continue };
        let Some(to) = r.resolve(&target, Some(&source)) else { continue };
        if from != to {
            edges.insert((from.min(to), from.max(to)));
        }
    }
    let nodes = r.names.into_iter().map(|(path, title, _, _)| GraphNode { path, title }).collect();
    Ok(Graph { nodes, edges: edges.into_iter().collect() })
}

/// For each of `paths`, the notes it links to and, with `incoming`, the notes linking to it (sorted,
/// without itself); a path the index does not know has none.
pub fn linked_notes(conn: &Connection, paths: &[&str], incoming: bool) -> rusqlite::Result<Vec<Vec<String>>> {
    let r = Resolver::new(conn)?;
    paths
        .iter()
        .map(|p| match r.index_of.get(*p) {
            Some(&i) => Ok(r.linked(conn, i, incoming)?.into_iter().map(|j| r.names[j].0.clone()).collect()),
            None => Ok(Vec::new()),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuickHit {
    pub note_path: String,
    pub title: String,
    /// The alias that matched, when it was an alias.
    pub alias: Option<String>,
    /// Matched only with Turkish letters folded or with a typo forgiven.
    pub similar: bool,
}

/// Whether `a` is `b` with at most one typo: a letter added, left out, changed, or two swapped.
fn one_typo(a: &[char], b: &[char]) -> bool {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    if long.len() - short.len() > 1 {
        return false;
    }
    let Some(i) = (0..short.len()).find(|&i| long[i] != short[i]) else { return true };
    if long.len() > short.len() {
        return long[i + 1..] == short[i..];
    }
    long[i + 1..] == short[i + 1..] || (i + 1 < long.len() && long[i] == short[i + 1] && long[i + 1] == short[i] && long[i + 2..] == short[i + 2..])
}

/// A word long enough that one wrong letter still says which word was meant (five letters or more).
fn forgives_a_typo(word: &[char]) -> bool {
    word.iter().filter(|c| c.is_alphabetic()).count() >= 5
}

/// How well `query` matches `name`: starts with it, contains it, or has its letters in order.
fn fuzzy(query: &str, name: &str) -> Option<f64> {
    if name.starts_with(query) {
        return Some(3.0 + query.len() as f64 / name.len().max(1) as f64);
    }
    if name.contains(query) {
        return Some(2.0 + query.len() as f64 / name.len().max(1) as f64);
    }
    let mut letters = name.chars();
    query.chars().all(|q| letters.any(|c| c == q)).then(|| 1.0 + query.chars().count() as f64 / name.chars().count().max(1) as f64)
}

/// FR-EDT-005: notes by title, alias or path; with nothing typed, the latest changed.
pub fn quick_open(conn: &Connection, text: &str, limit: usize) -> rusqlite::Result<Vec<QuickHit>> {
    let query = fold(text.trim());
    let mut all = names(conn)?;
    if query.is_empty() {
        all.sort_by(|a, b| b.3.cmp(&a.3).then(a.0.cmp(&b.0)));
        return Ok(all.into_iter().take(limit).map(|(note_path, title, _, _)| QuickHit { note_path, title, alias: None, similar: false }).collect());
    }
    let mut scored = by_name(&all, |name| fuzzy(&query, &fold(name)));
    let similar = scored.is_empty();
    if similar {
        let folded = loose(&query);
        scored = by_name(&all, |name| fuzzy(&folded, &loose(name)));
    }
    if scored.is_empty() {
        scored = by_name(&all, typo_score(&query));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.note_path.len().cmp(&b.1.note_path.len())).then(a.1.note_path.cmp(&b.1.note_path)));
    Ok(scored.into_iter().take(limit).map(|(_, h)| QuickHit { similar, ..h }).collect())
}

/// Each note's best score by its title, an alias or its path.
fn by_name(all: &[Name], score: impl Fn(&str) -> Option<f64>) -> Vec<(f64, QuickHit)> {
    all.iter()
        .filter_map(|(note_path, title, aliases, _)| {
            let by_title = score(title).map(|s| (s, None));
            let by_alias = aliases.iter().filter_map(|a| score(a).map(|s| (s * 0.95, Some(a.clone())))).max_by(|a, b| a.0.total_cmp(&b.0));
            let by_path = score(note_path).map(|s| (s * 0.8, None));
            let (score, alias) = [by_title, by_alias, by_path].into_iter().flatten().max_by(|a, b| a.0.total_cmp(&b.0))?;
            Some((score, QuickHit { note_path: note_path.clone(), title: title.clone(), alias, similar: false }))
        })
        .collect()
}

/// A name holding every typed word, allowing each word of five letters or more one typo.
fn typo_score(query: &str) -> impl Fn(&str) -> Option<f64> {
    let typed: Vec<Vec<char>> = loose_words(query).iter().map(|w| w.chars().collect()).collect();
    let usable = typed.iter().any(|w| forgives_a_typo(w));
    move |name| {
        if !usable {
            return None;
        }
        let name = loose(name);
        let words: Vec<Vec<char>> = split_words(&name).iter().map(|w| w.chars().collect()).collect();
        typed.iter().all(|q| name.contains(&q.iter().collect::<String>()) || forgives_a_typo(q) && words.iter().any(|w| one_typo(q, w))).then_some(1.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagCount {
    pub tag: String,
    pub count: usize,
}

/// FR-EDT-012: every tag with the number of notes that carry it, alphabetical.
pub fn list_tags(conn: &Connection) -> rusqlite::Result<Vec<TagCount>> {
    // Counted by key, shown as first written (`#Işık` and `#ışık` are one tag).
    let mut counts: std::collections::BTreeMap<String, (String, usize)> = std::collections::BTreeMap::new();
    let lists: Vec<String> = conn.prepare("SELECT tags FROM note_index ORDER BY note_path")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    for list in lists {
        let mut seen = std::collections::BTreeSet::new();
        for tag in serde_json::from_str::<Vec<String>>(&list).unwrap_or_default() {
            let k = key(&tag);
            if seen.insert(k.clone()) {
                counts.entry(k).or_insert_with(|| (tag, 0)).1 += 1;
            }
        }
    }
    Ok(counts.into_values().map(|(tag, count)| TagCount { tag, count }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_compared_without_case_extension_or_heading() {
        assert_eq!(normalize_name("Projeler\\PLA Planı.md#Hedefler"), "projeler/pla plani");
        assert_eq!(normalize_name("  Günlük  "), "günlük");
        assert_eq!(normalize_name("İstanbul"), "istanbul", "Turkish capitals lower-case like Obsidian's search");
    }

    #[test]
    fn titles_aliases_and_tags_come_from_the_file_name_and_frontmatter() {
        // FR-EDT-006/012
        let text = "---\naliases: [PLA, Asistan]\ntags:\n  - Proje\n  - proje/pla\n---\n# Başlık\n\nBugün #Çalışma ve #proje/pla notları. Renk #ff0000 değil, #123 de değil.\n";
        let n = parse_note("notes/Kişisel Asistan.md", text);
        assert_eq!(n.title, "Kişisel Asistan");
        assert_eq!(n.aliases, vec!["PLA", "Asistan"]);
        assert_eq!(n.tags, vec!["proje", "proje/pla", "çalışma", "ff0000"]);
        assert!(n.body.starts_with("# Başlık"), "frontmatter is not searched");
        let scalar = parse_note("a.md", "---\ntags: tek\naliases: Bir İsim\n---\nmetin");
        assert_eq!((scalar.tags, scalar.aliases), (vec!["tek".to_owned()], vec!["Bir İsim".to_owned()]));
    }

    #[test]
    fn broken_frontmatter_counts_as_none() {
        // FR-EDT-007
        let n = parse_note("a.md", "---\ntags: [açık\nbitmedi\n");
        assert!(n.tags.is_empty());
        assert!(n.body.starts_with("---"), "the whole text stays searchable");
    }

    #[test]
    fn tags_in_code_and_headings_are_not_tags() {
        let n = parse_note("a.md", "# Başlık\n## Alt\n`#kod` içinde\n```\n#blok\n```\nmetin#bitişik ve (#parantez)\n");
        assert_eq!(n.tags, vec!["parantez"]);
    }

    #[test]
    fn wikilinks_and_embeds_are_found_with_their_line() {
        // FR-EDT-008
        let text =
            "İlk satır [[Proje Planı]] ve [[notes/Fikirler|fikirler]].\n\n![[resim.png]] ![[Toplantı]]\nBaşlığa [[Günlük#Sabah]] ve [[ boş ]] ile [[]].\n";
        let n = parse_note("a.md", text);
        let found: Vec<(&str, usize)> = n.links.iter().map(|l| (l.target.as_str(), l.line)).collect();
        assert_eq!(found, vec![("proje plani", 1), ("notes/fikirler", 1), ("resim.png", 3), ("toplanti", 3), ("günlük", 4), ("boş", 4)]);
        assert_eq!(n.links[0].line_text, "İlk satır [[Proje Planı]] ve [[notes/Fikirler|fikirler]].");
    }

    fn db() -> (tempfile::TempDir, Connection) {
        let tmp = tempfile::tempdir().unwrap();
        let conn = crate::db::open_databases(&tmp.path().join(".data")).unwrap().cache;
        (tmp, conn)
    }

    fn put(conn: &Connection, rel: &str, text: &str) {
        index_note(conn, rel, text, 1, text.len() as i64).unwrap();
    }

    #[test]
    fn search_finds_turkish_words_ranks_titles_and_marks_snippets() {
        // FR-EDT-014, Review Focus 4/5
        let (_t, conn) = db();
        put(&conn, "notes/Dişçi.md", "Kontrol randevusu.");
        put(&conn, "daily/2026-10-05.md", "Sabah koşu.\nYarın Dişçi randevusu var <b>kalın</b>.\nAkşam kitap.");
        put(&conn, "notes/Başka.md", "Hiç ilgisi yok.");
        let hits = search(&conn, "dişçi", None, None, 20).unwrap();
        assert_eq!(hits.iter().map(|h| h.note_path.as_str()).collect::<Vec<_>>(), vec!["notes/Dişçi.md", "daily/2026-10-05.md"], "a title match ranks first");
        let daily = &hits[1];
        assert!(daily.snippet.contains("\u{2}Dişçi\u{3}"), "{:?}", daily.snippet);
        assert!(daily.snippet.contains("<b>kalın</b>"), "markup stays text; the UI never renders it as HTML");
        assert_eq!(daily.line_text.as_deref(), Some("Yarın Dişçi randevusu var <b>kalın</b>."), "the line to select on open");
        assert_eq!(search(&conn, "randev", None, None, 20).unwrap().len(), 2, "the last word is a prefix");
        assert_eq!(search(&conn, "dişçi kitap", None, None, 20).unwrap().len(), 1, "all words must match");
        assert!(search(&conn, "   ", None, None, 20).unwrap().is_empty());
    }

    #[test]
    fn a_search_that_finds_nothing_shows_what_is_close() {
        // User test finding B-16: "butce", "amac" and "toplanrı"
        let (_t, conn) = db();
        put(&conn, "notes/Bütçe planı.md", "Aylık harcama.");
        put(&conn, "notes/Toplantı notu.md", "Amaç belli. toplantı yarın.");
        put(&conn, "notes/Kedi.md", "Kedi maması.");
        let paths = |hits: &[SearchHit]| hits.iter().map(|h| h.note_path.clone()).collect::<Vec<_>>();
        // the full-text index drops the Turkish dots itself
        for q in ["butce", "amac"] {
            let hits = search(&conn, q, None, None, 20).unwrap();
            assert!(hits.len() == 1 && !hits[0].similar, "{q}: {:?}", paths(&hits));
        }
        let hits = search(&conn, "toplanrı", None, None, 20).unwrap();
        assert_eq!(paths(&hits), ["notes/Toplantı notu.md"]);
        assert!(hits[0].similar);
        assert_eq!(hits[0].line_text.as_deref(), Some("Amaç belli. toplantı yarın."), "the line holding the near word");
        for q in ["butxe planı", "bütce plnı notu", "toplantıı", "tolpantı"] {
            let found = search(&conn, q, None, None, 20).unwrap();
            assert_eq!(found.is_empty(), q == "bütce plnı notu", "{q}: a short word takes no typo, {:?}", paths(&found));
        }
        assert!(search(&conn, "kedy", None, None, 20).unwrap().is_empty(), "under five letters");
        assert!(search(&conn, "toplxnrı", None, None, 20).unwrap().is_empty(), "two typos");
        assert!(search(&conn, "toplanrı", Some("daily"), None, 20).unwrap().is_empty(), "the filters hold");
    }

    #[test]
    fn quick_open_folds_turkish_letters_and_forgives_one_typo() {
        // User test finding B-16: the switcher did not find "Bütçe" for "butce"
        let (_t, conn) = db();
        put(&conn, "notes/Yıllık Bütçe.md", "x");
        put(&conn, "notes/Toplantı.md", "---\naliases: [Amaç listesi]\n---\nx");
        let found = |q: &str| quick_open(&conn, q, 10).unwrap().into_iter().map(|h| (h.title, h.similar)).collect::<Vec<_>>();
        assert_eq!(found("bütçe"), [("Yıllık Bütçe".to_owned(), false)]);
        assert_eq!(found("butce"), [("Yıllık Bütçe".to_owned(), true)]);
        assert_eq!(found("yilik butce"), [("Yıllık Bütçe".to_owned(), true)], "one typo in a word of five letters");
        assert_eq!(found("amac"), [("Toplantı".to_owned(), true)]);
        assert_eq!(found("toplanrı"), [("Toplantı".to_owned(), true)]);
        assert!(found("zzzzzz").is_empty());
    }

    /// NFR: the second and third try must stay quick in a large vault.
    #[test]
    fn a_typo_in_ten_thousand_notes_answers_quickly() {
        let (_t, conn) = db();
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..10_000 {
            let title = format!("Kayıt {i} konu{i} toplantısı");
            tx.execute(
                "INSERT INTO note_index (note_path, title, aliases, tags, mtime, size, content_hash, tag_keys) VALUES (?1, ?2, '[]', '[]', 1, 1, '', '[]')",
                params![format!("notes/{title}.md"), title],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO note_fts (note_path, title, body) VALUES (?1, ?2, ?3)",
                params![format!("notes/{title}.md"), title, "Bugün bütçe ve amaç konuşuldu, yarın devam. ".repeat(20)],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let time = |what: &str, run: &dyn Fn() -> usize| {
            let start = std::time::Instant::now();
            let found = run();
            println!("{what}: {found} hits in {:?}", start.elapsed());
            (found, start.elapsed())
        };
        for q in ["toplanrısı", "bulunmayanbirsey"] {
            let (_, took) = time(&format!("search {q}"), &|| search(&conn, q, None, None, 50).unwrap().len());
            assert!(took.as_millis() < 300 || cfg!(debug_assertions) && took.as_millis() < 3000, "{took:?}");
            let (_, took) = time(&format!("quick_open {q}"), &|| quick_open(&conn, q, 20).unwrap().len());
            assert!(took.as_millis() < 300 || cfg!(debug_assertions) && took.as_millis() < 3000, "{took:?}");
        }
    }

    #[test]
    fn any_typed_query_is_safe() {
        // Review Focus 2: FTS syntax in user input is plain text
        let (_t, conn) = db();
        put(&conn, "a.md", "a OR b AND (c) NEAR title:x \"tırnak\" * - ^");
        for q in ["\"", "a OR", "(c", "title:x", "*", "-", "NEAR(", "^", "\"tırnak", "a\"b", "'; DROP TABLE link; --"] {
            assert!(search(&conn, q, None, None, 20).is_ok(), "{q}");
        }
        assert_eq!(search(&conn, "tırnak", None, None, 20).unwrap().len(), 1);
    }

    #[test]
    fn search_filters_by_folder_and_by_tag_including_nested_tags() {
        // FR-EDT-015
        let (_t, conn) = db();
        put(&conn, "projeler/pla.md", "rapor #proje/pla");
        put(&conn, "projeler_eski/x.md", "rapor #proje");
        put(&conn, "notes/y.md", "rapor #kişisel");
        let paths = |hits: Vec<SearchHit>| hits.into_iter().map(|h| h.note_path).collect::<Vec<_>>();
        assert_eq!(paths(search(&conn, "rapor", Some("projeler"), None, 20).unwrap()), vec!["projeler/pla.md"], "a folder, not a name prefix");
        let mut by_tag = paths(search(&conn, "rapor", None, Some("proje"), 20).unwrap());
        by_tag.sort();
        assert_eq!(by_tag, vec!["projeler/pla.md", "projeler_eski/x.md"], "#proje includes #proje/pla");
        assert_eq!(paths(search(&conn, "rapor", None, Some("Kişisel"), 20).unwrap()), vec!["notes/y.md"]);
        assert_eq!(paths(search(&conn, "", None, Some("proje/pla"), 20).unwrap()), vec!["projeler/pla.md"], "a tag alone lists its notes");
    }

    #[test]
    fn a_vault_sync_reads_only_what_changed_and_skips_hidden_and_unreadable_notes() {
        // Review Focus 3
        let (tmp, conn) = db();
        let root = tmp.path().join("kasa");
        std::fs::create_dir_all(root.join("notes")).unwrap();
        std::fs::create_dir_all(root.join(".obsidian")).unwrap();
        std::fs::write(root.join("notes/a.md"), "elma").unwrap();
        std::fs::write(root.join("notes/b.md"), "armut").unwrap();
        std::fs::write(root.join(".obsidian/c.md"), "gizli").unwrap();
        std::fs::write(root.join("notes/eski.md"), b"Yar\xfdn").unwrap();
        let first = sync_vault(&conn, &root).unwrap();
        assert_eq!((first.indexed, first.removed, first.unreadable), (2, 0, 1));
        assert!(search(&conn, "gizli", None, None, 20).unwrap().is_empty());

        let again = sync_vault(&conn, &root).unwrap();
        assert_eq!((again.indexed, again.unchanged), (0, 2), "nothing changed, nothing re-read");

        std::fs::write(root.join("notes/a.md"), "elma ve kiraz").unwrap();
        std::fs::remove_file(root.join("notes/b.md")).unwrap();
        let later = sync_vault(&conn, &root).unwrap();
        assert_eq!((later.indexed, later.removed), (1, 1));
        assert_eq!(search(&conn, "kiraz", None, None, 20).unwrap().len(), 1);
        assert!(search(&conn, "armut", None, None, 20).unwrap().is_empty());

        assert!(!touch(&conn, &root, "notes/a.md").unwrap(), "unchanged content: no work");
        std::fs::remove_file(root.join("notes/a.md")).unwrap();
        assert!(touch(&conn, &root, "notes/a.md").unwrap());
        assert!(search(&conn, "kiraz", None, None, 20).unwrap().is_empty(), "a vanished note leaves the index");
        assert!(!touch(&conn, &root, ".obsidian/c.md").unwrap(), "hidden paths are never indexed");
    }

    #[test]
    fn quick_open_matches_titles_aliases_and_paths_loosely() {
        // FR-EDT-005
        let (_t, conn) = db();
        index_note(&conn, "notes/Proje Planı.md", "x", 30, 1).unwrap();
        index_note(&conn, "notes/Plan B.md", "x", 20, 1).unwrap();
        index_note(&conn, "daily/2026-10-05.md", "---\naliases: [Pazartesi]\n---\nx", 10, 1).unwrap();
        let names = |q: &str| quick_open(&conn, q, 10).unwrap().into_iter().map(|h| h.note_path).collect::<Vec<_>>();
        assert_eq!(names("plan")[0], "notes/Plan B.md", "a name that starts with it first");
        assert!(names("prjpln").contains(&"notes/Proje Planı.md".to_owned()), "letters in order");
        assert_eq!(names("pazar"), vec!["daily/2026-10-05.md"], "by alias");
        assert_eq!(quick_open(&conn, "pazar", 10).unwrap()[0].alias.as_deref(), Some("Pazartesi"));
        assert_eq!(names(""), vec!["notes/Proje Planı.md", "notes/Plan B.md", "daily/2026-10-05.md"], "nothing typed: the latest changed");
        assert!(names("zzzz").is_empty());
    }

    #[test]
    fn links_resolve_like_obsidian_and_backlinks_show_their_line() {
        // FR-EDT-008/011
        let (_t, conn) = db();
        put(&conn, "notes/PLA.md", "---\naliases: [Asistan]\n---\nana not");
        put(&conn, "projeler/eski/PLA.md", "başka PLA");
        put(&conn, "daily/a.md", "Bugün [[PLA]] üzerinde çalıştım.\nSonra [[Asistan|asistana]] baktım.");
        put(&conn, "daily/b.md", "[[projeler/eski/PLA]] arşivde.\n[[Yok Böyle Not]]");
        put(&conn, "notes/PLA2.md", "Kendine bağlantı [[PLA2]].");
        assert_eq!(resolve_link(&conn, "pla", None).unwrap().as_deref(), Some("notes/PLA.md"), "the shortest path wins a tie");
        assert_eq!(resolve_link(&conn, "Projeler/Eski/PLA.md", None).unwrap().as_deref(), Some("projeler/eski/PLA.md"));
        assert_eq!(resolve_link(&conn, "asistan", None).unwrap().as_deref(), Some("notes/PLA.md"), "by alias");
        assert_eq!(resolve_link(&conn, "Yok Böyle Not", None).unwrap(), None);
        let back = backlinks(&conn, "notes/PLA.md").unwrap();
        assert_eq!(back.iter().map(|b| (b.source_path.as_str(), b.line)).collect::<Vec<_>>(), vec![("daily/a.md", 1), ("daily/a.md", 2)]);
        assert_eq!(back[1].line_text, "Sonra [[Asistan|asistana]] baktım.");
        assert_eq!(backlinks(&conn, "projeler/eski/PLA.md").unwrap().iter().map(|b| b.source_path.as_str()).collect::<Vec<_>>(), vec!["daily/b.md"]);
        assert!(backlinks(&conn, "notes/PLA2.md").unwrap().is_empty(), "a note linking itself is not a backlink");
        remove_note(&conn, "daily/a.md").unwrap();
        assert!(backlinks(&conn, "notes/PLA.md").unwrap().is_empty());
    }

    #[test]
    fn the_graph_joins_notes_that_link_each_other_once() {
        let (_t, conn) = db();
        put(&conn, "notes/PLA.md", "---\naliases: [Asistan]\n---\n[[Plan]] ve [[Plan]] bir daha; [[Yok Böyle Not]]; [[PLA]]");
        put(&conn, "notes/Plan.md", "geri [[pla]]");
        put(&conn, "projeler/eski/PLA.md", "başka PLA");
        put(&conn, "daily/a.md", "[[Asistan]] ve [[projeler/eski/PLA]]");
        put(&conn, "daily/b.md", "bağlantı yok");
        let g = graph(&conn).unwrap();
        let path = |i: usize| g.nodes[i].path.as_str();
        let mut pairs: Vec<(&str, &str)> = g.edges.iter().map(|&(a, b)| (path(a), path(b))).collect();
        pairs.sort();
        assert_eq!(
            g.nodes.iter().map(|n| n.path.as_str()).collect::<Vec<_>>(),
            vec!["daily/a.md", "daily/b.md", "notes/PLA.md", "notes/Plan.md", "projeler/eski/PLA.md"]
        );
        assert_eq!(
            pairs,
            vec![("daily/a.md", "notes/PLA.md"), ("daily/a.md", "projeler/eski/PLA.md"), ("notes/PLA.md", "notes/Plan.md")],
            "both directions are one edge; a missing note and a self link draw nothing"
        );
        assert!(graph(&db().1).unwrap().nodes.is_empty());
    }

    #[test]
    fn a_note_marked_by_a_migration_is_parsed_again_and_keeps_its_vectors() {
        let (t, conn) = db();
        let root = t.path().join("kasa");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.md"), "![[Toplantı]]").unwrap();
        std::fs::write(root.join("Toplantı.md"), "gündem").unwrap();
        sync_vault(&conn, &root).unwrap();
        conn.execute("UPDATE chunk SET embedded_model = 'm'", []).unwrap();
        let stamp: (i64, String) =
            conn.query_row("SELECT mtime, content_hash FROM note_index WHERE note_path = 'a.md'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        conn.execute("DELETE FROM link", []).unwrap(); // as an older PLA left it: embeds not stored
        conn.execute("UPDATE note_index SET size = -1", []).unwrap();
        assert_eq!(sync_vault(&conn, &root).unwrap().indexed, 2);
        assert_eq!(backlinks(&conn, "Toplantı.md").unwrap().len(), 1);
        assert_eq!(conn.query_row("SELECT mtime, content_hash FROM note_index WHERE note_path = 'a.md'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap(), stamp);
        let embedded: i64 = conn.query_row("SELECT count(*) FROM chunk WHERE embedded_model = 'm'", [], |r| r.get(0)).unwrap();
        let chunks: i64 = conn.query_row("SELECT count(*) FROM chunk", [], |r| r.get(0)).unwrap();
        assert_eq!(embedded, chunks, "the text is the same: no chunk loses its vector");
        assert_eq!(sync_vault(&conn, &root).unwrap().unchanged, 2, "once");
    }

    #[test]
    fn a_shared_name_leads_to_the_note_next_to_the_link() {
        // FR-EDT-008: like Obsidian, which resolves a link from the note it is in
        let (_t, conn) = db();
        put(&conn, "inbox/OpenCV.md", "gelen kutusundaki");
        put(&conn, "notes/OpenCV.md", "notlardaki");
        put(&conn, "notes/Görüntü.md", "[[OpenCV]]");
        put(&conn, "inbox/Taslak.md", "[[OpenCV]]");
        put(&conn, "daily/a.md", "[[OpenCV]]");
        let to = |from: Option<&str>| resolve_link(&conn, "OpenCV", from).unwrap();
        assert_eq!(to(Some("notes/Görüntü.md")).as_deref(), Some("notes/OpenCV.md"));
        assert_eq!(to(Some("inbox/Taslak.md")).as_deref(), Some("inbox/OpenCV.md"));
        assert_eq!(to(Some("daily/a.md")).as_deref(), Some("inbox/OpenCV.md"), "elsewhere: shortest path, then by path");
        assert_eq!(to(None).as_deref(), Some("inbox/OpenCV.md"));
        let from = |rel: &str| backlinks(&conn, rel).unwrap().into_iter().map(|b| b.source_path).collect::<Vec<_>>();
        assert_eq!(from("notes/OpenCV.md"), vec!["notes/Görüntü.md"]);
        assert_eq!(from("inbox/OpenCV.md"), vec!["daily/a.md", "inbox/Taslak.md"]);
        let g = graph(&conn).unwrap();
        let mut pairs: Vec<(&str, &str)> = g.edges.iter().map(|&(a, b)| (g.nodes[a].path.as_str(), g.nodes[b].path.as_str())).collect();
        pairs.sort();
        assert_eq!(pairs, vec![("daily/a.md", "inbox/OpenCV.md"), ("inbox/OpenCV.md", "inbox/Taslak.md"), ("notes/Görüntü.md", "notes/OpenCV.md")]);
        assert_eq!(linked_notes(&conn, &["notes/OpenCV.md"], true).unwrap(), vec![vec!["notes/Görüntü.md".to_owned()]]);
    }

    #[test]
    fn an_embedded_note_is_linked_and_an_embedded_image_is_not() {
        let (_t, conn) = db();
        put(&conn, "notes/Toplantı.md", "gündem");
        put(&conn, "daily/a.md", "![[Toplantı]] ve ![[resim.png]]");
        assert_eq!(backlinks(&conn, "notes/Toplantı.md").unwrap().iter().map(|b| b.source_path.as_str()).collect::<Vec<_>>(), vec!["daily/a.md"]);
        let g = graph(&conn).unwrap();
        assert_eq!(g.edges.len(), 1, "the image is no note: no edge to it");
    }

    #[test]
    fn linked_notes_go_both_ways_and_follow_names_like_links_do() {
        let (_t, conn) = db();
        put(&conn, "notes/PLA.md", "---\naliases: [Asistan]\n---\n[[Mimari]] ve [[Yok]]; kendine [[PLA]]");
        put(&conn, "notes/Mimari.md", "SQLite");
        put(&conn, "projeler/eski/PLA.md", "başka PLA");
        put(&conn, "daily/a.md", "[[Asistan]] üzerinde çalıştım");
        put(&conn, "daily/b.md", "[[projeler/eski/PLA]] arşivde");
        let got = linked_notes(&conn, &["notes/PLA.md", "notes/Mimari.md", "projeler/eski/PLA.md", "yok.md"], true).unwrap();
        assert_eq!(got[0], ["daily/a.md", "notes/Mimari.md"], "out by name, in by alias; never itself");
        assert_eq!(got[1], ["notes/PLA.md"], "a backlink");
        assert_eq!(got[2], ["daily/b.md"], "[[PLA]] belongs to the shorter path, not to this note");
        assert!(got[3].is_empty());
        let out = linked_notes(&conn, &["notes/PLA.md", "notes/Mimari.md"], false).unwrap();
        assert_eq!(out, [vec!["notes/Mimari.md"], vec![]], "only the links the note itself makes");
    }

    #[test]
    fn the_tag_list_counts_notes_per_tag() {
        // FR-EDT-012
        let (_t, conn) = db();
        put(&conn, "a.md", "#proje #proje/pla");
        put(&conn, "b.md", "---\ntags: [proje]\n---\n#Proje tekrar");
        put(&conn, "c.md", "#okuma");
        let tags = list_tags(&conn).unwrap();
        assert_eq!(tags.iter().map(|t| (t.tag.as_str(), t.count)).collect::<Vec<_>>(), vec![("okuma", 1), ("proje", 2), ("proje/pla", 1)]);
    }

    #[test]
    fn turkish_dotted_and_dotless_i_match_in_search_tags_and_links() {
        // links final review I2, Review Focus 4
        let (_t, conn) = db();
        put(&conn, "notes/Işık.md", "Işık ILIK bir sabah. #Işık");
        put(&conn, "notes/b.md", "Bugün ışık güzeldi #ışık ve [[ışık]] notuna baktım.");
        for q in ["ışık", "işık", "ISIK", "Işık", "ılık", "ılı"] {
            assert!(!search(&conn, q, None, None, 20).unwrap().is_empty(), "{q}");
        }
        assert_eq!(search(&conn, "ışık", None, None, 20).unwrap().len(), 2);
        let tags = list_tags(&conn).unwrap();
        assert_eq!(tags.len(), 1, "#Işık and #ışık are one tag: {tags:?}");
        assert_eq!(tags[0].count, 2);
        assert_eq!(search(&conn, "", None, Some("IŞIK"), 20).unwrap().len(), 2);
        assert_eq!(resolve_link(&conn, "ışık", None).unwrap().as_deref(), Some("notes/Işık.md"));
        assert_eq!(backlinks(&conn, "notes/Işık.md").unwrap().len(), 1);
    }

    #[test]
    fn crlf_notes_parse_like_lf_notes() {
        let n = parse_note("a.md", "---\r\ntags: [x]\r\n---\r\nSatır [[B]]\r\n#etiket\r\n");
        assert_eq!(n.tags, vec!["x", "etiket"]);
        assert_eq!(n.links[0].line_text, "Satır [[B]]");
    }

    #[test]
    fn parsing_edge_cases_from_review() {
        // URL fragments, comma lists, YAML comments, escaped pipes, fences of the other kind
        let n = parse_note("a.md", "---\ntags: a, b # yorum\n---\nhttps://site.com/#/route\n| [[Tablo\\|takma]] |\n~~~\n```\n#kodda\n~~~\n");
        assert_eq!(n.tags, vec!["a", "b"]);
        assert_eq!(n.links.iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), vec!["tablo"]);
    }

    #[test]
    fn a_link_keeps_only_the_text_around_it() {
        // links final review I5: a megabyte line must not be stored once per link
        let long = format!("{}[[A]]{}", "x".repeat(5000), "y".repeat(5000));
        let n = parse_note("a.md", &long);
        assert!(n.links[0].line_text.chars().count() <= 210, "{}", n.links[0].line_text.len());
        assert!(n.links[0].line_text.contains("[[A]]"));
    }

    #[test]
    fn a_note_on_disk_is_found_even_before_the_index_knows_it() {
        // links final review I1: the first open after an upgrade, or a large vault still syncing
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("notes/alt")).unwrap();
        std::fs::create_dir_all(root.join(".trash")).unwrap();
        std::fs::write(root.join("notes/alt/Proje Planı.md"), "x").unwrap();
        std::fs::write(root.join(".trash/Silinen.md"), "x").unwrap();
        assert_eq!(find_on_disk(root, "proje planı").as_deref(), Some("notes/alt/Proje Planı.md"));
        assert_eq!(find_on_disk(root, "Notes/Alt/Proje Planı.md").as_deref(), Some("notes/alt/Proje Planı.md"));
        assert_eq!(find_on_disk(root, "Silinen"), None, "hidden folders do not count");
        assert_eq!(find_on_disk(root, "Yok"), None);
    }

    #[test]
    fn a_sync_can_be_stopped_between_notes() {
        // links final review I4: switching vaults must not wait for a long first index
        let (tmp, conn) = db();
        let root = tmp.path().join("kasa");
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..20 {
            std::fs::write(root.join(format!("n{i}.md")), "x").unwrap();
        }
        let stop = std::sync::atomic::AtomicBool::new(true);
        let report = sync_vault_until(&conn, &root, &stop).unwrap();
        assert_eq!(report.indexed, 0, "stopped before the first note");
    }

    #[test]
    fn a_sync_names_only_the_notes_that_changed() {
        // MOB-VLT-008: what changed while the phone kept PLA in the background
        let (tmp, conn) = db();
        let root = tmp.path().join("kasa");
        std::fs::create_dir_all(&root).unwrap();
        for name in ["aynı", "değişen", "silinen"] {
            std::fs::write(root.join(format!("{name}.md")), "ilk").unwrap();
        }
        sync_vault(&conn, &root).unwrap();
        std::fs::write(root.join("değişen.md"), "başka bir uygulamada yazıldı").unwrap();
        std::fs::remove_file(root.join("silinen.md")).unwrap();
        std::fs::write(root.join("yeni.md"), "x").unwrap();
        let (report, mut changed) = sync_vault_changes(&conn, &root, &AtomicBool::new(false)).unwrap();
        changed.sort();
        assert_eq!(changed, ["değişen.md", "silinen.md", "yeni.md"]);
        assert_eq!((report.indexed, report.removed, report.unchanged), (2, 1, 1));
    }

    #[test]
    fn rescan_of_2000_unchanged_notes_takes_under_one_second() {
        // MOB-VLT-008: a resume must not stall the phone; measured on the desktop (Task 2.9 repeats it on a phone)
        let (tmp, conn) = db();
        let root = tmp.path().join("kasa");
        for folder in 0..20 {
            std::fs::create_dir_all(root.join(format!("k{folder}"))).unwrap();
            for i in 0..100 {
                std::fs::write(root.join(format!("k{folder}/not {i}.md")), format!("# Not {i}\n\n- [ ] görev [[Not {}]]\n", i + 1)).unwrap();
            }
        }
        sync_vault(&conn, &root).unwrap();
        let started = std::time::Instant::now();
        let (report, changed) = sync_vault_changes(&conn, &root, &AtomicBool::new(false)).unwrap();
        let took = started.elapsed();
        assert_eq!((report.unchanged, changed.len()), (2000, 0));
        assert!(took < std::time::Duration::from_secs(1), "{took:?}");
    }
}
