//! One block, every item in it. An answer has room for `max_items` items and `max_tokens` tokens:
//! ten tasks under one another became five without a word (user test finding Y10). A block whose
//! answer is full or cut off is read again in smaller pieces. They only add to that answer: the
//! whole block shows a line's day ("Dün antrenman yaptım" above it), and a piece may not.

use super::guard::{amounts, guard, is_in_other_words, is_only_a_day, names_a_day, sentence_of, sentences_whole, share_a_word, Source};
use super::{canonical_value, max_items, parse_extraction, ItemType, RawExtraction, RawItem, RawMetric, Unit, ValidationSettings};
use crate::llm::LlmError;

/// How many lines (or sentences, of a block that is one line) go into one piece.
const PIECE_LINES: usize = 4;

/// The most calls a block gets after its first: 2,000 characters of very short lines took a hundred,
/// and a stop begins the note again.
const MORE_CALLS: usize = 24;

/// The Review reason of a block with `Found::more`; the task panel translates it.
pub const MAY_HOLD_MORE: &str = "this paragraph may hold more tasks than were found";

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
    /// The first answer that stayed unreadable; the user sees it in Review.
    pub unreadable: Option<Unreadable>,
    /// Something may be missing: one sentence filled an answer, the calls ran out, or the server gave
    /// up on a piece. The user hears of it in Review.
    pub more: bool,
}

/// The items of `source.block`. `ask` gives the model's raw answer for a text. An error for the whole
/// block, an outage or a stop ends the reading, and nothing found so far is returned. After the first
/// call at most `MORE_CALLS`: one for every `PIECE_LINES` lines, then one for each line of a piece
/// that is still too much.
pub fn extract_block(source: &Source<'_>, ask: &mut dyn FnMut(&str) -> Result<String, LlmError>) -> Result<Found, LlmError> {
    let block = source.block;
    let whole = Reading::of(&ask(block)?, block, source);
    let (lines, joint) = parts(block);
    if whole.complete || lines.len() < 2 {
        let more = whole.may_hold_more();
        return Ok(Found { extraction: RawExtraction { items: whole.items }, unreadable: whole.unreadable, more });
    }
    let opens = opens_a_list(&lines, &whole, block);
    let heads = |line: &str| is_heading(line) || opens && line == lines[0];
    let mut asker = Asker { source, ask, joint, left: MORE_CALLS, stopped: false };
    let mut read = Vec::new();
    if lines.len() > PIECE_LINES {
        for piece in pieces(None, &lines, PIECE_LINES, &heads) {
            if let Some(reading) = asker.read(&piece)? {
                read.push((piece, reading));
            }
        }
    } else {
        // asked about already: its lines are next
        read.push((Piece { heading: None, lines: lines.clone() }, whole.clone()));
    }
    let mut found = Found::default();
    let mut items = Vec::new();
    for (piece, reading) in read {
        let mut of_piece = reading.items.clone();
        if piece.lines.len() == 1 {
            found.note_the_rest(reading);
        } else if !reading.complete {
            let mut of_lines = Vec::new();
            for line in pieces(piece.heading, &piece.lines, 1, &heads).iter().filter(|l| !heads(l.lines[0])) {
                let Some(reading) = asker.read(line)? else { break };
                gather(&mut of_lines, line, reading.items.clone());
                found.note_the_rest(reading);
            }
            of_piece = completed(of_piece, of_lines, block);
        }
        gather(&mut items, &piece, of_piece);
    }
    found.more |= asker.stopped;
    found.extraction.items = completed(whole.items, items, block);
    if found.extraction.items.is_empty() && found.more && whole.unreadable.is_some() {
        return Ok(Found { unreadable: whole.unreadable, ..Found::default() }); // one entry in Review is enough
    }
    Ok(found)
}

impl Found {
    /// What cannot be asked for in smaller pieces any more.
    fn note_the_rest(&mut self, line: Reading) {
        self.more |= line.may_hold_more();
        self.unreadable = self.unreadable.take().or(line.unreadable);
    }
}

/// The model's items for a text, guarded. A full or an unreadable answer may have left some out: it
/// is not `complete`.
#[derive(Clone)]
struct Reading {
    items: Vec<RawItem>,
    complete: bool,
    unreadable: Option<Unreadable>,
}

impl Reading {
    fn of(answer: &str, text: &str, source: &Source<'_>) -> Self {
        match parse_extraction(answer) {
            Ok(extraction) => {
                let complete = extraction.items.len() < max_items();
                Self { items: guard(text, source, extraction).items, complete, unreadable: None }
            }
            Err(e) => Self { items: Vec::new(), complete: false, unreadable: Some(Unreadable { answer: answer.to_owned(), reason: e.to_string() }) },
        }
    }

    /// Of a text that cannot be made smaller. A plan or a program the guard emptied holds no tasks.
    fn may_hold_more(&self) -> bool {
        !self.complete && !self.items.is_empty()
    }
}

struct Asker<'a, 'b> {
    source: &'a Source<'b>,
    ask: &'a mut dyn FnMut(&str) -> Result<String, LlmError>,
    joint: &'static str,
    left: usize,
    stopped: bool,
}

impl Asker<'_, '_> {
    /// None when no call is left, or the server gave up on this piece: it would on the next ones, a
    /// timeout each, and what the whole block gave is there already.
    fn read(&mut self, piece: &Piece<'_>) -> Result<Option<Reading>, LlmError> {
        if self.left == 0 {
            self.stopped = true;
            return Ok(None);
        }
        self.left -= 1;
        let text = piece.heading.iter().chain(&piece.lines).copied().collect::<Vec<_>>().join(self.joint);
        match (self.ask)(&text) {
            Ok(answer) => Ok(Some(Reading::of(&answer, &text, self.source))),
            Err(e) if e.is_about_the_text() => {
                (self.left, self.stopped) = (0, true);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }
}

type Alike<'a> = &'a dyn Fn(&RawItem, &RawItem) -> bool;

/// `own`, the answer for a text, and what only its pieces (`given`) had. `own` stays as it is, its
/// days above all; each of its items stands for one of the pieces', the most alike first.
fn completed(mut own: Vec<RawItem>, mut given: Vec<RawItem>, block: &str) -> Vec<RawItem> {
    let line = |i: &RawItem| Some(sentence_of(block, name(i).unwrap_or_default())).filter(|s| s.len() < block.len());
    let on_one_line = |a: &RawItem, b: &RawItem| line(a).is_some() && line(a) == line(b);
    let same: [Alike<'_>; 4] = [
        &|a, b| same_item(a, b) && a.when == b.when,
        &|a, b| same_item(a, b),
        &|a, b| name(a).is_some() && key(a) == key(b),
        // the same in other words: "Raporu yaz" on the line of "Rapor yaz", "bench" with the sets of "bench press"
        &|a, b| match a.kind {
            ItemType::Metric => amount(a) == amount(b) && strsim::jaro_winkler(&key(a), &key(b)) >= 0.8, // as `apply_block_items`
            _ => on_one_line(a, b) && is_in_other_words(&key(a), &key(b)),
        },
    ];
    let mut stands = vec![false; own.len()];
    for same in same {
        given.retain(|item| {
            let of_a_kind = |i: &RawItem| metric_kind(i) == metric_kind(item);
            let Some(i) = (0..own.len()).find(|&i| !stands[i] && of_a_kind(&own[i]) && same(&own[i], item)) else { return true };
            stands[i] = true;
            if own[i].kind != ItemType::Metric {
                own[i].metric = None; // the last item of a full answer took in the line after it
            }
            false
        });
    }
    own.extend(given);
    own
}

/// Adds a piece's items to those of the pieces before it. What its repeated heading gives counts
/// once: a task with the same title and day, and a measurement ("Bugün 2 litre su içtim,
/// yapılacaklar:") its own lines do not say again. Two lines that say the same are two (water adds up).
fn gather(items: &mut Vec<RawItem>, piece: &Piece<'_>, given: Vec<RawItem>) {
    let before = items.len();
    for item in given {
        let again = |i: &&RawItem| metric_kind(i) == metric_kind(&item) && same_item(i, &item);
        let counted = if item.kind == ItemType::Metric {
            piece.heading.filter(|h| says(h, &item) && items[..before].iter().any(|i| again(&i))).is_some_and(|heading| {
                let said = piece.lines.iter().filter(|l| says(l, &item) && share_a_word(l, heading)).count();
                items[before..].iter().filter(again).count() >= said
            })
        } else {
            items.iter().any(|i| again(&i) && i.when == item.when)
        };
        if !counted {
            items.push(item);
        }
    }
}

/// A task's title or a workout's exercise.
fn name(item: &RawItem) -> Option<&str> {
    match &item.metric {
        Some(m) if item.kind == ItemType::Metric => m.exercise.as_deref(),
        _ => item.title.as_deref(),
    }
}

fn key(item: &RawItem) -> String {
    crate::index::key(name(item).unwrap_or_default().trim())
}

/// None for a task or a reminder: the pieces may take one for the other.
fn metric_kind(item: &RawItem) -> Option<Option<super::MetricKind>> {
    (item.kind == ItemType::Metric).then(|| item.metric.as_ref().and_then(|m| m.kind))
}

/// A measurement's value in the unit it is stored in, to two places: two litres are 2,000 ml.
fn stored(m: &RawMetric) -> Option<i64> {
    canonical_value(m, &ValidationSettings::default()).map(|v| (v * 100.0).round() as i64)
}

type Amount = (Option<i64>, Option<i64>, Option<i64>);

fn amount(item: &RawItem) -> Option<Amount> {
    item.metric.as_ref().filter(|_| item.kind == ItemType::Metric).map(|m| (stored(m), m.sets, m.reps))
}

/// The same title, or the same measurement; the day apart.
fn same_item(a: &RawItem, b: &RawItem) -> bool {
    key(a) == key(b) && amount(a) == amount(b)
}

/// Whether `text` holds the number of the measurement `item`, in whatever unit.
fn says(text: &str, item: &RawItem) -> bool {
    const UNITS: [Option<Unit>; 7] = [None, Some(Unit::H), Some(Unit::Min), Some(Unit::L), Some(Unit::Glass), Some(Unit::Kg), Some(Unit::Lb)];
    let Some(m) = &item.metric else { return false };
    let is_value = |n: f64| stored(m).is_some() && UNITS.iter().any(|unit| stored(&RawMetric { value: Some(n), unit: *unit, ..m.clone() }) == stored(m));
    amounts(text).into_iter().any(|n| is_value(n) || [m.sets, m.reps].into_iter().flatten().any(|m| m as f64 == n))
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

/// A line the ones below it belong to: "Yarın yapılacaklar:", "Pazartesi".
fn is_heading(line: &str) -> bool {
    line.trim_end().ends_with(':') || is_only_a_day(line)
}

/// Whether the first line dates the others without looking like a heading: it alone names a day, and
/// the whole block's answer made no task of it ("Dün antrenman yaptım", "Yarın yapılacaklar").
fn opens_a_list(lines: &[&str], whole: &Reading, block: &str) -> bool {
    let is_a_task = || whole.items.iter().any(|i| i.kind != ItemType::Metric && lines[0].contains(sentence_of(block, name(i).unwrap_or_default()).trim()));
    whole.unreadable.is_none() && names_a_day(lines[0]) && !lines[1..].iter().any(|l| names_a_day(l)) && !is_a_task()
}

/// Some lines of the block, and the heading above them when it is not one of them: "Yarın:" dates
/// every line below it.
struct Piece<'a> {
    heading: Option<&'a str>,
    lines: Vec<&'a str>,
}

/// `lines`, which stand below `heading`, in groups of `size`.
fn pieces<'a>(mut heading: Option<&'a str>, lines: &[&'a str], size: usize, heads: &dyn Fn(&str) -> bool) -> Vec<Piece<'a>> {
    let mut out = Vec::new();
    for chunk in lines.chunks(size) {
        out.push(Piece { heading: heading.filter(|_| !heads(chunk[0])), lines: chunk.to_vec() });
        heading = chunk.iter().rev().copied().find(|l| heads(l)).or(heading);
    }
    out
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
        assert_eq!(days(&found), [Some(1); 7], "the first line goes with every piece");
    }

    fn days(found: &Found) -> Vec<Option<i64>> {
        found.extraction.items.iter().map(|i| i.when.as_ref().and_then(|w| w.day_offset)).collect()
    }

    /// One item for every line or sentence `items` knows, dated yesterday when the text says "Dün";
    /// as many as an answer holds.
    fn log(text: &str, items: &[(&str, &str)]) -> String {
        let when = if text.contains("Dün") { r#","when":{"day_offset":-1}"# } else { "" };
        let said: Vec<String> = parts(text)
            .0
            .iter()
            .filter_map(|l| items.iter().find(|(words, _)| l.contains(words)))
            .map(|(_, metric)| format!(r#"{{"type":"metric"{when},"metric":{{{metric}}}}}"#))
            .take(max_items())
            .collect();
        format!(r#"{{"items":[{}]}}"#, said.join(","))
    }

    const LOG: [(&str, &str); 9] = [
        ("saat uyudum", r#""kind":"sleep","value":7,"unit":"h""#),
        ("adım", r#""kind":"steps","value":8000"#),
        ("litre su", r#""kind":"water","value":2,"unit":"l""#),
        ("kiloydum", r#""kind":"weight","value":82,"unit":"kg""#),
        ("Bench", r#""kind":"workout","exercise":"bench press","sets":3,"reps":8,"value":60,"unit":"kg""#),
        ("Squat", r#""kind":"workout","exercise":"squat","sets":5,"reps":5,"value":80,"unit":"kg""#),
        ("Deadlift", r#""kind":"workout","exercise":"deadlift","sets":3,"reps":5,"value":100,"unit":"kg""#),
        ("Row", r#""kind":"workout","exercise":"row","sets":3,"reps":10,"value":50,"unit":"kg""#),
        ("Press", r#""kind":"workout","exercise":"overhead press","sets":3,"reps":8,"value":40,"unit":"kg""#),
    ];

    #[test]
    fn a_measurement_keeps_the_day_the_whole_block_gave_it() {
        // review of Task 2, Important 1: the last sentence alone looks like today's
        let sentences = "Dün 7 saat uyudum. 8000 adım attım. 2 litre su içtim. 82 kiloydum. Bench 3x8 60 kg yaptım.";
        let (found, _) = read_with(sentences, &|t| log(t, &LOG));
        assert_eq!(days(&found), [Some(-1); 5]);
        let lines = "Dün antrenman yaptım\nBench 3x8 60 kg\nSquat 5x5 80 kg\nDeadlift 3x5 100 kg\nRow 3x10 50 kg\nPress 3x8 40 kg";
        let (found, _) = read_with(lines, &|t| log(t, &LOG));
        assert_eq!(days(&found), [Some(-1); 5]);
        // what only the pieces give is of that day too, and the first sentence's sleep counts once
        let (found, _) = read_with(&format!("{sentences} Squat 5x5 80 kg. Deadlift 3x5 100 kg."), &|t| log(t, &LOG));
        assert_eq!(days(&found), [Some(-1); 7], "{found:?}");
        let (found, _) = read_with(&format!("{lines}\nBench 3x8 60 kg\nSquat 5x5 80 kg"), &|t| log(t, &LOG));
        assert_eq!(days(&found), [Some(-1); 7], "the same sets again are more sets");
    }

    #[test]
    fn an_exercise_by_a_shorter_name_is_the_same_one() {
        // the real model: "bench press" in the whole block, "bench" in the line "Bench 3x8 60 kg"
        let block = "Bench 3x8 60 kg\nSquat 5x5 80 kg\nDeadlift 3x5 100 kg\nRow 3x10 50 kg\nPress 3x8 40 kg\nSquat 5x5 80 kg";
        let (found, _) = read_with(block, &|t| if t.lines().count() > 4 { log(t, &LOG) } else { log(t, &LOG).replace("bench press", "bench") });
        assert_eq!(found.extraction.items.len(), 6, "{found:?}");
    }

    #[test]
    fn a_task_keeps_the_day_the_whole_block_gave_it() {
        // a title in other words
        let task = |title: &str, when: &str| format!(r#"{{"type":"task","title":"{title}","when":{{{when}}}}}"#);
        let answer = |items: Vec<String>| format!(r#"{{"items":[{}]}}"#, items.join(","));
        let block = "Yarına yetişecekler\nFaturayı öde\nAnnemi ara\nÇöpü çıkar\nKitapları iade et\nRapor yaz";
        let (found, _) = read_with(block, &|text| {
            if text.lines().count() > 4 {
                answer(["Faturayı öde", "Annemi ara", "Çöpü çıkar", "Kitapları iade et", "Rapor yaz"].iter().map(|t| task(t, r#""day_offset":1"#)).collect())
            } else {
                answer(text.lines().filter(|l| !l.starts_with("Yarına")).map(|l| task(&l.replace("Rapor ", "Raporu "), "")).collect())
            }
        });
        assert_eq!(titles(&found), ["Faturayı öde", "Annemi ara", "Çöpü çıkar", "Kitapları iade et", "Rapor yaz"]);
        assert_eq!(days(&found), [Some(1); 5]);
        // day lines without a colon: the fourth task of Monday stood beside "Salı"
        let block = "Pazartesi\na işi\nb işi\nc işi\nd işi\nSalı\ne işi\nf işi";
        let (found, asked) = read_with(block, &|text| {
            let mut day = String::new();
            let mut items = Vec::new();
            // the small model lets the last day of a short text win
            let last = text.lines().rev().find(|l| ["Pazartesi", "Salı"].contains(l)).unwrap_or_default();
            for line in text.lines() {
                match line {
                    "Pazartesi" | "Salı" => day = line.to_owned(),
                    _ => {
                        let day = if text.lines().count() > 5 { day.as_str() } else { last };
                        items.push(task(line, if day == "Salı" { r#""weekday":"tue""# } else { r#""weekday":"mon""# }));
                    }
                }
            }
            items.truncate(max_items());
            answer(items)
        });
        let week: Vec<_> = found.extraction.items.iter().map(|i| i.when.as_ref().unwrap().weekday.unwrap()).collect();
        use crate::extraction::Weekday::{Mon, Tue};
        assert_eq!((titles(&found).len(), &week[..]), (6, &[Mon, Mon, Mon, Mon, Tue, Tue][..]));
        assert_eq!(asked[2], "Pazartesi\nd işi\nSalı\ne işi\nf işi", "a line that is only a day is a heading");
    }

    #[test]
    fn a_damaged_last_item_is_mended_by_its_piece() {
        // eval case ut-alti-cumle: the sixth sentence ended up inside the fifth item
        let damaged = r#"{"items":[{"type":"task","title":"İş 1"},{"type":"task","title":"İş 2"},{"type":"task","title":"İş 3"},{"type":"task","title":"İş 4"},
            {"type":"task","title":"İş 5","when":{"weekday":"mon"},"metric":{"kind":"workout","exercise":"iş 6","sets":1,"reps":1}}]}"#;
        let (found, _) = read_with(&numbered(6), &|text| if text.lines().count() > 4 { damaged.into() } else { tasks(text) });
        assert_eq!(titles(&found), ["İş 1", "İş 2", "İş 3", "İş 4", "İş 5", "İş 6"]);
        assert!(found.extraction.items.iter().all(|i| i.metric.is_none()));
        assert!(found.extraction.items[4].when.as_ref().unwrap().weekday.is_some());
    }

    #[test]
    fn a_measurement_in_a_repeated_heading_counts_once() {
        // review of Task 2, Important 2: five records of two litres
        let water = r#"{"type":"metric","when":{"day_offset":0},"metric":{"kind":"water","value":2,"unit":"l"}}"#;
        let with_water = |text: &str| {
            let mut items: Vec<String> = text.lines().filter(|l| l.contains("su içtim")).map(|_| water.to_owned()).collect();
            items.extend(text.lines().filter(|l| l.starts_with("İş")).map(|l| format!(r#"{{"type":"task","title":"{l}"}}"#)));
            items.truncate(max_items());
            format!(r#"{{"items":[{}]}}"#, items.join(","))
        };
        let drunk = |found: &Found| found.extraction.items.iter().filter(|i| i.kind == ItemType::Metric).count();
        for amount in ["2", "iki"] {
            let heading = format!("Bugün {amount} litre su içtim, yapılacaklar:");
            let (found, _) = read_with(&format!("{heading}\n{}", numbered(7)), &with_water);
            assert_eq!((found.extraction.items.len(), drunk(&found)), (8, 1), "{heading}");
            // and said again on a line of its own it is two more
            let (found, _) = read_with(&format!("{heading}\n{}\n{amount} litre su içtim", numbered(7)), &with_water);
            assert_eq!((found.extraction.items.len(), drunk(&found)), (9, 2), "{heading}");
        }
        let (found, _) = read_with(&format!("2 litre su içtim\n{}\n2 litre su içtim", numbered(7)), &with_water);
        assert_eq!(drunk(&found), 2);
    }

    #[test]
    fn a_measurement_in_another_unit_is_the_same_one() {
        // second review of Task 2, N2: the whole block gave litres and hours, the piece ml and minutes
        let metric = |kind: &str, value: i64, unit: &str| format!(r#"{{"type":"metric","metric":{{"kind":"{kind}","value":{value},"unit":"{unit}"}}}}"#);
        let answer = |text: &str, water: String, sleep: String| {
            let mut items = Vec::new();
            for line in text.lines() {
                match line {
                    l if l.contains("su içtim") => items.push(water.clone()),
                    l if l.contains("uyudum") => items.push(sleep.clone()),
                    l => items.push(format!(r#"{{"type":"task","title":"{l}"}}"#)),
                }
            }
            items.truncate(max_items());
            format!(r#"{{"items":[{}]}}"#, items.join(","))
        };
        let read = |block: &str| {
            let (found, _) = read_with(block, &|text| {
                if text.lines().count() > 5 {
                    answer(text, metric("water", 2, "l"), metric("sleep", 7, "h"))
                } else {
                    answer(text, metric("water", 2000, "ml"), metric("sleep", 420, "min"))
                }
            });
            found.extraction.items.iter().filter(|i| i.kind == ItemType::Metric).count()
        };
        assert_eq!(read(&format!("2 litre su içtim\n7 saat uyudum\n{}", numbered(5))), 2);
        // in a repeated heading, whose words say litres
        assert_eq!(read(&format!("Bugün 2 litre su içtim, yapılacaklar:\n{}", numbered(7))), 1);
    }

    #[test]
    fn two_plans_on_one_line_are_two() {
        // second review of Task 2, N4: the whole block gave one of them, the piece the other
        for (line, one, other) in [
            ("Süt al ve Ali'yi ara", "Süt al", "Ali'yi ara"),
            ("Süt al ve ekmek al", "Süt al", "Ekmek al"),
            ("Call Bob and call Ann", "Call Bob", "Call Ann"),
            ("Kargoyu gönder, faturayı gönder", "Kargoyu gönder", "Faturayı gönder"),
        ] {
            let (found, _) =
                read_with(&format!("{line}\n{}", numbered(6)), &|text| tasks(&text.replace(line, if text.lines().count() > 4 { one } else { other })));
            let all = titles(&found);
            assert!(all.len() == 8 && all.contains(&one) && all.contains(&other), "{all:?}");
        }
        // one plan in other words is one
        for (line, one, other) in [
            ("Fatura öde", "Faturayı öde", "Fatura öde"),
            ("Berberden randevu alınacak", "Berberden randevu al", "Berber randevusu"),
            ("Rapor yazılacak", "Rapor yaz", "Raporu yaz"),
            ("Dişçi randevusu", "Dişçi", "Dişçi randevusu"),
        ] {
            let (found, _) =
                read_with(&format!("{line}\n{}", numbered(6)), &|text| tasks(&text.replace(line, if text.lines().count() > 4 { one } else { other })));
            assert_eq!((titles(&found).len(), titles(&found)[0]), (7, one), "{:?}", titles(&found));
        }
    }

    #[test]
    fn a_full_piece_keeps_what_its_lines_forget() {
        // two tasks a line; asked about alone, the second line gives nothing
        let two = |text: &str| {
            let lines: Vec<&str> = if text == "İş 2" { Vec::new() } else { text.lines().collect() };
            let items = lines.iter().flat_map(|l| [format!("{l} a"), format!("{l} b")]).take(max_items());
            serde_json::json!({ "items": items.map(|t| serde_json::json!({ "type": "task", "title": t })).collect::<Vec<_>>() }).to_string()
        };
        let whole_unreadable = |text: &str| if text.lines().count() > 4 { "{".into() } else { two(text) };
        let (found, _) = read_with(&numbered(6), &whole_unreadable);
        assert_eq!(found.extraction.items.len(), 12, "{:?}", titles(&found));
    }

    #[test]
    fn a_measurement_the_pieces_forget_stays() {
        // the piece gave another measurement of the same kind
        let (found, _) = read_with("Sabah 1 litre su içtim\nİş 1\nİş 2\nİş 3\nAkşam 2 litre su içtim\nİş 4", &|text| {
            let water = |n: i64| format!(r#"{{"type":"metric","metric":{{"kind":"water","value":{n},"unit":"l"}}}}"#);
            let task = |n: i64| format!(r#"{{"type":"task","title":"İş {n}"}}"#);
            let items = if text.lines().count() > 4 {
                vec![water(1), task(1), task(2), task(3), water(2)]
            } else if text.starts_with("Sabah") && text.contains("İş 1") {
                vec![water(1), task(1), task(2), task(3)]
            } else {
                vec![task(4)]
            };
            format!(r#"{{"items":[{}]}}"#, items.join(","))
        });
        assert_eq!(found.extraction.items.len(), 6, "{found:?}");
    }

    #[test]
    fn at_most_24_more_calls_and_a_word_that_there_may_be_more() {
        // ruling R3: 2,000 characters of very short lines were 100 calls and more
        let (found, asked) = read_with(&numbered(300), &tasks);
        assert_eq!((asked.len(), found.extraction.items.len(), found.more), (1 + 24, 96, true));
        let (found, asked) = read_with(&numbered(96), &tasks);
        assert_eq!((asked.len(), found.extraction.items.len(), found.more), (1 + 24, 96, false));
        // every piece comes before the lines of any
        let two = |text: &str| {
            let items = text.lines().flat_map(|l| [format!("{l} a"), format!("{l} b")]).take(max_items());
            serde_json::json!({ "items": items.map(|t| serde_json::json!({ "type": "task", "title": t })).collect::<Vec<_>>() }).to_string()
        };
        let (found, asked) = read_with(&numbered(40), &two);
        assert_eq!((asked.len(), asked[10].starts_with("İş 37\n"), found.more), (1 + 24, true, true));
        assert!(found.extraction.items.len() >= 50, "{}", found.extraction.items.len());
    }

    #[test]
    fn a_sentence_with_a_full_answer_may_hold_more() {
        // ruling R4: it cannot be made smaller, and nothing is lost without a word
        assert!(read_with("Yarın market", &|_| tasks(&numbered(5))).0.more);
        assert!(!read_with("Yarın market", &|_| tasks(&numbered(4))).0.more);
        assert!(!read_with(&numbered(10), &tasks).0.more);
        let long = |text: &str| if text.contains("İş 6") { tasks(&numbered(5)) } else { tasks(text) };
        let (found, asked) = read_with(&numbered(6), &long);
        assert!(found.more);
        assert_eq!(asked.iter().filter(|t| *t == "İş 6").count(), 1);
        let (found, asked) = read_with(&numbered(5), &|text| if text == "İş 5" { tasks(&numbered(5)) } else { tasks(text) });
        assert_eq!((found.more, asked.len()), (true, 3), "a piece of one line is not asked about again");
    }

    #[test]
    fn a_piece_the_server_gives_up_on_costs_only_itself() {
        // ruling R5; an outage or a stop still ends the reading
        let failing = |error: fn() -> LlmError, block: &str, whole: &str| {
            let source = Source { block, section: block, reference: reference() };
            let mut calls = 0;
            let found = extract_block(&source, &mut |text| {
                calls += 1;
                if calls == 1 {
                    Ok(if whole.is_empty() { tasks(text) } else { whole.into() })
                } else {
                    Err(error())
                }
            });
            (found, calls)
        };
        for error in [|| LlmError::Timeout, || LlmError::Status(400), || LlmError::BadResponse] as [fn() -> LlmError; 3] {
            let (found, calls) = failing(error, &numbered(10), "");
            let found = found.unwrap();
            assert_eq!((found.extraction.items.len(), found.more, calls), (5, true, 2));
            let found = failing(error, &numbered(10), "{").0.unwrap();
            assert_eq!((found.extraction.items.len(), found.more, found.unreadable.is_some()), (0, false, true), "one entry in Review");
        }
        for error in [|| LlmError::Cancelled, || LlmError::Http("gone".into())] as [fn() -> LlmError; 2] {
            assert!(failing(error, &numbered(10), "").0.is_err());
        }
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
        assert_eq!(titles(&found), ["İş 1", "İş 2", "İş 3", "İş 4", "İş 5", "İş 6", "İş 7"]);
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
        // one sentence of a plan fills the answer and gives nothing: Review has nothing to say
        let (found, _) = read_with("Antrenman planı squat, bench, deadlift, row ve press 5x5", &|_| full.clone());
        assert_eq!(found, Found::default());
    }

    #[test]
    fn an_answer_that_stays_unreadable_is_kept_for_review() {
        let seen = |block: &str, answer: &dyn Fn(&str) -> String| {
            let found = read_with(block, answer).0;
            (found.extraction.items.len(), found.unreadable.is_some(), found.more)
        };
        assert_eq!(seen("Yarın market", &|_| "{".into()), (0, true, false));
        assert_eq!(seen(&numbered(6), &|_| "{".into()), (0, true, false), "the block once, not every line of it");
        assert_eq!(seen(&numbered(6), &|text| if text.contains("İş 3") { "{".into() } else { tasks(text) }), (5, true, false));
        assert_eq!(seen(&numbered(6), &|text| if text.lines().count() < 5 { "{".into() } else { tasks(text) }), (5, true, false));
        assert_eq!(seen(&numbered(6), &|text| if text.lines().count() > 4 { "{".into() } else { r#"{"items":[]}"#.into() }), (0, false, false));
    }
}
