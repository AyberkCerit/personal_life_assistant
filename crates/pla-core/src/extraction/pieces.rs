//! One block, every item in it. An answer has room for `max_items` items and `max_tokens` tokens:
//! ten tasks under one another became five without a word (user test finding Y10). A block whose
//! answer is full or cut off is read again in smaller pieces.

use super::guard::{guard, sentence_of, sentences_whole, Source};
use super::{max_items, parse_extraction, ItemType, RawExtraction, RawItem, RawWhen};
use crate::llm::LlmError;

/// How many lines (or sentences, of a block that is one line) go into one piece.
const PIECE_LINES: usize = 4;

/// An answer that is no JSON, cut off by `max_tokens`.
#[derive(Debug, Clone, PartialEq)]
pub struct Unreadable {
    pub answer: String,
    pub reason: String,
}

/// What the model found in a block, guarded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub extraction: RawExtraction,
    /// Answers that stayed unreadable; the user sees them in Review.
    pub unreadable: Vec<Unreadable>,
}

/// The items of `source.block`. `ask` gives the model's raw answer for a text; its first error ends
/// the reading, and nothing found so far is returned. At most one call for the block, one for every
/// `PIECE_LINES` lines and, where a piece is still too much, one for each of its lines.
pub fn extract_block(source: &Source<'_>, ask: &mut dyn FnMut(&str) -> Result<String, LlmError>) -> Result<Found, LlmError> {
    let (whole, complete) = read(source.block, source, ask)?;
    let (parts, joint) = parts(source.block);
    if complete || parts.len() < 2 {
        return Ok(whole);
    }
    let mut found = Found::default();
    let single = pieces(&parts, 1);
    for (piece, lines) in pieces(&parts, PIECE_LINES).iter().zip(single.chunks(PIECE_LINES)) {
        // up to four lines were asked about already: that is the whole block
        if parts.len() > PIECE_LINES {
            let (part, complete) = read(&piece.join(joint), source, ask)?;
            if complete {
                found.add(part);
                continue;
            }
        }
        for line in lines.iter().filter(|l| !l.last().is_some_and(|l| is_heading(l))) {
            found.add(read(&line.join(joint), source, ask)?.0);
        }
    }
    Ok(found.completed_from(whole, source.block))
}

impl Found {
    /// Adds what a piece gave. A task a repeated heading gave again counts once; two lines that say
    /// the same measurement are two (water adds up).
    fn add(&mut self, piece: Found) {
        let key = |i: &RawItem| (title_key(i), i.when.clone());
        let items = &mut self.extraction.items;
        for item in piece.extraction.items {
            if item.kind == ItemType::Metric || !items.iter().any(|i| i.kind != ItemType::Metric && key(i) == key(&item)) {
                items.push(item);
            }
        }
        self.unreadable.extend(piece.unreadable);
    }

    /// What the pieces gave, and what only `whole`, the answer for the whole `block`, had: the day of a
    /// task whose own line shows none ("Yarın yapılacaklar" above the list), a task of a line no piece
    /// gave one for, a measurement of a kind no piece gave.
    fn completed_from(mut self, whole: Found, block: &str) -> Found {
        if self.extraction.items.is_empty() {
            self.unreadable.truncate(1); // one is enough to look at in Review
        }
        let line = |i: &RawItem| sentence_of(block, i.title.as_deref().unwrap_or_default());
        let kind = |i: &RawItem| i.metric.as_ref().and_then(|m| m.kind);
        let items = &mut self.extraction.items;
        for had in whole.extraction.items {
            if had.kind == ItemType::Metric {
                if !items.iter().any(|i| kind(i) == kind(&had)) {
                    items.push(had);
                }
                continue;
            }
            let undated = |i: &RawItem| i.when.as_ref().is_none_or(|w| *w == RawWhen::default());
            if let Some(same) = items.iter_mut().find(|i| i.kind != ItemType::Metric && undated(i) && title_key(i) == title_key(&had)) {
                (same.kind, same.when) = (had.kind, had.when);
            } else if !items.iter().any(|i| i.kind != ItemType::Metric && line(i) == line(&had)) {
                items.push(had);
            }
        }
        self
    }
}

fn title_key(item: &RawItem) -> Option<String> {
    item.title.as_deref().map(|t| crate::index::key(t.trim()))
}

/// The model's items for `text`, a piece of the block, and whether they are all it had to say: a
/// full or an unreadable answer may have left some out.
fn read(text: &str, source: &Source<'_>, ask: &mut dyn FnMut(&str) -> Result<String, LlmError>) -> Result<(Found, bool), LlmError> {
    let answer = ask(text)?;
    Ok(match parse_extraction(&answer) {
        Ok(extraction) => {
            let complete = extraction.items.len() < max_items();
            (Found { extraction: guard(text, source, extraction), unreadable: Vec::new() }, complete)
        }
        Err(e) => (Found { unreadable: vec![Unreadable { answer, reason: e.to_string() }], ..Found::default() }, false),
    })
}

/// The lines of `block`, or its sentences when it is one line, and what joins them again.
fn parts(block: &str) -> (Vec<&str>, &'static str) {
    let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() > 1 {
        (lines, "\n")
    } else {
        (sentences_whole(block).into_iter().map(str::trim).collect(), " ")
    }
}

/// A line the ones below it belong to: "Yarın yapılacaklar:".
fn is_heading(line: &str) -> bool {
    line.trim_end().ends_with(':')
}

/// `parts` in groups of `size`. A heading is repeated above the groups after it: "Yarın:" dates
/// every line below it.
fn pieces<'a>(parts: &[&'a str], size: usize) -> Vec<Vec<&'a str>> {
    let mut heading: Option<&str> = None;
    parts
        .chunks(size)
        .map(|chunk| {
            let piece = heading.filter(|_| !is_heading(chunk[0])).into_iter().chain(chunk.iter().copied()).collect();
            heading = chunk.iter().rev().copied().find(|l| is_heading(l)).or(heading);
            piece
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn reference() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()
    }

    /// A model that makes a task of every line (or sentence) it is asked about, as many as an answer
    /// holds, dated tomorrow when the text begins with "Yarın"; and the texts it was asked about.
    fn read_with(block: &str, answer: &dyn Fn(&str) -> String) -> (Found, Vec<String>) {
        let mut asked = Vec::new();
        let source = Source { block, section: block, reference: reference() };
        let found = extract_block(&source, &mut |text| {
            asked.push(text.to_owned());
            Ok(answer(text))
        });
        (found.unwrap(), asked)
    }

    fn tasks(text: &str) -> String {
        let when = if text.starts_with("Yarın") { serde_json::json!({ "day_offset": 1 }) } else { serde_json::json!({}) };
        let lines: Vec<&str> = parts(text).0.into_iter().filter(|l| !is_heading(l)).take(max_items()).collect();
        let items: Vec<_> = lines.iter().map(|l| serde_json::json!({ "type": "task", "title": l, "when": when })).collect();
        serde_json::json!({ "items": items }).to_string()
    }

    fn titles(found: &Found) -> Vec<&str> {
        found.extraction.items.iter().map(|i| i.title.as_deref().unwrap()).collect()
    }

    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("İş {i}")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_block_whose_answer_has_room_is_asked_about_once() {
        for n in [1, 4] {
            let (found, asked) = read_with(&numbered(n), &tasks);
            assert_eq!((found.extraction.items.len(), asked.len()), (n, 1));
        }
        // one sentence cannot be made smaller
        let (found, asked) = read_with("Yarın market", &|_| tasks(&numbered(5)));
        assert_eq!((found.extraction.items.len(), asked.len()), (5, 1));
    }

    #[test]
    fn a_full_answer_is_asked_for_four_lines_at_a_time() {
        for (n, calls) in [(5, 1 + 2), (8, 1 + 2), (10, 1 + 3), (21, 1 + 6)] {
            let (found, asked) = read_with(&numbered(n), &tasks);
            assert_eq!((found.extraction.items.len(), asked.len()), (n, calls), "{n} lines");
        }
        let (_, asked) = read_with(&numbered(6), &tasks);
        assert_eq!(asked[1..], ["İş 1\nİş 2\nİş 3\nİş 4", "İş 5\nİş 6"]);
    }

    #[test]
    fn one_line_is_split_at_its_sentences() {
        let text = "Faturayı öde. Annemi ara! Saat 7.30'da koş. Kargoyu gönder. Rapor yaz. Çöpü çıkar.";
        let (found, asked) = read_with(text, &tasks);
        assert_eq!(asked[1..], ["Faturayı öde. Annemi ara! Saat 7.30'da koş. Kargoyu gönder.", "Rapor yaz. Çöpü çıkar."]);
        assert_eq!(found.extraction.items.len(), 6);
    }

    #[test]
    fn a_heading_goes_with_every_piece() {
        let (found, asked) = read_with(&format!("Yarın yapılacaklar:\n{}", numbered(9)), &tasks);
        assert_eq!(asked[1..], ["Yarın yapılacaklar:\nİş 1\nİş 2\nİş 3", "Yarın yapılacaklar:\nİş 4\nİş 5\nİş 6\nİş 7", "Yarın yapılacaklar:\nİş 8\nİş 9"]);
        assert_eq!(found.extraction.items.len(), 9);
        assert!(found.extraction.items.iter().all(|i| i.when.as_ref().unwrap().day_offset == Some(1)));
        let (_, asked) = read_with("Pazartesi:\na\nb\nc\nSalı:\nd\ne\nf\ng", &tasks);
        assert_eq!(asked[1..], ["Pazartesi:\na\nb\nc", "Salı:\nd\ne\nf", "Salı:\ng"], "the nearest one");
        // a task the heading itself gives counts once
        let (found, _) = read_with(&format!("Yarın yapılacaklar:\n{}", numbered(9)), &|text| {
            let lines: Vec<_> = text.lines().take(max_items()).map(|l| serde_json::json!({ "type": "task", "title": l })).collect();
            serde_json::json!({ "items": lines }).to_string()
        });
        assert_eq!(titles(&found).iter().filter(|t| t.starts_with("Yarın")).count(), 1, "{:?}", titles(&found));
        assert_eq!(found.extraction.items.len(), 10);
    }

    #[test]
    fn a_day_only_the_whole_block_shows_is_kept() {
        // "Yarın yapılacaklar" without the colon is not repeated: the whole block's answer dated its
        // first five, and the pieces must not take that away
        let (found, _) = read_with(&format!("Yarın yapılacaklar\n{}", numbered(7)), &|text| {
            let tomorrow = text.starts_with("Yarın");
            let lines = text.lines().filter(|l| !l.starts_with("Yarın")).take(max_items());
            let items: Vec<_> = lines
                .map(|l| serde_json::json!({ "type": "task", "title": l, "when": if tomorrow { serde_json::json!({ "day_offset": 1 }) } else { serde_json::json!({}) } }))
                .collect();
            serde_json::json!({ "items": items }).to_string()
        });
        let days: Vec<_> = found.extraction.items.iter().map(|i| i.when.as_ref().and_then(|w| w.day_offset)).collect();
        assert_eq!(days, [Some(1), Some(1), Some(1), Some(1), Some(1), None, None]);
    }

    #[test]
    fn a_piece_that_is_still_full_is_asked_for_line_by_line() {
        // two tasks a line: four lines hold eight, and an answer five
        let two = |text: &str| {
            let items: Vec<_> = text
                .lines()
                .flat_map(|l| [format!("{l} a"), format!("{l} b")])
                .take(max_items())
                .map(|t| serde_json::json!({ "type": "task", "title": t }))
                .collect();
            serde_json::json!({ "items": items }).to_string()
        };
        let (found, asked) = read_with(&numbered(6), &two);
        assert_eq!(found.extraction.items.len(), 12);
        assert_eq!(asked.len(), 1 + 2 + 4, "the second piece's two lines fit one answer");
        let (found, asked) = read_with(&numbered(4), &two);
        assert_eq!((found.extraction.items.len(), asked.len()), (8, 1 + 4), "four lines are not asked about twice");
    }

    #[test]
    fn nothing_the_pieces_gave_is_dropped() {
        // the real model left out one line of a piece it had read in the whole block
        let forgetful = |text: &str| tasks(&text.lines().filter(|l| *l != "İş 4" || text.lines().count() > 4).collect::<Vec<_>>().join("\n"));
        let (found, _) = read_with(&numbered(7), &forgetful);
        assert_eq!(titles(&found), ["İş 1", "İş 2", "İş 3", "İş 5", "İş 6", "İş 7", "İş 4"]);
        // the same line in other words is not a second task
        let reworded = |text: &str| if text.lines().count() > 4 { tasks(text) } else { tasks(text).replace("Fatura", "Faturayı") };
        let (found, _) = read_with(&format!("Fatura öde\n{}", numbered(6)), &reworded);
        assert_eq!(found.extraction.items.len(), 7, "{:?}", titles(&found));
        let water = r#"{"items":[{"type":"metric","metric":{"kind":"water","value":2,"unit":"glass"}}]}"#;
        let (found, _) = read_with(&numbered(6), &|text| if text.lines().count() > 4 { tasks(text) } else { water.into() });
        assert_eq!(found.extraction.items.len(), 2 + 5, "what only the whole block gave stays");
        let meeting = |text: &str| {
            let day = if text.contains("İş 1") { 1 } else { 3 };
            format!(
                r#"{{"items":[{{"type":"task","title":"Toplantı","when":{{"day_offset":{day}}}}},{{"type":"metric","metric":{{"kind":"water","value":2,"unit":"glass"}}}}]}}"#
            )
        };
        let (found, _) = read_with(&numbered(6), &|text| if text.lines().count() > 4 { "cut".into() } else { meeting(text) });
        assert_eq!(found.extraction.items.len(), 4, "a meeting on two days, two glasses twice");
    }

    #[test]
    fn a_program_stays_a_program_in_pieces() {
        // "Squat 5x5" alone looks done today; the block says it is a plan
        let set = r#"{"items":[{"type":"metric","metric":{"kind":"workout","exercise":"squat","sets":5,"reps":5}}]}"#;
        let full = format!(r#"{{"items":[{}]}}"#, [&set[10..set.len() - 2]; 5].join(","));
        let block = format!("Antrenman planı\n{}", ["Squat 5x5"; 8].join("\n"));
        let (found, asked) = read_with(&block, &|text| if text.lines().count() > 5 { full.clone() } else { set.into() });
        assert!(found.extraction.items.is_empty(), "{found:?}");
        assert_eq!(asked.len(), 4);
    }

    #[test]
    fn an_answer_that_stays_unreadable_is_kept_for_review() {
        let (found, _) = read_with("Yarın market", &|_| "{".into());
        assert_eq!((found.extraction.items.len(), found.unreadable.len()), (0, 1));
        let (found, _) = read_with(&numbered(6), &|_| "{".into());
        assert_eq!(found.unreadable.len(), 1, "the block once, not every line of it");
        let (found, _) = read_with(&numbered(6), &|text| if text.contains("İş 3") { "{".into() } else { tasks(text) });
        assert_eq!((found.extraction.items.len(), found.unreadable.len()), (5, 1));
        let (found, _) = read_with(&numbered(6), &|text| if text.lines().count() < 5 { "{".into() } else { tasks(text) });
        assert_eq!((found.extraction.items.len(), found.unreadable.len()), (5, 1), "the block's five, and a word that there is more");
    }
}
