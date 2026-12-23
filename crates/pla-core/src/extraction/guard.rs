//! Checks on the model's items that need the note's own words (nl-quality plan § 2). The model
//! read a pasted workout program ("Bench press: 4x4-6") as four workouts done today at 6 kg.

use chrono::{Datelike, NaiveDate};

use super::dates::coming_date;
use super::{ItemType, MetricKind, RawExtraction, RawItem, RawWhen, Weekday};

/// "4x4-6", "3-4x5", "3x8–10": a range of sets or repetitions belongs to a program, not to a
/// workout someone did (they did one number). The dash sits right between the numbers: "3x10 - 60
/// kg" is a log with a weight (final review I4).
fn has_rep_range(text: &str) -> bool {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let digits_end = |mut i: usize| {
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let spaces_end = |mut i: usize| {
        while i < chars.len() && chars[i] == ' ' {
            i += 1;
        }
        i
    };
    let is_dash = |i: usize| i < chars.len() && (chars[i] == '-' || chars[i] == '–');
    let is_times = |i: usize| i < chars.len() && "x×*".contains(chars[i]);
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() || (i > 0 && chars[i - 1].is_ascii_digit()) {
            i += 1;
            continue;
        }
        let a = digits_end(i);
        // N x N-N
        let b = spaces_end(a);
        if is_times(b) {
            let c = spaces_end(b + 1);
            let d = digits_end(c);
            if d > c && is_dash(d) && digits_end(d + 1) > d + 1 {
                return true;
            }
        }
        // N-N x N
        if is_dash(a) && digits_end(a + 1) > a + 1 {
            let e = spaces_end(digits_end(a + 1));
            if is_times(e) && digits_end(spaces_end(e + 1)) > spaces_end(e + 1) {
                return true;
            }
        }
        i = a.max(i + 1);
    }
    false
}

/// Turkish letters folded too: people type "deneyecegim" as often as "deneyeceğim".
fn words(text: &str) -> Vec<String> {
    crate::index::loose_words(text)
}

/// A plan or program, word for word: not "plank", "planlama", "programming" or "Bulgarian split
/// squat" (final review I4).
fn names_a_plan(text: &str) -> bool {
    const PLAN: [&str; 14] =
        ["program", "programi", "programim", "programimiz", "programs", "plan", "plani", "planim", "planimiz", "plans", "routine", "rutin", "rutinim", "split"];
    let w = words(text);
    w.iter().enumerate().any(|(i, x)| PLAN.contains(&x.as_str()) && !(x == "split" && w.get(i + 1).is_some_and(|n| n == "squat")))
}

/// A workout still to come: a future verb or "haftaya" in the block, and no past verb ("yaptım", "did")
/// that would make it a log written beside a plan for later.
fn is_future(text: &str) -> bool {
    let w = words(text);
    let past =
        w.iter().any(|x| x.len() > 4 && ["dim", "dum", "tim", "tum"].iter().any(|e| x.ends_with(e)) || ["did", "done", "finished"].contains(&x.as_str()));
    !past
        && w.iter().any(|w| {
            ["acagim", "ecegim", "acagiz", "ecegiz", "acak", "ecek"].iter().any(|e| w.ends_with(e) && w.len() > e.len() + 1) || w == "will" || w == "haftaya"
        })
}

/// Whether the note gives a weight unit at all; without one a workout's number is not kilograms.
fn names_a_weight(text: &str) -> bool {
    words(text).iter().any(|w| {
        (w.starts_with("kg")
            || (w.starts_with("kilo") && !w.starts_with("kilomet"))
            || w == "lb"
            || w == "lbs"
            || w.starts_with("pound")
            || w.starts_with("libre"))
            || (w.ends_with("kg") && w.trim_end_matches("kg").chars().all(|c| c.is_ascii_digit() || c == '.' || c == ','))
    })
}

const GOAL: [&str; 6] = ["hedef", "istiyor", "olmak", "goal", "target", "want"];

/// The numbers written in `text`, "82,5" and "82.5" as one.
fn numbers(text: &str) -> Vec<f64> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || ((chars[j] == ',' || chars[j] == '.') && chars.get(j + 1).is_some_and(char::is_ascii_digit)))
            {
                j += 1;
            }
            let n: String = chars[i..j].iter().map(|c| if *c == ',' { '.' } else { *c }).collect();
            out.extend(n.parse::<f64>().ok());
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// The parts of a sentence: "bugün 82 kiloyum, 75 olmak istiyorum" is two.
fn clauses(text: &str) -> Vec<&str> {
    let mut clauses = vec![text];
    for sep in [", ", "; ", " ama ", " but ", " ve ", " and "] {
        clauses = clauses.iter().flat_map(|c| c.split(sep)).collect();
    }
    clauses
}

/// The body weight `value` is the one wished for: it sits in the clause with the goal word ("75 kilo
/// olmak istiyorum", "hedefim 75 kiloya inmek"); "bugün 82 kiloyum, 75 olmak istiyorum" keeps 82
/// (final review I4).
fn is_goal_value(text: &str, value: Option<f64>) -> bool {
    let lower = text.to_lowercase();
    let clauses = clauses(&lower);
    let goals: Vec<&&str> = clauses.iter().filter(|c| GOAL.iter().any(|g| c.contains(g))).collect();
    match value {
        None => !goals.is_empty(),
        Some(v) => goals.iter().any(|c| numbers(c).iter().any(|n| (n - v).abs() < 1e-9)),
    }
}

/// The part of `note` a block belongs to: the lines between blank lines around it, as a slice of
/// the note (byte positions kept while splitting, final review M5). A list item is a block of its
/// own, so "- Squat: 4x5" alone does not show that "- Deadlift: 3-4x5" next to it makes the whole
/// list a program (seen in the real window).
pub fn section_of<'a>(note: &'a str, block: &'a str) -> &'a str {
    let wanted = block.trim().replace('\r', "");
    if wanted.is_empty() {
        return block;
    }
    let mut start: Option<usize> = None;
    let mut offset = 0;
    let mut sections: Vec<(usize, usize)> = Vec::new();
    for line in note.split_inclusive('\n') {
        let blank = line.trim().is_empty();
        match (blank, start) {
            (false, None) => start = Some(offset),
            (true, Some(s)) => {
                sections.push((s, offset));
                start = None;
            }
            _ => {}
        }
        offset += line.len();
    }
    if let Some(s) = start {
        sections.push((s, note.len()));
    }
    sections.iter().map(|(s, e)| &note[*s..*e]).find(|s| s.replace('\r', "").contains(&wanted)).unwrap_or(block)
}

const WEEKDAYS: [&str; 14] =
    ["pazartesi", "sali", "çarşamba", "perşembe", "cuma", "cumartesi", "pazar", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];

const MONTHS: [&str; 24] = [
    "ocak",
    "şubat",
    "mart",
    "nisan",
    "mayis",
    "haziran",
    "temmuz",
    "ağustos",
    "eylül",
    "ekim",
    "kasim",
    "aralik",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn starts_with_any(word: &str, beginnings: &[&str]) -> bool {
    beginnings.iter().any(|b| word.starts_with(b))
}

/// Whether `word`, one of `key_words`, is one of `names`, bare or with a case ending: "salıya",
/// "cumadan", "mondays". Not a word that only begins like it: "Pazarlama", "Mayonez". The name counts
/// without its Turkish letters too ("carsamba"), but "Nişan" is not "Nisan".
fn is_one_of(word: &str, names: &[&str]) -> bool {
    const ENDINGS: [&str; 19] = ["", "a", "e", "ya", "ye", "da", "de", "ta", "te", "dan", "den", "tan", "ten", "nin", "ki", "ku", "lari", "leri", "s"];
    let ends = |name: &str| word.strip_prefix(name).is_some_and(|end| ENDINGS.contains(&crate::index::loose(end).as_str()));
    names.iter().any(|name| ends(name) || ends(&crate::index::loose(name)))
}

fn is_month(word: &str) -> bool {
    is_one_of(word, &MONTHS)
}

fn is_number(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_digit())
}

const PARTS_OF_DAY: [&str; 4] = ["aksam", "sabah", "gece", "oglen"];

/// Whether this word, one of `key_words`, is a day: "pazartesi", "yarına", "dün", "yesterday".
fn is_a_day(word: &str) -> bool {
    is_one_of(word, &WEEKDAYS)
        || is_one_of(word, &["yarin", "bugün"])
        || ["dun", "dunku", "today", "tomorrow", "yesterday", "tonight"].contains(&crate::index::loose(word).as_str())
}

/// Whether `line` says which day it is about: "Dün antrenman yaptım", "25 Aralık planı".
pub(super) fn names_a_day(line: &str) -> bool {
    crate::index::key_words(line).iter().any(|w| is_a_day(w) || is_month(w))
}

/// Whether `line` is a day and nothing else: "Pazartesi", "Salı günü", "25 Aralık Cuma".
pub(super) fn is_only_a_day(line: &str) -> bool {
    names_a_day(line) && crate::index::key_words(line).iter().all(|w| is_a_day(w) || is_month(w) || is_number(w) || w == "günü" || w == "gunu")
}

/// Whether a clock time may follow this word: "saat 9", "akşam yedide", "at one".
fn leads_to_an_hour(word: &str) -> bool {
    word == "saat" || word == "at" || starts_with_any(word, &PARTS_OF_DAY)
}

/// Whether the hour of a plan may follow this word, one of `key_words`: "cuma 14: dişçi",
/// "25 Aralık 14:", "25.12 14:", "öğleden sonra 3:".
fn dates_a_plan(word: &str) -> bool {
    leads_to_an_hour(&crate::index::loose(word)) || is_number(word) || is_month(word) || is_a_day(word) || word == "haftaya" || word == "sonra"
}

/// The hours `sentence` may name in digits, with the minutes when they are written together
/// ("1430"). Not a heading's number: "Bahçe düzeni 5: domates" became a task at 05:00. A number that
/// starts its line or follows a day ("9: toplantı", `dates_a_plan`) is the hour of a plan.
fn hours_in_digits(sentence: &str) -> Vec<(u32, Option<u32>)> {
    let c: Vec<char> = sentence.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let end = (i..c.len()).find(|&j| !c[j].is_ascii_digit()).unwrap_or(c.len());
        let minutes = i >= 2 && matches!(c[i - 1], ':' | '.') && c[i - 2].is_ascii_digit();
        let labels = c.get(end) == Some(&':') && c.get(end + 1).is_none_or(|n| n.is_whitespace());
        let before = crate::index::key_words(&c[..i].iter().collect::<String>());
        // "cuma günü 14:", "Aralık'ta 14:"
        let heading = labels && before.iter().rfind(|w| !["günü", "gunu", "da", "de", "ta", "te"].contains(&w.as_str())).is_some_and(|w| !dates_a_plan(w));
        if !minutes && !heading {
            match (end - i, c[i..end].iter().collect::<String>().parse::<u32>()) {
                (1 | 2, Ok(n)) if n <= 24 => out.push((n, None)),
                (3 | 4, Ok(n)) => out.push((n / 100, Some(n % 100))),
                _ => {}
            }
        }
        i = end;
    }
    out
}

/// A number up to twelve, or twenty, spelled out in either language, with a Turkish case ending:
/// "yedi", "yedide", "seven". "On" is ten.
fn spelled(word: &str) -> Option<u32> {
    const TR: [(&str, u32); 14] = [
        ("bir", 1),
        ("iki", 2),
        ("uc", 3),
        ("dort", 4),
        ("dord", 4),
        ("bes", 5),
        ("alti", 6),
        ("yedi", 7),
        ("sekiz", 8),
        ("dokuz", 9),
        ("on", 10),
        ("onbir", 11),
        ("oniki", 12),
        ("yirmi", 20),
    ];
    const ENDINGS: [&str; 17] = ["", "de", "da", "te", "ta", "e", "a", "ye", "ya", "den", "dan", "ten", "tan", "i", "u", "yi", "yu"];
    TR.iter().find(|(n, _)| word.strip_prefix(n).is_some_and(|end| ENDINGS.contains(&end))).map(|(_, n)| *n)
}

fn spelled_in_english(word: &str) -> Option<u32> {
    const EN: [&str; 12] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    EN.iter().position(|n| word == *n).map(|n| n as u32 + 1)
}

/// The numbers `text` holds, in digits ("8.000" is 8 and 8000) or spelled out.
pub(super) fn amounts(text: &str) -> Vec<f64> {
    let mut out = numbers(text);
    out.extend(numbers(&text.replace(['.', ','], "")));
    out.extend(words(text).iter().filter_map(|w| spelled(w).or_else(|| spelled_in_english(w))).map(f64::from));
    out
}

/// Whether two lines have a word in common, numbers apart.
pub(super) fn share_a_word(a: &str, b: &str) -> bool {
    let b = words(b);
    words(a).iter().any(|w| !is_number(w) && spelled(w).is_none() && b.contains(w))
}

/// Whether every word of the shorter title begins like one of the longer: "Berber randevusu" and
/// "Berberden randevu al". Not "Süt al" and "Ekmek al", two plans of one line.
pub(super) fn is_in_other_words(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    let (few, many) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !few.is_empty() && few.iter().all(|x| many.iter().any(|y| alike(x, y)))
}

/// Whether two words, not numbers, begin alike (five letters: Turkish endings vary).
fn alike(x: &str, y: &str) -> bool {
    let stem = |w: &str| w.chars().take(5).collect::<String>();
    x == y || !is_number(x) && !is_number(y) && (stem(x).starts_with(&stem(y)) || stem(y).starts_with(&stem(x)))
}

/// `is_in_other_words` for the titles two devices gave one paragraph, where a wrong yes hides a task
/// (`sync::twins`): every word of each has its like in the other, a helping word apart. "Fatura
/// ödemesi" and "Faturayı öde", "Berber randevusu" and "Berberden randevu al"; not "Toplantı" and
/// "Toplantı notlarını gönder", "Ali'yi ara" and "Ali'ye yaz", "Su al" and "Sunum al".
pub(crate) fn is_the_same_task(a: &str, b: &str) -> bool {
    const HELPING: [&str; 13] = ["al", "yap", "et", "git", "katil", "the", "a", "an", "to", "my", "go", "do", "attend"];
    // a short word is the beginning of too many others: only an ending may follow it
    const ENDINGS: &str = "i u e a yi yu ye ya si su sini sunu in un nin nun im um mi mu de da te ta den dan ten tan le la yle yla \
                           s es ing lar ler lari leri larini lerini me ma mek mak mesi masi meyi mayi meye maya";
    let same = |x: &str, y: &str| {
        let (short, long) = if x.len() <= y.len() { (x, y) } else { (y, x) };
        let ending = |rest: &str| rest.is_empty() || ENDINGS.split_whitespace().any(|e| e == rest);
        alike(x, y) && (short.chars().count() > 4 || long.strip_prefix(short).is_some_and(ending))
    };
    let (a, b) = (words(a), words(b));
    let helps = |w: &String| HELPING.contains(&w.as_str());
    let alone = |from: &[String], in_the: &[String]| from.iter().filter(|x| !in_the.iter().any(|y| same(x, y))).cloned().collect::<Vec<_>>();
    let (a_more, b_more) = (alone(&a, &b), alone(&b, &a));
    // "Ali'ye git" and "Ali'den al" each have a word of their own
    (a_more.is_empty() || b_more.is_empty()) && a_more.iter().chain(&b_more).all(helps) && a.iter().any(|w| !helps(w) && !a_more.contains(w))
}

/// The hours spelled out: "akşam yedide", "sekiz buçukta", "on dörtte", "at seven", "half past six".
/// "Bir" is also "a" and "on" is English too, so those two need a clock word beside them.
fn hours_in_words(w: &[String]) -> Vec<u32> {
    let mut out = Vec::new();
    for (i, x) in w.iter().enumerate() {
        let next = w.get(i + 1).map(String::as_str).unwrap_or_default();
        let clock = i > 0 && leads_to_an_hour(&w[i - 1]);
        match spelled(x) {
            Some(1) if !clock && !next.starts_with("bucuk") => {}
            Some(tens @ (10 | 20)) if spelled(next).is_some_and(|n| n < 10) && (x == "on" || x == "yirmi") => {
                out.extend(spelled(next).map(|n| tens + n)); // "on beşte", "yirmi birde"
            }
            Some(10) => {
                // "onu" and "ona" are him and to him
                if (x == "on" || x == "onda") && (clock || next.starts_with("bucuk")) {
                    out.push(10);
                }
            }
            found => out.extend(found),
        }
        out.extend(spelled_in_english(x).filter(|n| *n > 1 || clock));
    }
    out
}

/// Whether `sentence` gives the clock time the model wrote ("HH:MM"): its hour in digits or words, of
/// the morning or the evening ("8'de" is 08:00 or 20:00), or a word that is one ("öğlen", "noon",
/// "gece yarısı", "midnight"). "Yatmadan" or "akşam" alone is no time; the model wrote 22:00 for it
/// (the owner's report). The assistant does much the same with `without_made_up_time`.
fn states_time(sentence: &str, time: &str) -> bool {
    let Some((h, m)) = time.split_once(':').and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?))) else {
        return true; // no clock time at all: validation sends it to Review
    };
    let w = words(sentence);
    let says = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    if (12..=13).contains(&h) && (says(&["noon"]) || w.iter().any(|x| x.starts_with("oglen"))) {
        return true;
    }
    if h == 0 && (says(&["midnight"]) || w.windows(2).any(|p| p[0] == "gece" && p[1].starts_with("yarisi"))) {
        return true;
    }
    let to_the_next = m >= 30 || says(&["ceyrek", "kala", "quarter"]); // "6'ya çeyrek kala" is 5:45
    let is_hour = |n: u32| n % 12 == h % 12 || to_the_next && n % 12 == (h + 1) % 12;
    hours_in_digits(sentence).into_iter().any(|(n, minutes)| minutes.map_or(is_hour(n), |minutes| n % 12 == h % 12 && minutes == m))
        || hours_in_words(&w).into_iter().any(is_hour)
}

/// Whether the block says anything about steps: "adım", "step", "pedometre", or a walk with a count in
/// thousands and no other unit ("Bugün 10 bin yürüdüm"). The model turned "5 km koştum" into 5,000 of
/// them.
fn names_steps(text: &str) -> bool {
    const UNITS: &str = "km m mi mile miles dk min mins minute minutes sa h hour hours tur lap laps";
    let bare = |w: &String| w.trim_start_matches(|c: char| c.is_ascii_digit()).to_owned(); // "8500adım", "5km"
    let walked = |c: &str| {
        let w: Vec<String> = words(c).iter().map(bare).collect();
        let unit = |w: &String| UNITS.split(' ').any(|u| w == u) || starts_with_any(w, &["kilomet", "metre", "meter", "dakika", "saat"]);
        // "9.500" and "9,500" are thousands
        let digits: String = c.chars().filter(|c| !matches!(c, '.' | ',')).collect();
        let thousands = w.iter().any(|w| w == "bin" || w == "thousand") || words(&digits).iter().any(|n| n.len() > 3 && is_number(n));
        w.iter().any(|w| starts_with_any(w, &["yurudu", "yurumus"]) || w == "walked") && thousands && !w.iter().any(unit)
    };
    words(text).iter().map(bare).any(|w| w.starts_with("adim") || w == "step" || w == "steps" || w.starts_with("pedomet"))
        || sentences(text).into_iter().flat_map(clauses).any(walked)
}

/// Whether two words stand one after the other in `w`.
fn has_pair(w: &[String], pairs: &[(&str, &str)]) -> bool {
    w.windows(2).any(|p| pairs.iter().any(|(a, b)| p[0] == *a && p[1] == *b))
}

/// Whether the note says which year the date in `sentence` is in: the year itself ("15 Şubat 2026",
/// "15.02.26"), "geçen yıl", "bu yıl", "last year", or a year above it in `section` ("2026 sınav
/// takvimi"). The year of another day there ("23.12.2026") says nothing about this one.
fn states_a_year(sentence: &str, section: &str, year: i32) -> bool {
    const NAMED: [(&str, &str); 6] = [("gecen", "yil"), ("gecen", "sene"), ("bu", "yil"), ("bu", "sene"), ("last", "year"), ("this", "year")];
    let w = words(sentence);
    let (long, short) = (year.to_string(), format!("{:02}", year % 100));
    let as_numbers = sentence.split(|c: char| !(c.is_ascii_digit() || "./-".contains(c))).any(|date| {
        let parts: Vec<&str> = date.split(['.', '/', '-']).filter(|p| !p.is_empty()).collect();
        parts.len() == 3 && parts[2] == short
    });
    let above = section.lines().any(|line| {
        let around = crate::index::key_words(line);
        let of_a_day = |w: Option<&String>| w.is_some_and(|w| is_number(w) || is_month(w));
        let alone = |i: usize| !of_a_day(i.checked_sub(1).and_then(|i| around.get(i))) && !around.get(i + 1).is_some_and(|w| is_number(w));
        (0..around.len()).any(|i| around[i].starts_with(&long) && alone(i))
    });
    as_numbers || w.iter().any(|x| x.starts_with(&long)) || has_pair(&w, &NAMED) || above
}

/// Whether the part of `sentence` that holds the day of the month tells of the past: "15 Mart'ta araba
/// muayenesi vardı, belgeyi bul". The date is then no coming one. Only where a verb stands, and only
/// endings no noun has ("daydı", "mıştık", "yorduk") or a well-known verb: "son taksidi", "hindi",
/// "yurdu" and "matematik" end like one, and a task left in the past is lost. What was done for that
/// day ("12 Haziran'a randevu aldım", "12 Haziran için bilet aldık") leaves it to come.
fn tells_of_the_past(sentence: &str, day: u32) -> bool {
    const ENGLISH: [&str; 6] = ["was", "were", "had", "did", "went", "ago"];
    const ENDINGS: &str = "daydi deydi taydi teydi misti mustu yordu";
    const VERBS: &str = "vardi yoktu oldu aldi etti gitti geldi yapti yapildi verdi girdi bitti basladi tanisti \
                         tasidi tasindi bulustu gorustu konustu gordu izledi okudu yazdi bitirdi tamamladi odedi satti kazandi kaybetti evlendi \
                         dogdu yatti kalkti uyudu calisti degistirdi degisti ugradi aradi sordu gonderdi basvurdu gecti kacirdi kutladi yuzdu \
                         kostu yurudu buldu anlasti imzaladi dustu kirildi bozuldu edildi acildi kapandi katildi dondu ogrendi zordu guzeldi";
    // alone also a noun or a number, or said of the days left: "çıktı", "yedi", "10 gün kaldı"
    const WITH_PERSON: &str = "kaldi cikti yedi icti kurdu indi bindi acti";
    let past = |w: &String| {
        let person = |rest: &str| ["m", "k", "n", "niz", "nuz", "lar", "ler"].contains(&rest);
        VERBS.split_whitespace().any(|verb| w.strip_prefix(verb).is_some_and(|rest| rest.is_empty() || person(rest)))
            || WITH_PERSON.split_whitespace().any(|verb| w.strip_prefix(verb).is_some_and(person))
            || ENDINGS.split_whitespace().any(|end| w.rfind(end).is_some_and(|at| w.len() == at + end.len() || person(&w[at + end.len()..])))
    };
    let still_to_come = |w: &[String]| {
        const TO: &str = "a e ya ye na ne ina ine una une sina sine icin";
        let to_it = |x: &String| is_month(x) && x.ends_with(['a', 'e']) && !["da", "de", "ta", "te"].iter().any(|e| x.ends_with(e));
        w.iter().any(to_it) || w.windows(2).any(|p| (is_month(&p[0]) || is_number(&p[0])) && TO.split(' ').any(|to| p[1] == to))
    };
    clauses(sentence).into_iter().filter(|c| numbers(c).iter().any(|n| n.trunc() == f64::from(day))).any(|c| {
        let w = words(c);
        w.last().is_some_and(past) && !still_to_come(&w) || w.iter().any(|w| ENGLISH.contains(&w.as_str()))
    })
}

/// Whether `sentence` puts its item on the day it is written: "bugün", "bu akşam", "tonight", "now".
/// A part of the day alone does not: "bir ara akşam yemeğine gidelim".
fn names_today(sentence: &str) -> bool {
    const WORDS: [&str; 6] = ["simdi", "hemen", "birazdan", "today", "tonight", "now"];
    let w = words(sentence);
    w.iter().any(|w| w.starts_with("bugun") || WORDS.contains(&w.as_str()))
        || w.windows(2).any(|p| p[0] == "bu" && starts_with_any(&p[1], &PARTS_OF_DAY) || p[0] == "this" && is_part_of_day(&p[1]))
}

fn is_part_of_day(word: &str) -> bool {
    starts_with_any(word, &PARTS_OF_DAY) || ["ogleden", "morning", "afternoon", "evening", "noon", "midnight"].contains(&word)
}

/// Whether a workout of `piece` the model gave no day is yesterday's. Its own sentence says so where
/// the sets begin ("Dün bench 3x8, squat 5x5", not "Dün dinlendim, squat 5x5"), or the first line
/// does and is a heading or about training ("Dün antrenman yaptım" above the sets). When the text
/// names any other day it stays today's.
fn is_yesterdays(piece: &str, exercise: &str) -> bool {
    const TRAINING: [&str; 6] = ["antrenman", "idman", "spor", "workout", "training", "gym"];
    let says_it = |text: &str| words(text).iter().any(|w| w == "dun" || w == "yesterday");
    let is_other = |w: &String| !says_it(w) && (is_a_day(w) || is_month(w));
    let all = sentences(piece);
    if crate::index::key_words(piece).iter().any(is_other) || all.iter().any(|s| !says_it(s) && words(s).iter().any(|w| is_part_of_day(w))) {
        return false;
    }
    let own: Vec<&&str> = all.iter().filter(|s| all.len() == 1 || share_a_word(s, exercise)).collect();
    let begins = |s: &&&str| clauses(s).first().is_some_and(|c| says_it(c) && !amounts(c).is_empty());
    if !own.is_empty() && own.iter().all(begins) {
        return true;
    }
    let Some((first, _)) = piece.trim_start().split_once('\n').filter(|(first, _)| says_it(first)) else { return false };
    let w = words(first);
    let denied = w.iter().any(|w| w.contains("madi") || w.contains("medi") || w == "t" || w == "not" || w == "no");
    first.trim_end().ends_with(':') || is_only_a_day(first) || !denied && w.iter().any(|w| starts_with_any(w, &TRAINING))
}

/// "Bir ara", "bir gün", "sometime", "one day": no day at all.
fn is_sometime(sentence: &str) -> bool {
    let w = words(sentence);
    w.iter().any(|x| x == "sometime" || x == "someday") || has_pair(&w, &[("bir", "ara"), ("bi", "ara"), ("bir", "gun"), ("one", "day"), ("some", "day")])
}

/// Whether `sentence` asks PLA to remind the user: "hatırlat", "bana hatırlatır mısın", "unutma",
/// "remind me", "don't forget". Not a report ("hatırladım", "unuttum"), someone else's reminder
/// ("Ali hatırlattı", "Ali'ye hatırlatmam lazım") or the noun ("hatırlatma ekranı").
fn asks_to_be_reminded(sentence: &str) -> bool {
    const VERBS: [&str; 9] =
        ["hatirlat", "hatirlatin", "hatirlatsana", "hatirlativer", "hatirlatirsin", "hatirlatirsan", "hatirlatirsaniz", "hatirlatmani", "hatirlatmanizi"];
    const ASKED: [(&str, &str); 6] =
        [("hatirlatir", "misin"), ("hatirlatir", "misiniz"), ("hatirlatabilir", "misin"), ("remind", "me"), ("remind", "us"), ("dont", "forget")];
    const MAKE: [&str; 5] = ["kur", "ekle", "ayarla", "olustur", "koy"];
    const TRIPLES: [[&str; 3]; 10] = [
        ["don", "t", "forget"],
        ["do", "not", "forget"],
        ["mustn", "t", "forget"],
        ["must", "not", "forget"],
        ["shouldn", "t", "forget"],
        ["should", "not", "forget"],
        ["s", "not", "forget"], // let's
        ["set", "a", "reminder"],
        ["add", "a", "reminder"],
        ["create", "a", "reminder"],
    ];
    // unutma, unutmayın, unutmayalım, unutmayayım, unutmamalıyım, unutmamam (lazım), unutmamak; not
    // "Ali unutmasın"
    const FORGET_NOT: [&str; 8] = ["", "yin", "yalim", "yayim", "mali", "maliyim", "mam", "mak"];
    let w = words(sentence);
    let label = crate::index::loose(sentence.trim_start());
    // "hatırlatma kur", "hatırlatıcı oluşturur musun"
    let made = |p: &[String]| {
        (p[0] == "hatirlatma" || p[0] == "hatirlatici") && MAKE.iter().any(|m| p[1].strip_prefix(m).is_some_and(|end| ["", "r", "ar", "ur"].contains(&end)))
    };
    w.iter().any(|x| VERBS.contains(&x.as_str()) || x.strip_prefix("unutma").is_some_and(|end| FORGET_NOT.contains(&end)))
        || has_pair(&w, &ASKED)
        || w.windows(2).any(made)
        || w.windows(3).any(|p| TRIPLES.iter().any(|t| p.iter().eq(t.iter())))
        || starts_with_any(&label, &["hatirlatma:", "hatirlatici:", "reminder:"])
}

/// Whether `sentence` is nothing but that request: "Unutma!", "Bana hatırlat.", "Please don't forget!"
fn only_asks_to_be_reminded(sentence: &str) -> bool {
    const FILL: [&str; 22] = [
        "bana", "bunu", "bunlari", "lutfen", "sakin", "misin", "misiniz", "please", "don", "t", "do", "not", "me", "us", "it", "this", "set", "add", "create",
        "a", "kur", "ekle",
    ];
    asks_to_be_reminded(sentence)
        && words(sentence).iter().all(|w| FILL.contains(&w.as_str()) || starts_with_any(w, &["hatirlat", "unutma", "remind", "forget", "dont"]))
}

const ALL_DAYS: [Weekday; 7] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];

/// A habit sentence that names no day ("Her akşam yatmadan kelime tekrarı"): every day. The model
/// copied the days of the habit before it in the same paragraph (the owner's report).
fn every_day(sentence: &str) -> bool {
    let w = words(sentence);
    let names_a_day =
        crate::index::key_words(sentence).iter().any(|x| is_one_of(x, &WEEKDAYS)) || w.iter().any(|x| starts_with_any(x, &["hafta", "weekday", "weekend"]));
    let every = w.iter().any(|x| x == "her" || x == "hergun" || x == "every" || x == "daily" || x == "each");
    every && !names_a_day
}

/// The sentences of `text`, without the marks that end them.
fn sentences(text: &str) -> Vec<&str> {
    sentences_whole(text).into_iter().map(|s| s.trim_end_matches(['.', '!', '?', '\n'])).collect()
}

/// The sentences of `text` with their end marks: split at ".", "!", "?" and line ends, but not inside
/// "7.30" or "9 a.m. to". One that only asks to be reminded ("Yarın 9'da dişçi. Unutma!") belongs to
/// the sentence before it.
pub(super) fn sentences_whole(text: &str) -> Vec<&str> {
    let mut ends = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |k: usize| chars.get(k).map(|c| c.1.to_ascii_lowercase());
    for (k, &(i, c)) in chars.iter().enumerate() {
        let before = |n: usize| k.checked_sub(n).and_then(at);
        let decimal = before(1).is_some_and(|b| b.is_ascii_digit()) && at(k + 1).is_some_and(|n| n.is_ascii_digit());
        let half_day = |a: Option<char>, m: Option<char>| matches!(a, Some('a' | 'p')) && m == Some('m');
        // the first dot of "a.m.", and the second unless a new sentence follows
        let am_pm = half_day(before(1), at(k + 1)) && at(k + 2) == Some('.')
            || before(2) == Some('.')
                && half_day(before(3), before(1))
                && !chars[k + 1..].iter().find(|n| n.1 != ' ').is_none_or(|n| n.1.is_uppercase() || n.1 == '\n');
        if ".!?\n".contains(c) && !(c == '.' && (decimal || am_pm)) {
            ends.push(i + c.len_utf8());
        }
    }
    ends.push(text.len());
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    for end in ends {
        let sentence = &text[start..end];
        if sentence.chars().any(char::is_alphanumeric) {
            match out.last_mut() {
                Some(before) if only_asks_to_be_reminded(sentence) => before.1 = end,
                _ => out.push((start, end)),
            }
        }
        start = end;
    }
    out.into_iter().map(|(start, end)| &text[start..end]).collect()
}

/// The sentence of `block` an item titled `title` comes from: the one sharing the most word stems
/// (five letters: "spora" ~ "Spor"); the whole block when none shares one.
pub(super) fn sentence_of<'a>(block: &'a str, title: &str) -> &'a str {
    let stems = |s: &str| words(s).into_iter().map(|w| w.chars().take(5).collect::<String>()).collect::<std::collections::BTreeSet<_>>();
    let wanted = stems(title);
    let shared = |s: &&str| stems(s).iter().filter(|w| wanted.iter().any(|t| t.starts_with(w.as_str()) || w.starts_with(t.as_str()))).count();
    sentences(block).into_iter().map(|s| (shared(&s), s)).filter(|(n, _)| *n > 0).max_by_key(|(n, _)| *n).map_or(block, |(_, s)| s)
}

fn is_list_item(block: &str) -> bool {
    let t = block.trim_start();
    t.starts_with(['-', '*', '+', '•']) || t.split_once('.').is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Where the items come from: the block, its section of the note (`section_of`) and the date its
/// words are read from (FR-EXT-009).
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub block: &'a str,
    pub section: &'a str,
    pub reference: NaiveDate,
}

/// The items of `extraction`, the model's answer for `piece`, that the note supports. The piece is
/// the whole block or some of its lines (`extract_block`).
///
/// The block tells what kind of text it is: no workout from a program or plan, no workout weight it
/// does not state, no body weight that is a goal, no steps without a step word. A list item is judged
/// with its list; any other block on its own ("Sabah squat 5x5 100 kg yaptım" beside "akşam sinemaya
/// gideceğim" in one paragraph stays, final review I4). A time, a day and a reminder are kept as the
/// item's own sentence gives them, and so is the day of a workout (`is_yesterdays`).
pub fn guard(piece: &str, source: &Source<'_>, mut extraction: RawExtraction) -> RawExtraction {
    let Source { block, section, reference } = *source;
    let context = if is_list_item(block) { section } else { block };
    let program = has_rep_range(context) || names_a_plan(context) || is_future(block);
    // a pasted program's lines and its heading ("Güç 2 (Pazartesi)") are no tasks either: the real
    // window made a task "Güç" for Monday
    let program_section = section.lines().any(is_list_item) && (has_rep_range(section) || names_a_plan(section));
    let weight_named = names_a_weight(block);
    let own_sentence = |item: &RawItem| sentence_of(piece, item.title.as_deref().unwrap_or_default());
    let taken: Vec<&str> = extraction.items.iter().map(own_sentence).collect();
    // "Yarın 2 toplantım var. İlki 10'da": a sentence no item comes from may hold the time
    let others: Vec<&str> = sentences(piece).into_iter().filter(|s| !taken.contains(s)).collect();
    extraction.items.retain_mut(|item| {
        let own = own_sentence(item);
        if let Some(when) = item.when.as_mut() {
            let stated = |t: &String| states_time(own, t) || own.chars().any(|c| c.is_ascii_digit()) && others.iter().any(|s| states_time(s, t));
            when.time = when.time.take().filter(stated);
            if when.repeat.is_some() && every_day(own) {
                when.repeat = Some(ALL_DAYS.to_vec());
            }
            if item.kind != ItemType::Metric {
                // "bir ara" became a task for today
                if when.day_offset == Some(0) && when.time.is_none() && is_sometime(own) && !names_today(own) {
                    when.day_offset = None;
                }
                let written = when.date.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
                let open = |d: &NaiveDate| !states_a_year(own, section, d.year()) && !tells_of_the_past(own, d.day());
                if let Some(coming) = written.filter(open).and_then(|d| coming_date(d, reference)) {
                    when.date = Some(coming.to_string());
                }
                // only a reminder rings. A day the note does not give ("Faturayı ödemeyi hatırlat",
                // which the model puts on today) stays a task: a reminder without a date goes to Review
                let guessed = when.day_offset == Some(0) && when.time.is_none() && !names_today(piece) && !words(piece).iter().any(|w| is_part_of_day(w));
                let dated = when.day_offset.is_some() || when.weekday.is_some() || when.date.is_some() || when.time.is_some();
                if item.kind == ItemType::Task && when.repeat.is_none() && dated && !guessed && asks_to_be_reminded(own) {
                    item.kind = ItemType::Reminder;
                }
            }
        }
        // "bir ara hatırlat": no day will come of asking for one in Review
        if item.kind == ItemType::Reminder && is_sometime(own) && item.when.as_ref().is_none_or(|w| *w == RawWhen::default()) {
            item.kind = ItemType::Task;
        }
        if item.kind != ItemType::Metric {
            return !program_section;
        }
        let Some(m) = item.metric.as_mut() else { return true };
        match m.kind {
            Some(MetricKind::Workout) if program => false,
            Some(MetricKind::Workout) => {
                if item.when.as_ref().is_none_or(|w| *w == RawWhen::default()) && is_yesterdays(piece, m.exercise.as_deref().unwrap_or_default()) {
                    item.when = Some(RawWhen { day_offset: Some(-1), ..RawWhen::default() });
                }
                if !weight_named {
                    m.value = None;
                    m.unit = None;
                }
                true
            }
            Some(MetricKind::Weight) => !is_goal_value(block, m.value),
            Some(MetricKind::Steps) => names_steps(block),
            _ => true,
        }
    });
    extraction
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extraction::parse_extraction;

    fn workout(value: &str) -> String {
        format!(r#"{{"items":[{{"type":"metric","metric":{{"kind":"workout","exercise":"bench press","sets":4,"reps":4,{value}}}}}]}}"#)
    }

    /// Wednesday 23 December 2026, the day of the user test.
    fn reference() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()
    }

    fn guard(block: &str, section: &str, e: RawExtraction) -> RawExtraction {
        super::guard(block, &Source { block, section, reference: reference() }, e)
    }

    fn guard_one(text: &str, e: RawExtraction) -> RawExtraction {
        guard(text, text, e)
    }

    #[test]
    fn a_list_item_is_judged_with_its_list() {
        // the real window: "- Squat: 4x5" became a workout because its neighbour held the range
        let note = "Güç 1 (Pazar)
- Bench press: 4x4-6

Güç 2 (Pazartesi)
- Squat: 4x5
- Deadlift: 3-4x5 (RPE 8)
- Leg press: 4x5

Bugün bench press 4x6 60 kg yaptım.";
        let section = section_of(note, "- Squat: 4x5");
        assert!(section.starts_with("Güç 2") && section.contains("3-4x5"), "{section}");
        assert!(guard("- Squat: 4x5", section, parse_extraction(&workout(r#""value":0"#)).unwrap()).items.is_empty());
        let done = "Bugün bench press 4x6 60 kg yaptım.";
        assert_eq!(
            guard(done, section_of(note, done), parse_extraction(&workout(r#""value":60,"unit":"kg""#)).unwrap()).items.len(),
            1,
            "a log beside a program stays"
        );
    }

    #[test]
    fn a_program_gives_no_workouts() {
        // the owner's pasted program
        let text = "Güç 1 (Pazar)\n- Bench press: 4x4-6\n- Barbell row: 4x4-6";
        assert!(guard(text, text, parse_extraction(&workout(r#""value":6"#)).unwrap()).items.is_empty());
        for t in [
            "Deadlift: 3-4x5 (RPE 8)",
            "Leg curl: 3 x 8-10",
            "Antrenman planı:\nSquat 5x5",
            "Yarın bench press 4x6 80 kg deneyeceğim.",
            "Haftaya programım: pazartesi göğüs",
        ] {
            assert!(guard(t, t, parse_extraction(&workout(r#""value":80,"unit":"kg""#)).unwrap()).items.is_empty(), "{t}");
        }
    }

    #[test]
    fn a_workout_keeps_only_the_weight_the_note_states() {
        let kept = guard_one("Bugün bench press 4x4 60 kg yaptım", parse_extraction(&workout(r#""value":60,"unit":"kg""#)).unwrap());
        assert_eq!(kept.items[0].metric.as_ref().unwrap().value, Some(60.0));
        for t in ["bench press 4x4 60kg", "bench 4x4 60 kilo", "bench 4x4 at 135 lb"] {
            assert!(guard(t, t, parse_extraction(&workout(r#""value":60"#)).unwrap()).items[0].metric.as_ref().unwrap().value.is_some(), "{t}");
        }
        let dropped = guard_one("Bugün bench press 4x6 yaptım", parse_extraction(&workout(r#""value":6,"unit":"kg""#)).unwrap());
        let m = dropped.items[0].metric.as_ref().unwrap();
        assert_eq!((m.value, m.sets, m.reps), (None, Some(4), Some(4)), "sets and reps stay, the made-up weight goes");
    }

    #[test]
    fn a_goal_is_not_a_body_weight() {
        let weight = r#"{"items":[{"type":"metric","metric":{"kind":"weight","value":75,"unit":"kg"}}]}"#;
        assert!(guard_one("Hedefim 75 kiloya inmek", parse_extraction(weight).unwrap()).items.is_empty());
        assert!(guard_one("75 kilo olmak istiyorum", parse_extraction(weight).unwrap()).items.is_empty());
        assert_eq!(guard_one("Bugün 75 kiloyum", parse_extraction(weight).unwrap()).items.len(), 1);
    }

    #[test]
    fn the_review_cases_keep_real_workouts() {
        // final review I4: an exercise named like a plan, a log written with a dash, a future plan
        // elsewhere in the same paragraph
        let kept = |text: &str, value: &str| guard_one(text, parse_extraction(&workout(value)).unwrap()).items.len();
        assert_eq!(kept("plank 3x60 saniye yaptım", r#""value":0"#), 1);
        assert_eq!(kept("Bulgarian split squat 3x10 20 kg", r#""value":20,"unit":"kg""#), 1);
        assert_eq!(kept("Bench 3x10 - 60 kg", r#""value":60,"unit":"kg""#), 1);
        let day = "Sabah squat 5x5 100 kg yaptım.
Akşam sinemaya gideceğim.";
        let block = "Sabah squat 5x5 100 kg yaptım.
Akşam sinemaya gideceğim.";
        assert_eq!(
            guard(block, section_of(day, block), parse_extraction(&workout(r#""value":100,"unit":"kg""#)).unwrap()).items.len(),
            1,
            "done today, whatever is planned for tonight"
        );
        let log = "Sabah squat 5x5 100 kg yaptım.";
        assert_eq!(
            guard(
                log,
                section_of(
                    "Sabah squat 5x5 100 kg yaptım.

Akşam sinemaya gideceğim.",
                    log
                ),
                parse_extraction(&workout(r#""value":100,"unit":"kg""#)).unwrap()
            )
            .items
            .len(),
            1
        );
        let km = guard_one("5 kilometre koştum, bench 3x10", parse_extraction(&workout(r#""value":40,"unit":"kg""#)).unwrap());
        assert_eq!(km.items[0].metric.as_ref().unwrap().value, None, "kilometres are not kilograms (M6)");
    }

    #[test]
    fn a_weight_beside_a_goal_stays() {
        let weight = |v: &str| format!(r#"{{"items":[{{"type":"metric","metric":{{"kind":"weight","value":{v},"unit":"kg"}}}}]}}"#);
        assert_eq!(guard_one("bugün 82 kiloyum, 75 olmak istiyorum", parse_extraction(&weight("82")).unwrap()).items.len(), 1);
        assert!(guard_one("bugün 82 kiloyum, 75 olmak istiyorum", parse_extraction(&weight("75")).unwrap()).items.is_empty());
        assert_eq!(guard_one("82,5 kiloyum", parse_extraction(&weight("82.5")).unwrap()).items.len(), 1);
    }

    #[test]
    fn a_section_is_found_in_a_note_with_windows_line_ends() {
        // final review M5
        let note = "Güç 2
- Squat: 4x5
- Deadlift: 3-4x5

Başka
";
        assert!(section_of(note, "- Squat: 4x5").contains("3-4x5"));
    }

    #[test]
    fn a_program_heading_is_no_task() {
        let note = "Güç 2 (Pazartesi)
- Squat: 4x5
- Deadlift: 3-4x5

Pazartesi dişçi var.";
        let task = r#"{"items":[{"type":"task","title":"Güç","when":{"weekday":"mon","which":"this"}}]}"#;
        assert!(guard("Güç 2 (Pazartesi)", section_of(note, "Güç 2 (Pazartesi)"), parse_extraction(task).unwrap()).items.is_empty());
        let dentist = r#"{"items":[{"type":"task","title":"Dişçi","when":{"weekday":"mon","which":"this"}}]}"#;
        assert_eq!(
            guard("Pazartesi dişçi var.", section_of(note, "Pazartesi dişçi var."), parse_extraction(dentist).unwrap()).items.len(),
            1,
            "a task beside it stays"
        );
        let todo = "Yapılacaklar
- Faturayı öde
- Annemi ara";
        let pay = r#"{"items":[{"type":"task","title":"Faturayı öde"}]}"#;
        assert_eq!(guard("- Faturayı öde", section_of(todo, "- Faturayı öde"), parse_extraction(pay).unwrap()).items.len(), 1, "a to-do list is no program");
    }

    #[test]
    fn a_weekly_habit_passes_the_guard() {
        let habit = r#"{"items":[{"type":"task","title":"Spor","when":{"repeat":["sun","mon","wed","thu","fri"],"time":"20:00"}}]}"#;
        let e = guard_one("Her pazar pazartesi çarşamba perşembe cuma akşam 8'de spora gideceğim.", parse_extraction(habit).unwrap());
        assert_eq!(e.items.len(), 1);
    }

    #[test]
    fn a_time_the_block_does_not_state_goes() {
        // the owner's report: "yatmadan" became 22:00
        let habit = r#"{"items":[{"type":"task","title":"Kelime tekrarı","when":{"repeat":["mon"],"time":"22:00"}}]}"#;
        let e = guard_one("Her akşam yatmadan ingilizce kelime tekrarı yapacağım.", parse_extraction(habit).unwrap());
        assert_eq!(e.items[0].when.as_ref().unwrap().time, None);
        assert!(e.items[0].when.as_ref().unwrap().repeat.is_some(), "the days stay");
        // two habits in one paragraph: each item is judged by its own sentence
        let both = r#"{"items":[{"type":"task","title":"Spor","when":{"repeat":["mon"],"time":"20:00"}},{"type":"task","title":"İngilizce kelime tekrarı","when":{"repeat":["mon"],"time":"20:00"}}]}"#;
        for text in [
            "Her pazar pazartesi çarşamba perşembe cuma akşam 8 de spora gideceğim. Her akşam yatmadan ingilizce kelime tekrarı yapacağım.",
            "Her pazar pazartesi çarşamba perşembe cuma akşam 8 de spora gideceğim.Her akşam yatmadan ingilizce kelime tekrarı yapacağım.",
        ] {
            let e = guard_one(text, parse_extraction(both).unwrap());
            let times: Vec<Option<String>> = e.items.iter().map(|i| i.when.as_ref().unwrap().time.clone()).collect();
            assert_eq!(times, [Some("20:00".to_owned()), None], "{text}");
        }
        let half = r#"{"items":[{"type":"task","title":"Toplantı","when":{"day_offset":1,"time":"07:30"}}]}"#;
        assert!(guard_one("Yarın 7.30 toplantı. Sonra kahve.", parse_extraction(half).unwrap()).items[0].when.as_ref().unwrap().time.is_some());
        let at = |text: &str, time: &str| {
            let task = format!(r#"{{"items":[{{"type":"task","title":"x","when":{{"day_offset":1,"time":"{time}"}}}}]}}"#);
            guard_one(text, parse_extraction(&task).unwrap()).items[0].when.as_ref().unwrap().time.clone()
        };
        assert_eq!(at("yarın akşam 8 de spor", "20:00").as_deref(), Some("20:00"));
        assert_eq!(at("yarın öğlen yemek", "12:00").as_deref(), Some("12:00"), "a time word is a time");
        assert_eq!(at("lunch at noon tomorrow", "12:00").as_deref(), Some("12:00"));
        assert_eq!(at("yarın gece yarısı uçuş", "00:00").as_deref(), Some("00:00"));
        assert_eq!(at("call Ali at midnight", "00:00").as_deref(), Some("00:00"));
        assert_eq!(at("yarın sabah koşu", "07:00"), None);
    }

    #[test]
    fn a_habit_keeps_the_days_of_its_own_sentence() {
        // the model's answer in the owner's report: the second habit copied the first one's days
        let raw = r#"{"items":[{"type":"task","title":"Spor","when":{"repeat":["sun","mon","wed","thu","fri"],"time":"20:00"}},{"type":"task","title":"Kelime tekrarı","when":{"repeat":["sun","mon","wed","thu","fri"],"time":"22:00"}}]}"#;
        let text = "Her pazar pazartesi çarşamba perşembe cuma akşam 8 de spora gideceğim.Her akşam yatmadan ingilizce kelime tekrarı yapacağım.";
        let e = guard_one(text, parse_extraction(raw).unwrap());
        let days = |i: usize| e.items[i].when.as_ref().unwrap().repeat.clone().unwrap();
        use crate::extraction::Weekday::*;
        assert_eq!(days(0), [Sun, Mon, Wed, Thu, Fri], "named days stay");
        assert_eq!(days(1), [Mon, Tue, Wed, Thu, Fri, Sat, Sun], "\"her akşam\" is every day");
        // a sentence naming days, a weekend or no "her" keeps what the model wrote
        let one = |text: &str| {
            let habit = r#"{"items":[{"type":"task","title":"Kitap","when":{"repeat":["sat","sun"]}}]}"#;
            guard_one(text, parse_extraction(habit).unwrap()).items[0].when.as_ref().unwrap().repeat.clone().unwrap().len()
        };
        assert_eq!(one("Hafta sonu her sabah kitap okuyacağım."), 2);
        assert_eq!(one("Cumartesileri ve pazarları kitap okuyacağım."), 2);
        assert_eq!(one("Every weekend I will read a book."), 2);
        assert_eq!(one("Her gün kitap okuyacağım."), 7);
        assert_eq!(one("I will read a book every evening."), 7);
    }

    /// The date (or `when` as it is, for `day_offset`) the guard leaves on a task of `text`.
    fn when_of(text: &str, when: &str) -> crate::extraction::RawWhen {
        let task = format!(r#"{{"items":[{{"type":"task","title":"x","when":{when}}}]}}"#);
        guard_one(text, parse_extraction(&task).unwrap()).items.remove(0).when.unwrap()
    }

    fn kind_of(text: &str, title: &str, when: &str) -> ItemType {
        let task = format!(r#"{{"items":[{{"type":"task","title":"{title}","when":{when}}}]}}"#);
        guard_one(text, parse_extraction(&task).unwrap()).items[0].kind
    }

    #[test]
    fn two_devices_titles_of_one_task() {
        for (a, b) in [
            ("Fatura ödemesi", "Faturayı öde"),
            ("Fatura öde", "Faturayı ödemek"),
            ("Ali'yi ara", "Ali'yi aramak"),
            ("Berber randevusu", "Berberden randevu al"),
            ("Spor", "Spor yap"),
            ("Kirayı öde", "KİRA ÖDEMESİ"),
            ("Pay the rent", "Pay rent"),
            ("Rapor teslimi", "Raporu teslim et"),
        ] {
            assert!(is_the_same_task(a, b) && is_the_same_task(b, a), "{a} / {b}");
        }
        for (a, b) in [
            ("Ali'yi ara", "Ali'ye yaz"),
            ("Ali'ye git", "Ali'den al"),
            ("Ali'yi ara", "Veli'yi ara"),
            ("Süt al", "Ekmek al"),
            ("Su al", "Sunum al"),
            ("Al", "Al"),
            ("", ""),
            ("Toplantı", "Toplantı notlarını gönder"),
            ("Faturayı öde", "Faturayı iptal et"),
            ("Kargoyu al", "Kargoyu ver"),
            ("Rapor yaz", "Raporu yazdır"),
            ("Bölüm 3 oku", "Bölüm 4 oku"),
            ("Elektrik faturasını öde", "Su faturasını öde"),
            ("Elektrik faturasını öde", "Faturayı öde"),
            ("Call mom", "Don't call mom"),
        ] {
            assert!(!is_the_same_task(a, b) && !is_the_same_task(b, a), "{a} / {b}");
        }
    }

    #[test]
    fn steps_need_a_step_word() {
        // user test finding B-10: "Sabah 5 km koştum" became 5,000 steps
        let steps = |text: &str, value: u32| {
            let e = format!(r#"{{"items":[{{"type":"metric","metric":{{"kind":"steps","value":{value},"unit":"count"}}}}]}}"#);
            guard_one(text, parse_extraction(&e).unwrap()).items.len()
        };
        for (text, value) in [("Sabah 5 km koştum", 5000), ("Yürüyüş 3 km 40 dakika", 3000), ("Ran 5 km this morning.", 5000), ("Stepper 20 dakika", 20)] {
            assert_eq!(steps(text, value), 0, "{text}");
        }
        for (text, value) in [
            ("5 km koştum 6200 adım", 6200),
            ("12 bin adım attım bugün.", 12000),
            ("Bugün 8500adım", 8500),
            ("ADIM SAYISI: 9000", 9000),
            ("Adımlarım 7.400", 7400),
            ("pedometre 6400 diyor", 6400),
            ("The pedometer says 6400", 6400),
            ("Walked 9,500 steps today", 9500),
        ] {
            assert_eq!(steps(text, value), 1, "{text}");
        }
    }

    #[test]
    fn a_time_is_kept_only_when_the_sentence_gives_its_hour() {
        // user test finding B-10: "Bahçe düzeni 5: …" became a task at 05:00
        let time = |text: &str, time: &str| when_of(text, &format!(r#"{{"day_offset":1,"time":"{time}"}}"#)).time;
        for (text, written) in [
            ("Bahçe düzeni 5: domates ve biber fideleri", "05:00"),
            ("Bölüm 3:", "03:00"),
            ("Week 7: write the tests", "07:00"),
            ("3 kilo elma al", "09:00"),
            ("Yarın 2 kişi akşam yemeğine geliyor", "19:00"),
            ("15 Ocak 2027 sınav", "20:00"),
            ("Oda 204'e uğra", "14:00"),
            ("Akşam 730'da maç", "19:00"),
            ("Onu yarın ara", "10:00"),
            ("Bir kitap al yarın", "13:00"),
            ("Call Ali on Monday", "10:00"),
            ("Yarın öğlen yemek", "09:00"),
        ] {
            assert_eq!(time(text, written), None, "{text}");
        }
        for (text, written) in [
            ("Not: toplantı 14:30", "14:30"),
            ("7.30'da spor", "07:30"),
            ("Akşam 7.30'da spor", "19:30"),
            ("Yarın akşam 8 de spor", "20:00"),
            ("Saat 9: toplantı", "09:00"),
            ("9: toplantı", "09:00"), // a line of a day's plan starts with its hour
            ("Yarın 10: dişçi", "10:00"),
            ("Cuma 14: toplantı", "14:00"),
            ("Toplantı 1430'da", "14:30"),
            ("Yarın akşam 730'da maç var", "19:30"),
            ("Akşam 930 da film", "21:30"),
            ("Bugün akşam 830'da ilacı hatırlat", "20:30"),
            ("Dinner at 730 tomorrow", "19:30"),
            ("Call Bob at 530 pm tomorrow", "17:30"),
            ("Öğleden sonra 3: kuaför", "15:00"),
            ("25 Aralık 14: dişçi", "14:00"),
            ("25 Aralık'ta 14: dişçi", "14:00"),
            ("25.12 14: dişçi", "14:00"),
            ("Haftaya 14: dişçi", "14:00"),
            ("Cuma günü 14: dişçi", "14:00"),
            ("Gece 12'de uçuş", "00:00"),
            ("Yarın on beşte dişçi", "15:00"),
            ("Saat on dörtte dişçi", "14:00"),
            ("Yirmide maç var", "20:00"),
            ("Saat yirmi birde maç var", "21:00"),
            ("Saat 24'te yat", "00:00"),
            ("6'ya çeyrek kala servise bin", "17:45"),
            ("10'a 5 var, 9:55 treni", "09:55"),
            ("Akşam yedide spor", "19:00"),
            ("Yarın sekiz buçukta kahvaltı", "08:30"),
            ("Dörtte Ali'yle buluş", "16:00"),
            ("Saat birde yemek", "13:00"),
            ("Bir buçukta yemek", "13:30"),
            ("Akşam on birde uçuş", "23:00"),
            ("Saat on ikide yemek", "12:00"),
            ("Yarın öğlen yemek", "12:30"),
            ("Yarın gece yarısı uçuş", "00:00"),
            ("Lunch at noon tomorrow", "12:00"),
            ("Dentist at 3pm", "15:00"),
            ("Meeting at seven tomorrow", "19:00"),
            ("Dinner at half past six", "18:30"),
            ("Lunch at one", "13:00"),
            ("Yarın 9'da dişçi", "9 am"), // no clock time: validation says so
        ] {
            assert_eq!(time(text, written).as_deref(), Some(written), "{text}");
        }
    }

    #[test]
    fn a_time_may_stand_in_a_sentence_without_an_item() {
        // the title's words are in the first sentence, its hours in the second
        let two = r#"{"items":[{"type":"task","title":"Toplantı","when":{"day_offset":1,"time":"10:00"}},{"type":"task","title":"Toplantı","when":{"day_offset":1,"time":"15:00"}}]}"#;
        let e = guard_one("Yarın 2 toplantım var. İlki 10'da, ikincisi 15'te.", parse_extraction(two).unwrap());
        let times: Vec<_> = e.items.iter().map(|i| i.when.as_ref().unwrap().time.as_deref()).collect();
        assert_eq!(times, [Some("10:00"), Some("15:00")]);
        // but not in another item's sentence
        let copied = r#"{"items":[{"type":"task","title":"Spor","when":{"day_offset":1,"time":"20:00"}},{"type":"task","title":"Elma al","when":{"day_offset":1,"time":"20:00"}}]}"#;
        let e = guard_one("Yarın akşam 8'de spor. 3 kilo elma al.", parse_extraction(copied).unwrap());
        let times: Vec<_> = e.items.iter().map(|i| i.when.as_ref().unwrap().time.as_deref()).collect();
        assert_eq!(times, [Some("20:00"), None]);
    }

    #[test]
    fn a_word_that_begins_like_a_day_is_none() {
        // second review of Task 2, N5: a shopping list under "Mayonez" had a heading
        for word in ["Mayonez", "Nişan", "Pazarlama", "Martı", "Martin", "Dünya", "Salıncak", "Ocakbaşı", "Augustus"] {
            assert!(!names_a_day(word) && !is_only_a_day(word), "{word}");
            assert_eq!(hours_in_digits(&format!("{word} 5: domates")), [], "{word}");
        }
        for day in [
            "Pazartesi",
            "cumartesi",
            "Salı günü",
            "SALI",
            "Sali",
            "Çarşamba",
            "carsamba",
            "Perşembe",
            "Cumaya",
            "Pazardan",
            "25 Aralık Cuma",
            "15 Nisan",
            "3 Mart",
            "1 Mayıs",
            "Subat",
            "Ağustos",
            "agustos",
            "Yarın",
            "Yarına",
            "Bugün",
            "Dün",
            "Monday",
            "May 5",
            "December",
        ] {
            assert!(names_a_day(day) && is_only_a_day(day), "{day}");
        }
        for line in ["Yarınki işler", "Cumaları spor", "On Mondays", "Dünkü antrenman", "15 Şubat'ta sınav", "Pazartesiden beri", "Çarşambanın işleri"]
        {
            assert!(names_a_day(line) && !is_only_a_day(line), "{line}");
        }
    }

    #[test]
    fn a_workout_without_a_day_is_yesterdays_when_its_own_words_say_so() {
        // the model dates no workout: "Dün antrenman yaptım" and five exercises became today's
        let days_back = |text: &str, when: &str, metric: &str| {
            let item = format!(r#"{{"items":[{{"type":"metric"{when},"metric":{{{metric}}}}}]}}"#);
            let e = guard_one(text, parse_extraction(&item).unwrap());
            (reference() - crate::extraction::resolve_date(&e.items[0], reference()).unwrap().unwrap_or(reference())).num_days()
        };
        let squat = r#""kind":"workout","exercise":"squat","sets":5,"reps":5"#;
        for text in [
            "Dün squat 5x5 yaptım.",
            "Dün sabah squat 5x5 yaptım.",
            "Squat 5x5 yesterday",
            "Dün bench 3x8, squat 5x5 yaptım.",
            "Çok yorgunum. Dün squat 5x5 yaptım.",
            "Dün antrenman yaptım\nSquat 5x5",
            "Dün spora gittim\nBench 3x8\nSquat 5x5",
            "Dün:\nSquat 5x5",
            "Dün\nSquat 5x5",
            "Yesterday's workout\nSquat 5x5",
        ] {
            assert_eq!(days_back(text, "", squat), 1, "{text}");
            assert_eq!(days_back(text, r#","when":{}"#, squat), 1, "{text}");
        }
        for text in [
            "Squat 5x5 yaptım.",
            "Squat 5x5 yaptım. Dün dinlenmiştim.",
            "Squat 5x5 yaptım, dün dinlenmiştim.",
            "Dün dinlendim. Squat 5x5 yaptım.",
            "Dün dinlendim, squat 5x5 yaptım.",
            "Dün dinlendim\nSquat 5x5 yaptım",
            "Dün spor yapmadım\nSquat 5x5 yaptım",
            "Dün dinlendim, bugün squat 5x5 yaptım.",
            "Dün 7 saat uyudum. Squat 5x5 yaptım.",
            "Dün antrenman yaptım. Squat 5x5 yaptım.",
            "Dün antrenman yaptım\nBu sabah squat 5x5 yaptım",
            "Pazartesi dinlendim, dün koştum. Squat 5x5 yaptım.",
            "Squat 5x5 yaptım. Dün squat 3x5 yapmıştım.",
            "Squat 5x5 yaptım, dünkü gibi.",
        ] {
            assert_eq!(days_back(text, "", squat), 0, "{text}");
        }
        assert_eq!(days_back("Dün squat 5x5 yaptım.", r#","when":{"day_offset":-3}"#, squat), 3, "a day the model gave stays");
        // second review of Task 2, N1: anything else is today's, as the model leaves it
        for (text, metric) in [
            ("Dün toplantı vardı. 8 saat uyudum.", r#""kind":"sleep","value":8,"unit":"h""#),
            ("Dün yorgundum. Şu an 81 kiloyum.", r#""kind":"weight","value":81,"unit":"kg""#),
            ("Dün koştum. Az önce 2 litre su içtim.", r#""kind":"water","value":2,"unit":"l""#),
        ] {
            assert_eq!(days_back(text, "", metric), 0, "{text}");
        }
    }

    #[test]
    fn am_and_pm_do_not_end_a_sentence() {
        let whole = |text: &str| sentences(text).into_iter().map(str::trim).map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(whole("Remind me at 9 a.m. to call the bank. Then go."), ["Remind me at 9 a.m. to call the bank", "Then go"]);
        assert_eq!(whole("Dinner at 7 p.m. Call Bob."), ["Dinner at 7 p.m", "Call Bob"]);
        assert_eq!(whole("Yarın spor. Faturayı öde."), ["Yarın spor", "Faturayı öde"]);
    }

    #[test]
    fn a_heading_number_leaves_an_undated_task() {
        // what is left of the finding's "Bahçe düzeni 5: …": its only date came from the time (FR-EXT-027)
        let text = "Bahçe düzeni 5: domates ve biber fideleri";
        let e = guard_one(text, parse_extraction(r#"{"items":[{"type":"task","title":"Bahçe düzeni","when":{"time":"05:00"}}]}"#).unwrap());
        assert_eq!(crate::extraction::resolve_date(&e.items[0], reference()), Ok(None));
    }

    #[test]
    fn a_dated_task_the_note_asks_to_be_reminded_of_is_a_reminder() {
        // user test finding B-02: a task without `notify_at`, so nothing ever rang
        for (text, title, when) in [
            ("Yarın saat 15:00'te faturayı ödemeyi hatırlat", "Faturayı öde", r#"{"day_offset":1,"time":"15:00"}"#),
            ("Bana cuma 10:00'da Ali'yi aramayı hatırlat", "Ali'yi ara", r#"{"weekday":"fri","which":"this","time":"10:00"}"#),
            ("Yarın 9'da toplantıyı hatırlat bana", "Toplantıyı hatırlat", r#"{"day_offset":1,"time":"09:00"}"#),
            ("YARIN 9'DA TOPLANTIYI HATIRLAT", "Toplantı", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Yarın 9'da dişçi var, bana hatırlatır mısın?", "Dişçi", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Yarın 9'a toplantı için hatırlatma kur", "Toplantı", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Hatırlatma: yarın 15:00 fatura", "Fatura öde", r#"{"day_offset":1,"time":"15:00"}"#),
            ("Yarın akşam 8'de çöpü çıkarmayı unutma.", "Çöpü çıkar", r#"{"day_offset":1,"time":"20:00"}"#),
            ("Cuma kirayı yatırmayı unutmayalım", "Kirayı yatır", r#"{"weekday":"fri"}"#),
            ("15 Ocak'ta pasaportu almayı unutmamam lazım", "Pasaportu al", r#"{"date":"2027-01-15"}"#),
            ("21:30'da ilaç, unutma!", "İlaç", r#"{"time":"21:30"}"#),
            ("Bugün faturayı ödemeyi hatırlat", "Faturayı öde", r#"{"day_offset":0}"#),
            ("Akşam ekmek almayı hatırlat", "Ekmek al", r#"{"day_offset":0}"#),
            ("Yarın toplantıyı hatırlatırsan sevinirim", "Toplantı", r#"{"day_offset":1}"#),
            ("Yarın toplantıyı hatırlatmanı istiyorum", "Toplantı", r#"{"day_offset":1}"#),
            ("Hatırlatıcı: yarın 15:00 fatura", "Fatura öde", r#"{"day_offset":1,"time":"15:00"}"#),
            ("Yarın 9'a hatırlatıcı oluştur: fatura", "Fatura", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Yarın 9'a fatura için hatırlatma oluşturur musun", "Fatura", r#"{"day_offset":1,"time":"09:00"}"#),
            // a sentence that only asks belongs to the one before it
            ("Yarın 9'da dişçi. Unutma!", "Dişçi", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Faturayı öde. Yarın 9'da dişçi var.\nBana hatırlat!", "Dişçi", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Dentist tomorrow at 9. Don't forget!", "Dentist", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Dentist tomorrow at 9. Set a reminder.", "Dentist", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Yarın 9'da dişçi. Hatırlatma kur.", "Dişçi", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Add a reminder for the dentist tomorrow at 9", "Dentist", r#"{"day_offset":1,"time":"09:00"}"#),
            ("I mustn't forget the exam on Friday", "Exam", r#"{"weekday":"fri"}"#),
            ("Let's not forget the exam on Friday", "Exam", r#"{"weekday":"fri"}"#),
            ("Dentist tomorrow at 9. Please remind me.", "Dentist", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Remind me tomorrow at 9 a.m. to call the bank", "Call the bank", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Remind me to call the bank tomorrow at 11 am.", "Bankayı ara", r#"{"day_offset":1,"time":"11:00"}"#),
            ("Set a reminder for the meeting tomorrow at 9", "Meeting", r#"{"day_offset":1,"time":"09:00"}"#),
            ("Reminder: pay the bill tomorrow at 3 pm", "Pay the bill", r#"{"day_offset":1,"time":"15:00"}"#),
            ("Don't forget to pay the rent on Friday.", "Pay the rent", r#"{"weekday":"fri"}"#),
            ("Do not forget the dentist on Friday.", "Dentist", r#"{"weekday":"fri"}"#),
        ] {
            assert_eq!(kind_of(text, title, when), ItemType::Reminder, "{text}");
        }
        for (text, title, when) in [
            ("Hatırlatma uygulaması yazıyorum, cuma teslim", "Uygulamayı teslim et", r#"{"weekday":"fri"}"#),
            ("Cuma 14:00'te hatırlatma ekranını Ali'ye göstereceğim.", "Hatırlatma ekranını göster", r#"{"weekday":"fri","time":"14:00"}"#),
            ("Geçen yıl hatırladığım gibi cuma dişçi var.", "Dişçi", r#"{"weekday":"fri"}"#),
            ("Toplantıyı hatırladım, cuma 10'da.", "Toplantı", r#"{"weekday":"fri","time":"10:00"}"#),
            ("Ali bana cuma günkü toplantıyı hatırlattı.", "Toplantı", r#"{"weekday":"fri"}"#),
            ("Yarın Ali'ye toplantıyı hatırlatmam lazım.", "Ali'ye toplantıyı hatırlat", r#"{"day_offset":1}"#),
            ("Faturayı unuttum, yarın öde.", "Faturayı öde", r#"{"day_offset":1}"#),
            ("Unutmadan yazayım: yarın dişçi var.", "Dişçi", r#"{"day_offset":1}"#),
            ("I forgot the bill, pay it tomorrow.", "Pay the bill", r#"{"day_offset":1}"#),
            ("I did not forget the exam on Friday.", "Exam", r#"{"weekday":"fri"}"#),
            ("Remind Ali about the invoice tomorrow", "Remind Ali", r#"{"day_offset":1}"#),
            ("Fix the reminder screen on Friday", "Fix the reminder screen", r#"{"weekday":"fri"}"#),
            ("Ali unutmasın diye yarın mesaj at", "Mesaj at", r#"{"day_offset":1}"#),
            ("I won't forget the exam on Friday", "Exam", r#"{"weekday":"fri"}"#),
            ("Yarın faturayı öde. Cuma dişçi var. Unutma!", "Faturayı öde", r#"{"day_offset":1}"#),
            // another sentence asks, this one does not
            ("Yarın 9'da dişçi var. Cuma faturayı ödemeyi hatırlat.", "Dişçi", r#"{"day_offset":1,"time":"09:00"}"#),
            // no day in the note: "today" is the model's guess, and a dateless reminder would go to Review
            ("Faturayı ödemeyi hatırlat", "Faturayı öde", r#"{"day_offset":0}"#),
            ("Faturayı ödemeyi hatırlat", "Faturayı öde", "{}"),
            // a habit is a routine, and its occurrences ring anyway
            ("Her gün 22'de vitamin almayı hatırlat", "Vitamin al", r#"{"repeat":["mon","tue"],"time":"22:00"}"#),
        ] {
            assert_eq!(kind_of(text, title, when), ItemType::Task, "{text}");
        }
    }

    #[test]
    fn a_date_long_past_without_a_year_is_the_coming_one() {
        // user test finding B-13: the model writes every date in the reference year
        let date = |text: &str, date: &str| when_of(text, &format!(r#"{{"date":"{date}"}}"#)).date.unwrap();
        for (text, written, right) in [
            ("15 Şubat'ta vize sınavı var.", "2026-02-15", "2027-02-15"),
            ("Dentist appointment on January 10.", "2026-01-10", "2027-01-10"),
            ("15.02'de sınav var.", "2026-02-15", "2027-02-15"),
            ("Gelecek yıl 15 Şubat'ta sınav var.", "2026-02-15", "2027-02-15"),
            ("30 Haziran'da sözleşme bitiyor.", "2026-06-30", "2027-06-30"),
            ("5 Temmuz'da düğün var.", "2026-07-05", "2027-07-05"),
            ("Geçen sınavdan kaldım, 15 Şubat'ta bütünleme var.", "2026-02-15", "2027-02-15"), // past, but not the date's part
            ("15 Şubat'ta matematik sınavı var.", "2026-02-15", "2027-02-15"),
            ("15 Şubat'ta parti var, yardım et.", "2026-02-15", "2027-02-15"),
            ("Exam scheduled for February 15", "2026-02-15", "2027-02-15"),
            // nouns that end like a past verb
            ("15 Şubat'ta kredi ödemesi var.", "2026-02-15", "2027-02-15"),
            ("15 Şubat okul kaydı", "2026-02-15", "2027-02-15"),
            ("15 Şubat'ta optik randevusu", "2026-02-15", "2027-02-15"),
            ("15 Mart araç vergisinin son taksidi", "2026-03-15", "2027-03-15"),
            ("15 Mart yılbaşı artığı hindi", "2026-03-15", "2027-03-15"),
            ("15 Mart Ahmet'in yurdu", "2026-03-15", "2027-03-15"),
            ("15 Mart dolap kilidi", "2026-03-15", "2027-03-15"),
        ] {
            assert_eq!(date(text, written), right, "{text}");
        }
        for (text, written) in [
            ("20 Aralık'ta kargoyu teslim al.", "2026-12-20"), // a few days back: a past date in an old note
            ("15 Eylül'de kargoyu teslim al.", "2026-09-15"),  // 99 days
            ("2026 sınav takvimi:\n15 Şubat matematik sınavı", "2026-02-15"),
            ("15 Mart'ta araba muayenesi vardı, belgeyi bul", "2026-03-15"),
            ("15 Şubat'ta Ali'yle tanıştık", "2026-02-15"),
            ("15 Şubat'ta sınava girdim", "2026-02-15"),
            ("15 Şubat'ta Ankara'ya gittik, bileti bul", "2026-02-15"),
            ("15 Şubat'ta kurs başladı", "2026-02-15"),
            ("The exam on February 15 was hard, find the paper", "2026-02-15"),
            ("15 Şubat 2026'da sınav vardı.", "2026-02-15"),
            ("15.02.2026 sınav", "2026-02-15"),
            ("15.02.26 sınav", "2026-02-15"),
            ("15/2/26 sınav", "2026-02-15"),
            ("Geçen yıl 15 Şubat'ta sınav vardı.", "2026-02-15"),
            ("Bu sene 15 Şubat'ta sınav vardı.", "2026-02-15"),
            ("The exam was on February 15 this year.", "2026-02-15"),
            ("3 Ocak'ta uçak biletini al", "2027-01-03"),
            ("29 Şubat'ta sınav var.", "2024-02-29"), // no such day the year after
            ("15 Şubat'ta sınav var.", "2026-02-31"), // no date at all: validation says so
        ] {
            assert_eq!(date(text, written), written, "{text}");
        }
        // the year may stand above the line, but the year of another day is not this one's
        let exam = |block: &str, section: &str| {
            let exam = r#"{"items":[{"type":"task","title":"Matematik sınavı","when":{"date":"2026-02-15"}}]}"#;
            guard(block, section, parse_extraction(exam).unwrap()).items.remove(0).when.unwrap().date.unwrap()
        };
        assert_eq!(exam("- 15 Şubat matematik", "2026 sınav takvimi\n- 15 Şubat matematik\n- 3 Mart fizik"), "2026-02-15");
        assert_eq!(exam("2026\n15 Şubat matematik", "2026\n15 Şubat matematik"), "2026-02-15");
        for above in ["23.12.2026", "2026-12-23", "23 Aralık 2026 Çarşamba"] {
            let note = format!("{above}\n15 Şubat'ta matematik sınavı var.");
            assert_eq!(exam(&note, &note), "2027-02-15", "{above}");
        }
        let weight = r#"{"items":[{"type":"metric","when":{"date":"2026-02-15"},"metric":{"kind":"weight","value":80,"unit":"kg"}}]}"#;
        let e = guard_one("15 Şubat'ta 80 kiloydum.", parse_extraction(weight).unwrap());
        assert_eq!(e.items[0].when.as_ref().unwrap().date.as_deref(), Some("2026-02-15"), "a measurement is of the past");
    }

    #[test]
    fn what_happened_keeps_its_date() {
        // final review of the user test fixes, M1: only 14 verbs were known to be past
        let june = |text: &str| when_of(text, r#"{"date":"2026-06-12"}"#).date.unwrap();
        for text in [
            "Sınav 12 Haziran'daydı, 85 aldım.",
            "12 Haziran'da ev taşıdık.",
            "12 Haziran'da Ali'yle buluştuk.",
            "12 Haziran'da Ankara'daydık",
            "12 Haziran'da sözleşmeyi imzalamıştım",
            "12 Haziran'da İzmir'de yaşıyorduk",
            "12 Haziran'da sınav vardı",
            "12 Haziran'da otelde kaldık",
            "12 haziranda annemle gorustum",
            "12 Haziran'da maaş yattı",
        ] {
            assert_eq!(june(text), "2026-06-12", "{text}");
        }
        for text in [
            "12 Haziran'da sınavım var",
            "12 Haziran'da kedi aşısı",
            "12 Haziran'da kedi",
            "12 Haziran'da saat yedi",
            "12 Haziran sınav saati",
            "12 Haziran kursun adı",
            "12 Haziran'da matematik",
            "12 Haziran'da ilk yardım",
            "12 Haziran okul kaydım",
            "12 Haziran'da Ankara'ya gideceğiz",
            // a day that was still to come when it was said
            "12 Haziran'a 10 gün kaldı",
            "12 Haziran'a randevu aldım",
            "Sınav 12 Haziran'a ertelendi",
            "12 Haziran için bilet aldık",
        ] {
            assert_eq!(june(text), "2027-06-12", "{text}");
        }
    }

    #[test]
    fn a_walk_with_a_count_and_no_unit_is_steps() {
        // final review of the user test fixes, M2
        let steps = |text: &str, value: u32| {
            let e = format!(r#"{{"items":[{{"type":"metric","metric":{{"kind":"steps","value":{value},"unit":"count"}}}}]}}"#);
            guard_one(text, parse_extraction(&e).unwrap()).items.len()
        };
        for (text, value) in [
            ("Bugün 10 bin yürüdüm", 10000),
            ("Walked 8000 today", 8000),
            ("bugün 9.500 yürüdüm, sonra 2 saat ders çalıştım", 9500),
            ("I walked 12,000 today", 12000),
        ] {
            assert_eq!(steps(text, value), 1, "{text}");
        }
        for (text, value) in [
            ("5 km yürüdüm", 5000),
            ("3000 metre yürüdüm", 3000),
            ("40 dakika yürüdüm", 40),
            ("2 tur yürüdüm", 2),
            ("Walked 5000 m today", 5000),
            ("Walked for 40 minutes", 40),
            ("Bugün 5000 koştum", 5000),
            ("Yarın 10 bin yürüyeceğim", 10000),
        ] {
            assert_eq!(steps(text, value), 0, "{text}");
        }
    }

    #[test]
    fn sometime_is_not_today() {
        // user test finding B-13: "bir ara" became a task for today
        let day = |text: &str, when: &str| when_of(text, when).day_offset;
        for text in [
            "Bir ara bisikletin lastiğini değiştireyim.",
            "Bir gün bu kitabı okumalıyım.",
            "Bu hafta bir ara kuaföre git.",
            "I should fix the bike tire sometime.",
            "Someday call uncle Joe.",
            "One day fix the shelf.",
            "Bir ara Ali'yle akşam yemeğine gidelim.",
            "Bir ara sabah koşusu yap.",
        ] {
            assert_eq!(day(text, r#"{"day_offset":0}"#), None, "{text}");
        }
        // with a made-up time too
        assert_eq!(when_of("Bir ara bisikletin lastiğini değiştireyim.", r#"{"day_offset":0,"time":"09:00"}"#), Default::default());
        for text in [
            "Bugün bir ara markete uğra.",
            "Bu akşam bir ara annemi ara.",
            "Call the bank sometime today.",
            "Call mom sometime this evening.",
            "Bir ara 15:00'te Ali'yi ara.",
            "Faturayı öde.",
            "Haftada bir gün spor yap, bugün başla.",
        ] {
            assert_eq!(day(text, r#"{"day_offset":0,"time":"15:00"}"#), Some(0), "{text}");
        }
        // a reminder without a day would go to Review
        for when in ["", r#","when":{}"#, r#","when":{"day_offset":0}"#] {
            let reminder = format!(r#"{{"items":[{{"type":"reminder","title":"Annemi ara"{when}}}]}}"#);
            let e = guard_one("Bir ara annemi aramayı hatırlat", parse_extraction(&reminder).unwrap());
            assert_eq!(e.items[0].kind, ItemType::Task, "{when}");
            assert_eq!(crate::extraction::resolve_date(&e.items[0], reference()), Ok(None));
        }
        assert_eq!(day("Bir gün sonra dişçi.", r#"{"day_offset":1}"#), Some(1), "another day is the model's reading");
    }

    #[test]
    fn tasks_and_other_measurements_pass() {
        let mixed = r#"{"items":[{"type":"task","title":"Dişçi"},{"type":"metric","metric":{"kind":"sleep","value":7,"unit":"h"}}]}"#;
        assert_eq!(guard_one("Yarın dişçi. Programım yoğun, 7 saat uyudum.", parse_extraction(mixed).unwrap()).items.len(), 2);
    }
}
