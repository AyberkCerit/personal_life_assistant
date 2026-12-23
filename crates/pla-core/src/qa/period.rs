//! B-08: the calendar period a message names ("geçen hafta", "this month"), read from its words. A
//! span of its own ("son 7 gün") is left to the model's `days`.

use chrono::{Datelike, Duration, NaiveDate};

use super::intent::{begins, one_of};
use crate::index::loose_words;

/// A calendar period a message names, up to today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Period {
    Yesterday,
    Today,
    ThisWeek,
    LastWeek,
    ThisMonth,
    LastMonth,
}

impl Period {
    /// First and last day. A week starts on Monday (ISO).
    pub(super) fn days(self, today: NaiveDate) -> (NaiveDate, NaiveDate) {
        let monday = today - Duration::days(today.weekday().num_days_from_monday().into());
        let first = today - Duration::days(today.day0().into());
        let last_month = first - Duration::days(1);
        match self {
            Period::Yesterday => (today - Duration::days(1), today - Duration::days(1)),
            Period::Today => (today, today),
            Period::ThisWeek => (monday, today),
            Period::LastWeek => (monday - Duration::days(7), monday - Duration::days(1)),
            Period::ThisMonth => (first, today),
            Period::LastMonth => (last_month - Duration::days(last_month.day0().into()), last_month),
        }
    }

    /// Its name in the tool result; the panel says it in its own language (`qa.period.*`).
    pub(super) fn name(self) -> &'static str {
        match self {
            Period::Yesterday => "yesterday",
            Period::Today => "today",
            Period::ThisWeek => "this week",
            Period::LastWeek => "last week",
            Period::ThisMonth => "this month",
            Period::LastMonth => "last month",
        }
    }
}

/// The periods named in the words, each with how many of them it takes. "Dün gece" is a night whose
/// sleep is written on either day, "geçen hafta sonu" two days of a week, and "the last week" the
/// last seven days: none of them is one of these.
fn periods(w: &[String]) -> Vec<(usize, usize, Period)> {
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    (0..w.len())
        .filter_map(|i| {
            let (next, then) = (at(i + 1), at(i + 2));
            let week = next.starts_with("hafta") && !next.starts_with("haftalik") && !then.starts_with("sonu");
            let month = one_of(next, "ay ayki ayin ayda aya aydan");
            let the_last = i > 0 && one_of(at(i - 1), "the past");
            match at(i) {
                "dun" | "dunku" | "yesterday" if !next.starts_with("gece") && next != "night" => Some((i, 1, Period::Yesterday)),
                "bugun" | "bugunku" | "today" => Some((i, 1, Period::Today)),
                "bu" if week => Some((i, 2, Period::ThisWeek)),
                "gecen" | "gectigimiz" if week => Some((i, 2, Period::LastWeek)),
                "bu" if month => Some((i, 2, Period::ThisMonth)),
                "gecen" | "gectigimiz" if month => Some((i, 2, Period::LastMonth)),
                "this" if next == "week" => Some((i, 2, Period::ThisWeek)),
                "this" if next == "month" => Some((i, 2, Period::ThisMonth)),
                "last" if next == "week" && !the_last => Some((i, 2, Period::LastWeek)),
                "last" if next == "month" && !the_last => Some((i, 2, Period::LastMonth)),
                _ => None,
            }
        })
        .collect()
}

/// Whether the message names a span of its own, which a calendar word beside it only places: "bugün
/// dahil son 7 günde", "since last week", "geçen sene bu ay". A period with "from" is where a span
/// begins: "geçen haftadan bu yana", "from last week to now".
fn spans(w: &[String]) -> bool {
    let number =
        |w: &str| w.parse::<u32>().is_ok() || one_of(w, "iki uc dort bes alti yedi on otuz birkac two three four five six seven ten thirty few couple");
    let from = w.iter().position(|w| w == "from");
    w.iter().any(|w| one_of(w, "beri itibaren since until till haftadan aydan dunden"))
        || from.is_some_and(|at| w[at..].iter().any(|w| w == "to"))
        || w.windows(2).any(|p| match p[0].as_str() {
            "son" | "last" | "past" => number(&p[1]) || p[1] == "year",
            "gecen" | "gectigimiz" => begins(&p[1], "sene yil"),
            before => p[1] == "kadar" && !one_of(before, "ne o bu su"),
        })
}

/// B-08: the calendar period the message names. Two of them ("geçen haftaya göre bu hafta") are the
/// model's to query one by one.
pub(super) fn named(text: &str) -> Option<Period> {
    let words = loose_words(text);
    let found = periods(&words);
    let (_, _, first) = *found.first()?;
    (!spans(&words) && found.iter().all(|(_, _, p)| *p == first)).then_some(first)
}

/// Whether the message is only a period, as a follow-up is: "peki geçen hafta?", "and last month?".
pub(super) fn alone(text: &str) -> bool {
    const AROUND: &str = "peki ya ve e ee tamam nasil nasildi ne kadar kac kacti icin da de ok and what how about for was it then";
    let w = loose_words(text);
    let found = periods(&w);
    !found.is_empty() && (0..w.len()).all(|i| one_of(&w[i], AROUND) || found.iter().any(|(at, n, _)| (*at..at + n).contains(&i)))
}

#[cfg(test)]
mod tests {
    use super::super::each;
    use super::*;

    #[test]
    fn a_calendar_period_is_read_from_the_message() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        for (q, today, from, to) in [
            ("geçen hafta kaç saat uyudum?", "2026-10-06", "2026-09-28", "2026-10-04"),
            ("Gecen haftaki uykum", "2026-10-05", "2026-09-28", "2026-10-04"),
            ("how did I sleep last week?", "2026-10-11", "2026-09-28", "2026-10-04"),
            ("bu hafta kaç adım attım", "2026-10-09", "2026-10-05", "2026-10-09"),
            ("steps this week", "2026-10-05", "2026-10-05", "2026-10-05"),
            ("geçen ay ortalama kilom", "2026-03-31", "2026-02-01", "2026-02-28"),
            ("last month's water", "2027-01-15", "2026-12-01", "2026-12-31"),
            ("bu ay ne kadar su içtim", "2026-10-09", "2026-10-01", "2026-10-09"),
            ("dün kaç adım attım?", "2026-10-01", "2026-09-30", "2026-09-30"),
            ("bugün ne kadar su içtim", "2026-10-09", "2026-10-09", "2026-10-09"),
        ] {
            assert_eq!(named(q).map(|p| p.days(d(today))), Some((d(from), d(to))), "{q}");
        }
        for q in each(
            "son 7 günde kaç saat uyudum? | last 7 days | over the last week | in the last month | dün gece kaç saat uyudum? | how long did I sleep last night?
             geçen hafta sonu kaç adım attım? | bu hafta geçen haftaya göre nasıl uyudum? | dün ve bugün ne kadar su içtim | bugüne kadar kaç adım attım
             haftaya kaç işim var | kaç kiloyum?
             Bugün dahil son 7 günde ortalama kaç saat uyudum? | bugün itibarıyla son 30 günde kaç adım attım | over the last 30 days as of today
             geçen haftadan beri kaç adım attım | how much have I slept since last week? | geçen sene bu ay kaç kiloydum | bugün dahil son yedi günde
             geçen haftaya kadar kaç adım attım | this month last year
             geçen haftadan bu yana kaç adım attım | geçen haftadan bugüne kaç adım attım | how much have I slept from last week to now
             geçen aydan şimdiye kadar uykum | dünden bugüne ne kadar su içtim | my steps from last week to today | geçen haftadan bugüne dek adımlarım
             steps from last month up to now",
        ) {
            assert_eq!(named(q), None, "{q}");
        }
        for q in each("Peki geçen hafta? | ya geçen ay | bu hafta ne kadar? | and last month? | what about yesterday?") {
            assert!(alone(q), "{q}");
        }
        for q in each("peki geçen hafta ne yaptım? | peki son 3 günde? | geçen hafta toplantı nasıldı | peki") {
            assert!(!alone(q), "{q}");
        }
    }
}
