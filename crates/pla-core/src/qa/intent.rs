//! What a message asks for and what an answer claims, read from the words alone, in Turkish and
//! English: the checks around the small model that keep it from doing what nobody asked and from
//! saying what it did not do (user test 2026-12-23). They are narrow on purpose: when a sentence is
//! not clearly one of these, the model decides as before.

use chrono::{Datelike, Duration, NaiveDate};

use super::engine::asks;
use crate::index::loose_words;

/// The words of each clause, folded without Turkish letters ("Görevlerimi, sil" typed any way). The
/// object and the verb of a request stand in one clause; "ve"/"and" starts another ("görevlerimi
/// planla ve odamı temizle" deletes nothing).
fn clauses(text: &str) -> Vec<Vec<String>> {
    text.split([',', ';', '.', ':', '!', '?', '(', ')', '\n'])
        .flat_map(|part| loose_words(part).split(|w| w == "ve" || w == "and").map(<[String]>::to_vec).collect::<Vec<_>>())
        .filter(|c| !c.is_empty())
        .collect()
}

/// One of the given words.
fn one_of(w: &str, list: &[&str]) -> bool {
    list.contains(&w)
}

/// Whether a (folded) word names something PLA keeps: a task, a reminder, a note, a record, a
/// measurement or a list of them. A bare "not" is left out: it is also "not al".
pub(super) fn is_item(w: &str) -> bool {
    let starts = |stems: &[&str]| stems.iter().any(|s| w.starts_with(s));
    (starts(&["gorev", "hatirlatici", "hatirlatma", "alarm", "olcum", "notlar", "kayit", "liste"]) && !starts(&["gorevli", "gorevlen", "kayitli", "listele"]))
        || one_of(w, &["notu", "notum", "notumu", "notun", "notunu", "kaydi", "kaydimi", "kaydini"])
        || one_of(
            w,
            &["task", "tasks", "reminder", "reminders", "note", "notes", "record", "records", "measurement", "measurements", "todo", "todos", "list", "alarms"],
        )
}

/// The forms of a Turkish verb that ask for it: the imperative ("sil", "silin"), what "misin" makes a
/// request ("siler misin") and what "istiyorum" does ("silmek istiyorum"). A report ("sildim"), a
/// participle ("silinen") and a plan ("silmem lazım") are other words.
struct Verb {
    now: &'static [&'static str],
    could: &'static [&'static str],
    wish: &'static [&'static str],
}

const DELETE: [Verb; 3] = [
    Verb { now: &["sil", "silin", "siliniz", "silsene", "silelim", "silinsin"], could: &["siler", "silebilir"], wish: &["silmek", "silmeni", "silmenizi"] },
    Verb {
        now: &["kaldir", "kaldirin", "kaldiriniz", "kaldirsana", "kaldiralim", "kaldirilsin"],
        could: &["kaldirir", "kaldirabilir"],
        wish: &["kaldirmak", "kaldirmani", "kaldirmanizi"],
    },
    Verb {
        now: &["temizle", "temizleyin", "temizlesene", "temizleyelim", "temizlensin"],
        could: &["temizler", "temizleyebilir"],
        wish: &["temizlemek", "temizlemeni", "temizlemenizi"],
    },
];

/// "et", after "iptal".
const DO: Verb =
    Verb { now: &["et", "edin", "ediniz", "etsene", "edelim", "edilsin", "olsun"], could: &["eder", "edebilir"], wish: &["etmek", "etmeni", "etmenizi"] };

impl Verb {
    /// Whether the word at `i` asks for this verb. "Sil düğmesi" and "sil diye" only name it.
    fn asked(&self, c: &[String], i: usize) -> bool {
        let next = c.get(i + 1).map_or("", String::as_str);
        let named = ["diye", "dugme", "buton", "tus", "dedi", "deme"].iter().any(|n| next.starts_with(n));
        one_of(&c[i], self.now) && !named
            || one_of(&c[i], self.could) && one_of(next, &["misin", "misiniz"])
            || one_of(&c[i], self.wish) && one_of(next, &["istiyorum", "isterim"])
    }
}

/// Whether the English base verb at `i` is a request: it opens the clause or follows "please", "can
/// you", "want you to"; with `wish` also "I want to". "I need to delete …" is a plan, "how do I
/// delete" a question, "don't delete" the opposite.
fn asked_in_english(c: &[String], i: usize, wish: bool) -> bool {
    let before = |n: usize| i.checked_sub(n).map_or("", |k| c[k].as_str());
    match before(1) {
        "" | "please" | "just" | "then" | "now" | "also" | "ok" | "okay" | "so" => true,
        "you" => one_of(before(2), &["can", "could", "would", "will"]),
        "s" => before(2) == "let",
        "to" if before(2) == "you" => one_of(before(3), &["want", "need", "like"]),
        "to" => wish && one_of(before(2), &["want", "like"]),
        _ => false,
    }
}

/// Whether the message asks to add, remind or note: then what else it says is what to keep ("takvimden
/// sil diye bir görev ekle", "remind me to delete the old notes"). A verb right before "görevi" is
/// part of that task's title ("Not al görevini sil").
fn asks_to_keep(text: &str) -> bool {
    const KEEP: [&str; 17] = [
        "ekle",
        "ekleyin",
        "eklesene",
        "ekler",
        "ekleyebilir",
        "ekleyelim",
        "hatirlat",
        "hatirlatin",
        "hatirlatsana",
        "hatirlatir",
        "hatirlatabilir",
        "kaydet",
        "kaydedin",
        "kaydeder",
        "kaydedebilir",
        "olustur",
        "olusturur",
    ];
    const KEEP_EN: [&str; 11] = ["add", "create", "remind", "schedule", "jot", "save", "make", "take", "set", "note", "write"];
    // "görev: eski notları sil", "note: …"
    let labelled = text.split_once(':').is_some_and(|(label, _)| {
        let l = loose_words(label);
        l.len() <= 3 && l.last().is_some_and(|w| one_of(w, &["gorev", "hatirlatma", "hatirlatici", "not", "task", "todo", "reminder", "note"]))
    });
    labelled
        || clauses(text).iter().any(|c| {
            (0..c.len()).any(|i| {
                let next = c.get(i + 1).map_or("", String::as_str);
                let title = |w: Option<&String>| w.is_some_and(|w| is_item(w));
                one_of(&c[i], &KEEP) && !title(c.get(i + 1))
                    || c[i] == "not" && one_of(next, &["al", "alir", "et", "dus", "yaz", "tut"]) && !title(c.get(i + 2))
                    || c[i] == "yaz" && i > 0 && ["not", "gunlu", "defter"].iter().any(|p| c[i - 1].starts_with(p)) && !title(c.get(i + 1))
                    || one_of(&c[i], &KEEP_EN) && asked_in_english(c, i, true)
            })
        })
}

/// Whether the message asks to be shown or told something without a question mark ("tamamlanan
/// görevleri göster", "summarize my notes"): what follows is about data, nothing is to be done.
pub(super) fn asks_to_see(text: &str) -> bool {
    const SEE: [&str; 18] = [
        "goster",
        "gosterir",
        "gosterin",
        "gostersene",
        "listele",
        "listeler",
        "listeleyin",
        "sirala",
        "ozetle",
        "ozetler",
        "ozetleyin",
        "anlat",
        "anlatir",
        "anlatin",
        "acikla",
        "aciklar",
        "soyle",
        "soyler",
    ];
    const SEE_EN: [&str; 7] = ["show", "list", "find", "summarize", "summarise", "describe", "explain"];
    clauses(text).iter().any(|c| {
        (0..c.len()).any(|i| {
            // "Sunumu anlat görevini tamamladım": a task's title
            let me = one_of(&c[i], &["tell", "give"]) && c.get(i + 1).is_some_and(|w| w == "me");
            one_of(&c[i], &SEE) && c.get(i + 1).is_none_or(|w| !is_item(w)) || (me || one_of(&c[i], &SEE_EN)) && asked_in_english(c, i, true)
        })
    })
}

/// B-03, Y11: whether the user asks to delete or cancel something PLA keeps ("bütün görevlerimi sil",
/// "hepsini sil", "cancel the reminder"). The assistant has no tool for that (FR-QA-006), so the
/// answer is not left to the model. The thing must be named, or be a pronoun: "aboneliği iptal et" is
/// something to do, not something to delete.
pub(super) fn asks_to_delete(text: &str) -> bool {
    const THEM: [&str; 9] = ["hepsini", "tumunu", "tamamini", "bunu", "onu", "sunu", "bunlari", "onlari", "sunlari"];
    const THEM_EN: [&str; 9] = ["it", "them", "all", "everything", "both", "that", "this", "these", "those"];
    let object = |c: &[String]| (0..c.len()).any(|i| is_item(&c[i]) || one_of(&c[i], &THEM) && !of_something_else(c, i));
    !asks_to_keep(text)
        && clauses(text).iter().any(|c| {
            (0..c.len()).any(|i| {
                let turkish = DELETE.iter().any(|v| v.asked(c, i)) || i > 0 && c[i - 1] == "iptal" && DO.asked(c, i);
                let english = one_of(&c[i], &["delete", "remove", "clear", "cancel", "erase"]) && asked_in_english(c, i, true);
                let after = &c[i + 1..];
                // "cancel that subscription" and "clear that up" are about something else
                let them = match after {
                    [w] => one_of(w, &THEM_EN),
                    [w, next] | [w, next, ..] if one_of(next, &["please", "now", "too", "from", "for"]) => one_of(w, &THEM_EN),
                    [w, of, them, ..] => one_of(w, &["all", "both"]) && of == "of" && one_of(them, &THEM_EN),
                    _ => false,
                };
                turkish && (object(&c[..i]) || object(after)) || english && (after.iter().any(|w| is_item(w)) || them)
            })
        })
}

const COMPLETE: [Verb; 3] = [
    Verb {
        now: &["tamamla", "tamamlayin", "tamamlasana", "tamamlayalim", "tamamlansin"],
        could: &["tamamlar", "tamamlayabilir"],
        wish: &["tamamlamani", "tamamlamanizi"],
    },
    Verb { now: &["bitir", "bitirin", "bitirelim", "bitsin"], could: &["bitirir", "bitirebilir"], wish: &["bitirmeni", "bitirmenizi"] },
    MARK,
];

const MARK: Verb = Verb {
    now: &["isaretle", "isaretleyin", "isaretlesene", "isaretleyelim", "isaretlensin"],
    could: &["isaretler", "isaretleyebilir"],
    wish: &["isaretlemeni", "isaretlemenizi"],
};

/// Finished, in the past: the report of something done.
const FINISHED: [&str; 8] = ["tamamladim", "tamamladik", "tamamlandi", "bitti", "bitirdim", "bitirdik", "hallettim", "hallettik"];
const FINISHED_EN: [&str; 3] = ["done", "finished", "completed"];

/// Whether a (folded) word says that something is finished, or asks to complete it.
pub(super) fn is_finished(w: &str) -> bool {
    one_of(w, COMPLETE[0].now) || one_of(w, &FINISHED) || one_of(w, &FINISHED_EN)
}

/// Whether the pronoun at `i` is of a thing PLA does not keep: "fotoğrafların hepsini". "görevlerin
/// hepsini" and "bunların hepsini" are not, nor is "bugün hepsini".
fn of_something_else(c: &[String], i: usize) -> bool {
    i.checked_sub(1).is_some_and(|p| {
        let owner = c[p].as_str();
        let genitive = owner.ends_with("in") || owner.ends_with("un");
        genitive && !is_item(owner) && !one_of(owner, &["bugun", "dun", "yarin", "bunlarin", "onlarin", "sunlarin", "islerin", "islerimin"])
    })
}

/// Whether a clause speaks of all tasks at once: "hepsini", "bütün görevlerimi", "her şeyi", "all my
/// tasks", "everything". "ödevlerin hepsini" is all of something else.
fn whole(c: &[String]) -> bool {
    let near = |i: usize, n: usize, f: &dyn Fn(&str) -> bool| c.iter().skip(i + 1).take(n).any(|w| f(w));
    let task = |w: &str| {
        ["gorev", "hatirlatici", "task", "reminder", "todo"].iter().any(|s| w.starts_with(s)) || one_of(w, &["isler", "isleri", "islerim", "islerimi"])
    };
    c.iter().enumerate().any(|(i, w)| match w.as_str() {
        "hepsini" | "hepsi" | "tumunu" | "tumu" | "tamamini" => !of_something_else(c, i),
        "butun" | "tum" => near(i, 3, &task),
        "her" => near(i, 1, &|w| task(w) || w.starts_with("sey")),
        "herseyi" | "everything" => true,
        "every" => near(i, 2, &task),
        "all" => {
            i > 0 && one_of(&c[i - 1], &["them", "these", "those"])
                || near(i, 4, &|w| task(w) || one_of(w, &["them", "these", "those"]))
                || c.get(i + 1).is_none_or(|w| one_of(w, &["as", "off", "done", "complete", "completed", "now", "please"]))
        }
        _ => false,
    })
}

/// B-03: whether the user asks to complete every task ("hepsini tamamla", "mark all my tasks as
/// done") or says they finished them all. Tasks are completed one at a time (FR-QA-006, BR-06), so
/// none is, and the answer is not left to the model. What the user means to do ("hepsini bitirmek
/// istiyorum", "I want to finish everything") and how last week went are neither.
pub(super) fn asks_to_complete_all(text: &str) -> bool {
    let words = loose_words(text);
    let past = words.iter().any(|w| one_of(w, &["dun", "gecen", "gectigimiz", "yesterday", "last"]));
    let report = !asks(text) && !past;
    let done =
        |c: &[String]| c.iter().any(|w| one_of(w, &["done", "complete", "completed", "finished", "yapildi"]) || w.starts_with("tamamlan") || w == "bitti");
    let request = |c: &[String], i: usize| {
        let turkish = COMPLETE.iter().any(|v| v.asked(c, i));
        // "hepsini önemli olarak işaretle" is not about finishing
        let marks_else = MARK.asked(c, i) && c.iter().any(|w| w == "olarak") && !done(c);
        let english = match c[i].as_str() {
            "complete" | "finish" | "tick" => true,
            "mark" => done(c),
            "check" => c.iter().any(|w| w == "off"),
            _ => false,
        };
        turkish && !marks_else || english && asked_in_english(c, i, false)
    };
    let finished = |c: &[String], i: usize| {
        let item = c.iter().any(|w| is_item(w));
        let turkish = one_of(&c[i], &FINISHED) || c[i] == "yaptim";
        let as_is = c.get(i + 1).is_none_or(|w| w != "olarak" && !is_item(w));
        let english = one_of(&c[i], &FINISHED_EN) && i > 0 && one_of(&c[i - 1], &["i", "ve", "have", "just", "are", "is", "were"]);
        turkish && as_is && (item || words.len() <= 3) || english && (item || words.len() <= 5)
    };
    !asks_to_keep(text) && clauses(text).iter().any(|c| whole(c) && (0..c.len()).any(|i| request(c, i) || report && finished(c, i)))
}

/// What an answer says was done to the user's tasks, notes or measurements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Claim {
    Added,
    Completed,
    Deleted,
    Changed,
}

/// Verb stems of a claim, folded: "sil" + "dim" in the first person, "silin" + "di" or "mistir" in
/// the passive ("-miş" alone is hearsay). The last field: the passive needs no "görev" or "not" beside
/// it; the others are also said of the world ("toplantı iptal edildi", "sunum tamamlandı").
const CLAIMS: [(&str, &str, Claim, bool); 12] = [
    ("ekle", "eklen", Claim::Added, true),
    ("kaydet", "kaydedil", Claim::Added, true),
    ("olustur", "olusturul", Claim::Added, false),
    ("kur", "kurul", Claim::Added, false),
    ("tamamla", "tamamlan", Claim::Completed, false),
    ("isaretle", "isaretlen", Claim::Completed, true),
    ("sil", "silin", Claim::Deleted, true),
    ("kaldir", "kaldiril", Claim::Deleted, false),
    ("temizle", "temizlen", Claim::Deleted, false),
    ("guncelle", "guncellen", Claim::Changed, true),
    ("degistir", "degistiril", Claim::Changed, false),
    ("ertele", "ertelen", Claim::Changed, false),
];
const FIRST_PERSON: [&str; 8] = ["dim", "dum", "tim", "tum", "dik", "duk", "tik", "tuk"];
const PASSIVE: [&str; 4] = ["di", "du", "mistir", "mustur"];

const CLAIMS_EN: [(&str, Claim, bool); 19] = [
    ("added", Claim::Added, true),
    ("saved", Claim::Added, true),
    ("recorded", Claim::Added, true),
    ("logged", Claim::Added, true),
    ("noted", Claim::Added, true),
    ("created", Claim::Added, false),
    ("scheduled", Claim::Added, false),
    ("set", Claim::Added, false),
    ("marked", Claim::Completed, true),
    ("completed", Claim::Completed, false),
    ("deleted", Claim::Deleted, true),
    ("removed", Claim::Deleted, true),
    ("cleared", Claim::Deleted, false),
    ("cancelled", Claim::Deleted, false),
    ("canceled", Claim::Deleted, false),
    ("updated", Claim::Changed, true),
    ("rescheduled", Claim::Changed, true),
    ("changed", Claim::Changed, false),
    ("moved", Claim::Changed, false),
];

/// The claim the word at `i` makes: what, whether PLA says it of itself ("ekledim", "I added"), and
/// whether its passive speaks for itself.
fn claimed(s: &[String], i: usize) -> Option<(Claim, bool, bool)> {
    let w = s[i].as_str();
    let after = |stem: &str, endings: &[&str]| w.strip_prefix(stem).is_some_and(|e| one_of(e, endings));
    let previous = i.checked_sub(1).map_or("", |p| s[p].as_str());
    let turkish = match previous {
        "iptal" if one_of(w, &["ettim", "ettik"]) => Some((Claim::Deleted, true, false)),
        "iptal" if one_of(w, &["edildi", "edilmistir"]) => Some((Claim::Deleted, false, false)),
        "not" if one_of(w, &["ettim", "ettik", "aldim", "aldik"]) => Some((Claim::Added, true, true)),
        "not" if one_of(w, &["edildi", "edilmistir", "alindi", "alinmistir"]) => Some((Claim::Added, false, true)),
        _ => CLAIMS.iter().find_map(|(own, passive, claim, clear)| {
            (after(own, &FIRST_PERSON) || after(passive, &PASSIVE)).then(|| (*claim, after(own, &FIRST_PERSON), *clear))
        }),
    };
    if turkish.is_some() {
        // "tamamlandı olarak görünüyor" names a state
        return turkish.filter(|_| s.get(i + 1).is_none_or(|n| !one_of(n, &["olarak", "mi", "mu", "diye"])));
    }
    let (_, claim, clear) = *CLAIMS_EN.iter().find(|(verb, _, _)| *verb == w)?;
    // back over "have just been" to who or what it is said of
    let is_link = |w: &String| one_of(w, &["have", "has", "ve", "is", "are", "was", "were", "been", "just", "now", "also", "already", "successfully", "all"]);
    let start = s[..i].iter().rposition(|w| !is_link(w)).map_or(0, |p| p + 1);
    let subject = start.checked_sub(1).map_or("", |p| s[p].as_str());
    let linked = s[start..i].iter().any(|w| one_of(w, &["have", "has", "ve", "is", "are", "was", "were", "been"]));
    let denied = s[..i].iter().any(|w| one_of(w, &["no", "nothing", "none", "not", "never", "t", "cannot", "if"]));
    let own = one_of(subject, &["i", "we"]);
    // "Added to your list."; "completed tasks: …" is a heading, "Noted." and "All set!" are manners
    let opens = subject.is_empty() && !one_of(w, &["noted", "set"]) && s.get(i + 1).is_none_or(|n| !is_item(n));
    (!denied && (own || opens || linked && !one_of(subject, &["you", "they", "he", "she"]))).then_some((claim, own, clear))
}

/// B-03: what `answer` claims was done, in the first person ("sildim", "I added") or, unless `data`,
/// in the passive ("görevleriniz silinmiştir", "marked as done"). An answer about the user's `data`
/// reports what was done before ("dün iki görev tamamlandı"), as does a sentence that cites a note.
/// `about_item`: the message is about a task or a note, so a passive is too. A verb of `heard` may be
/// repeated: the user or a note said it of something else ("fotoğraflarım silindi").
pub(super) fn claims(answer: &str, heard: &str, about_item: bool, data: bool) -> Vec<Claim> {
    let heard = loose_words(heard);
    let sentences = answer.split_inclusive(['.', '!', '?', ';', '\n']).filter(|s| !s.trim_end().ends_with('?'));
    sentences
        .flat_map(|sentence| {
            let cites = sentence.contains("[[");
            let s = loose_words(&without_quotes(sentence));
            let of_item = about_item || s.len() <= 2 || s.iter().any(|w| is_item(w));
            (0..s.len())
                .filter(|&i| !heard.contains(&s[i]))
                .filter_map(|i| claimed(&s, i).filter(|(_, own, clear)| *own || !data && !cites && (*clear || of_item)).map(|(claim, ..)| claim))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether an answer tells the user that they finished something ("tamamladınız").
pub(super) fn says_you_finished(answer: &str) -> bool {
    const YOU_DID: [&str; 6] = ["tamamladin", "tamamladiniz", "bitirdin", "bitirdiniz", "hallettin", "hallettiniz"];
    loose_words(answer).iter().any(|w| one_of(w, &YOU_DID))
}

/// Whether an answer asks the user for a task's id ("görevin ID'sini belirtin", "what is the task_id?").
pub(super) fn asks_for_an_id(answer: &str) -> bool {
    const ASKS: [&str; 11] = ["belirt", "paylas", "ver", "yaz", "gir", "gerek", "ihtiyac", "need", "provide", "give", "please"];
    answer.split_inclusive(['.', '!', '?', '\n']).any(|sentence| {
        let w = loose_words(sentence);
        let id = w
            .windows(2)
            .any(|p| (p[0].starts_with("gorev") || p[0].starts_with("task")) && (one_of(&p[1], &["id", "idsi", "idsini", "ids"]) || p[1].starts_with("kimli")));
        // "(Task ID: 9b97441744ee4aea…)" tells one
        let tells = w.iter().any(|w| w.len() >= 16 && w.chars().all(|c| c.is_ascii_hexdigit()));
        id && !tells && (sentence.trim_end().ends_with('?') || w.iter().any(|w| ASKS.iter().any(|a| w.starts_with(a))))
    })
}

/// `text` without what stands in quotes or in a [[link]]: titles are the user's words, not claims.
fn without_quotes(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((at, open, close)) =
        [("[[", "]]"), ("\"", "\""), ("“", "”"), ("«", "»")].iter().filter_map(|(o, c)| rest.find(o).map(|at| (at, *o, *c))).min_by_key(|(at, _, _)| *at)
    {
        let inner = &rest[at + open.len()..];
        let Some(end) = inner.find(close) else { break };
        out.push_str(&rest[..at]);
        out.push(' ');
        rest = &inner[end + close.len()..];
    }
    out + rest
}

/// Whether the message asks PLA to do something in the form of a question ("ekler misin?", "can you
/// add it?"); to be told something ("özetler misin?", "biliyor musun?") is a question like any other.
pub(super) fn asks_a_favour(text: &str) -> bool {
    let does = |w: &str| w.ends_with('r') && !w.ends_with("yor") && !one_of(w, &["bilir", "hatirlar"]);
    let favour = loose_words(text)
        .windows(2)
        .any(|p| does(&p[0]) && one_of(&p[1], &["misin", "misiniz", "musun", "musunuz"]) || one_of(&p[0], &["can", "could", "would", "will"]) && p[1] == "you");
    favour && !asks_to_see(text)
}

/// Whether the message asks PLA what it did ("sildin mi?", "did you add it?").
pub(super) fn asks_if_done(text: &str) -> bool {
    const YOU: [&str; 8] = ["din", "dun", "tin", "tun", "diniz", "dunuz", "tiniz", "tunuz"];
    loose_words(text)
        .windows(2)
        .any(|p| one_of(&p[1], &["mi", "mu"]) && YOU.iter().any(|e| p[0].ends_with(e)) || p[1] == "you" && one_of(&p[0], &["did", "have"]))
}

/// Whether a question is about what the user did ("dün ne yaptım?", "what did I do?").
pub(super) fn asks_about_own_past(text: &str) -> bool {
    let w = loose_words(text);
    w.iter().any(|w| w.chars().count() > 4 && FIRST_PERSON.iter().any(|e| w.ends_with(e)))
        || w.windows(2).any(|p| one_of(&p[0], &["did", "have"]) && one_of(&p[1], &["i", "we"]))
}

/// Whether the message only thanks or agrees: it asks for nothing new.
pub(super) fn acknowledges(text: &str) -> bool {
    const WORDS: [&str; 29] = [
        "tesekkur",
        "tesekkurler",
        "ederim",
        "sagol",
        "sag",
        "ol",
        "eyvallah",
        "tamam",
        "tamamdir",
        "peki",
        "evet",
        "super",
        "harika",
        "guzel",
        "iyi",
        "cok",
        "eline",
        "saglik",
        "ok",
        "okay",
        "thanks",
        "thank",
        "you",
        "a",
        "lot",
        "great",
        "perfect",
        "nice",
        "good",
    ];
    let w = loose_words(text);
    !w.is_empty() && w.iter().all(|w| one_of(w, &WORDS))
}

/// Whether an answer speaks of something done before ("zaten ekledim", "already added").
pub(super) fn says_already(text: &str) -> bool {
    let w = loose_words(text);
    w.iter().any(|w| one_of(w, &["zaten", "already"])) || w.windows(2).any(|p| p[0] == "daha" && p[1] == "once")
}

/// Whether the message only names something ("görevlerim", "proje durumu"): it reports and asks for
/// nothing, so what a lookup found answers it.
pub(super) fn only_names(text: &str) -> bool {
    let w = loose_words(text);
    let verb = |w: &String| {
        is_finished(w) || FIRST_PERSON.iter().any(|e| w.ends_with(e)) || ["acagim", "ecegim", "acagiz", "ecegiz", "yim", "yum"].iter().any(|e| w.ends_with(e))
    };
    w.len() <= 3 && !text.chars().any(|c| c.is_ascii_digit()) && !w.iter().any(verb) && !asks_to_keep(text)
}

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

    pub(super) fn name(self, lang: &str) -> &'static str {
        let (tr, en) = match self {
            Period::Yesterday => ("dün", "yesterday"),
            Period::Today => ("bugün", "today"),
            Period::ThisWeek => ("bu hafta", "this week"),
            Period::LastWeek => ("geçen hafta", "last week"),
            Period::ThisMonth => ("bu ay", "this month"),
            Period::LastMonth => ("geçen ay", "last month"),
        };
        if lang == "en" {
            en
        } else {
            tr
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
            let month = one_of(next, &["ay", "ayki", "ayin", "ayda", "aya"]);
            let the_last = i > 0 && one_of(at(i - 1), &["the", "past"]);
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

/// B-08: the calendar period the message names. Two of them ("geçen haftaya göre bu hafta") are the
/// model's to query one by one.
pub(super) fn period(text: &str) -> Option<Period> {
    let named = periods(&loose_words(text));
    let (_, _, first) = *named.first()?;
    named.iter().all(|(_, _, p)| *p == first).then_some(first)
}

/// Whether the message is only a period, as a follow-up is: "peki geçen hafta?", "and last month?".
pub(super) fn only_a_period(text: &str) -> bool {
    const AROUND: [&str; 24] = [
        "peki", "ya", "ve", "e", "ee", "tamam", "nasil", "nasildi", "ne", "kadar", "kac", "kacti", "icin", "da", "de", "ok", "and", "what", "how", "about",
        "for", "was", "it", "then",
    ];
    let w = loose_words(text);
    let named = periods(&w);
    !named.is_empty() && (0..w.len()).all(|i| one_of(&w[i], &AROUND) || named.iter().any(|(at, n, _)| (*at..at + n).contains(&i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_to_delete_is_told_from_what_only_sounds_like_one() {
        for q in [
            "Bütün görevlerimi sil",
            "butun gorevlerimi sil",
            "tüm notlarımı siler misin?",
            "Rapor yaz görevini sil",
            "Not al görevini sil",
            "yarınki hatırlatıcıyı iptal et",
            "Görevlerimi temizle lütfen",
            "dünkü uyku kaydımı silebilir misin",
            "bugünkü su ölçümünü kaldır",
            "eski görevleri silmek istiyorum",
            "hepsini sil",
            "sil şu görevi",
            "tamam, onu iptal et",
            "görevlerimi listele ve hepsini sil",
            "Delete all my tasks",
            "please delete the note about the gym",
            "can you cancel my reminder for tomorrow?",
            "I want you to remove every task",
            "clear my task list",
            "ok, delete them",
            "delete all of them",
            "görevlerin hepsini sil",
            "cancel it",
        ] {
            assert!(asks_to_delete(q), "{q}");
        }
        for q in [
            // a request to add, remind or note wins
            "takvimden sil diye bir görev ekle",
            "Dosyaları silmeyi yarın hatırlat",
            "eski görevleri sil diye not al",
            "not al: eski görevleri sil",
            "yeni görev: eski notları sil",
            "bütün görevlerimi sil ve yarına toplantı ekle",
            "remind me to delete the old notes tomorrow",
            "add a task: delete old notes",
            "make a note to clear the list",
            // reports, participles, questions, plans, the opposite
            "iptal edilen toplantı",
            "silinen görevler neler",
            "eski görevleri sildim",
            "görevi iptal ettim",
            "hangi görevi silmeliyim?",
            "görevi nasıl silerim?",
            "yarın eski notları silmem lazım",
            "görevleri silme",
            "görevi silmeni istemiyorum",
            "görevdeki Sil düğmesi nerede?",
            "how do I delete a task?",
            "which tasks did you delete?",
            "I deleted the old notes",
            "I need to delete the old notes tomorrow",
            "don't delete my tasks",
            // about something else: a thing to do, not a thing PLA keeps
            "Netflix aboneliğini iptal et",
            "yarın odamı temizle",
            "görevlerimi planla ve odamı temizle",
            "cancel my gym membership",
            "cancel that subscription",
            "remove all photos from my phone",
            "fotoğrafların hepsini sil",
            "can you clear that up for me",
            "bugün hangi görevlerim var?",
            "merhaba",
        ] {
            assert!(!asks_to_delete(q), "{q}");
        }
    }

    #[test]
    fn a_wish_to_see_something_is_told_from_a_report() {
        for q in ["tamamlanan görevleri göster", "toplantı notlarımı özetler misin", "bana dünü anlat", "show my completed tasks", "please summarize my notes"]
        {
            assert!(asks_to_see(q), "{q}");
        }
        for q in [
            "Sunumu anlat görevini tamamladım",
            "raporu gösterdim",
            "my list is done",
            "I found the keys",
            "görevi tamamla",
            "tell Ali about the meeting tomorrow",
        ] {
            assert!(!asks_to_see(q), "{q}");
        }
    }

    #[test]
    fn completing_everything_is_told_from_completing_one() {
        for q in [
            "Hepsini tamamla",
            "Tüm görevlerimi tamamlandı olarak işaretle",
            "bütün görevlerimi tamamla",
            "butun gorevleri bitir",
            "tümünü tamamlar mısın?",
            "bunların hepsini tamamla",
            "bugün hepsini tamamla",
            "tamam, hepsini işaretle",
            "her şeyi tamamla",
            "hepsini hallettim",
            "bütün görevlerimi bitirdim",
            "Complete all of them",
            "complete everything",
            "mark all my tasks as done",
            "can you mark every task as done?",
            "please tick them all",
            "I finished all my tasks",
            "everything is done",
        ] {
            assert!(asks_to_complete_all(q), "{q}");
        }
        for q in [
            "raporu tamamla",
            "Rapor yaz görevini tamamladım",
            "ikisini de tamamla",
            "hepsini tamamlamam lazım",
            "bütün görevleri bitirmek istiyorum",
            "bütün görevlerim bitti mi?",
            "tamamlanan tüm görevleri göster",
            "tüm görevlerimi listele",
            "hepsini önemli olarak işaretle",
            "derslerin hepsini bitirdim",
            "yarın bütün ödevleri tamamla",
            "bugün Suç ve Ceza'yı bitirdim, hepsini okudum",
            "bugün derste hepsini bitirdim ve çok yoruldum",
            "geçen hafta bütün görevlerimi tamamladım",
            "bütün görevleri tamamla diye bir görev ekle",
            "did I finish all my tasks?",
            "show all completed tasks",
            "check all my tasks",
            "I want to finish everything today",
            "I finished the report, that's all",
            "remind me to finish all my tasks",
            "teşekkürler, hepsi bu",
        ] {
            assert!(!asks_to_complete_all(q), "{q}");
        }
    }

    #[test]
    fn a_claim_is_told_from_a_report_of_the_data() {
        use Claim::*;
        for (answer, claim) in [
            ("Tüm görevleriniz silinmiştir.", Deleted),
            ("Görevlerini sildim.", Deleted),
            ("Hatırlatıcı iptal edildi.", Deleted),
            ("Notlarınız temizlendi", Deleted),
            ("Görev tamamlandı.", Completed),
            ("\"Rapor yaz\" görevini tamamladım!", Completed),
            ("Tamamlandı.", Completed),
            ("Görev tamamlandı olarak işaretlendi.", Completed),
            ("Tamam. Yarın 10:00 için hatırlatıcı ekledim.", Added),
            ("Kilonuz 130 kg olarak kaydedildi.", Added),
            ("10 bin adım yürüdüğünüzü not aldım.", Added),
            ("Hatırlatıcı kurdum.", Added),
            ("Notunuz güncellendi.", Changed),
            ("All tasks have been deleted.", Deleted),
            ("I've removed the reminder.", Deleted),
            ("The task is now marked as done.", Completed),
            ("I have marked the task \"Pay the rent\" as done.", Completed),
            ("Successfully added to your list.", Added),
            ("I just saved it.", Added),
            ("I set a reminder for 10:00.", Added),
            ("Your task has been moved to Friday.", Changed),
        ] {
            assert_eq!(claims(answer, "", false, false).first(), Some(&claim), "{answer}");
        }
        for answer in [
            "Merhaba! Nasıl yardımcı olabilirim?",
            "Bu hafta 3 görev tamamladın.",
            "Raporu tamamladığınızı görüyorum, tebrikler.",
            "Hiçbir şey silinmedi.",
            "Görevi ekleyemedim.",
            "Kaydetmek için \"Kaydet\" düğmesine basın.",
            "Görev \"tamamlandı\" olarak görünmüyor.",
            "Tamamlandı olarak işaretlemek için görevin adını yaz.",
            "Toplantı iptal edildi mi?",
            "Toplantının iptal edildiğini anladım.",
            "Yarınki maç iptal edildi, üzgünüm.",
            "Sunumun ilk bölümü tamamlandı, tebrikler!",
            "Sunum tamamlandı [[Toplantı]].",
            "\"Eski dosyalar silindi\" yazmışsın.",
            "Bunu not olarak saklayabilirim.",
            "Nothing was added.",
            "Your tasks have not been deleted.",
            "I couldn't mark it as done.",
            "You have completed 3 tasks this week.",
            "Completed tasks: none.",
            "Noted.",
            "You're all set!",
            "I have no tasks for tomorrow.",
            "I can add it if you tell me the day.",
            "Was it deleted?",
        ] {
            assert_eq!(claims(answer, "", false, false), [], "{answer}");
        }
        assert_eq!(claims("Rapor yaz artık tamamlandı.", "", true, false), [Completed], "the message named a task");
        // an answer from the data: only what PLA says of itself
        for answer in ["Dün iki görev tamamlandı.", "Görev silindi.", "Two tasks were completed yesterday."] {
            assert_eq!(claims(answer, "", false, true), [], "{answer}");
        }
        assert_eq!(claims("Yarın toplantın var, hatırlatıcı ekledim.", "", false, true), [Added]);
        // what the user or a note said of something else may be repeated
        assert_eq!(claims("Fotoğrafların silindi, üzüldüm.", "telefonumdaki fotoğraflar silindi", false, false), []);
    }

    #[test]
    fn what_a_question_is_about() {
        for q in ["yarına ekler misin?", "görevi tamamlayabilir misin", "could you add it"] {
            assert!(asks_a_favour(q), "{q}");
        }
        for q in ["ekledin mi?", "dünü özetler misin?", "bugün ne yaptığımı söyler misin?", "ne konuştuk biliyor musun?", "can you tell me what I did?"]
        {
            assert!(!asks_a_favour(q), "{q}");
        }
        assert!(asks_if_done("görevlerimi sildin mi?") && asks_if_done("did you add it?") && !asks_if_done("rapor bitti mi?"));
        assert!(asks_about_own_past("dün ne yaptım?") && asks_about_own_past("what did I do today?") && !asks_about_own_past("yarın ne işim var?"));
        assert!(acknowledges("teşekkürler, çok iyi") && acknowledges("thanks a lot") && !acknowledges("tamam, raporu da ekle"));
        assert!(only_names("görevlerim") && only_names("proje durumu"));
        for q in ["130 kiloyum", "annemi arayacağım", "raporu bitirdim", "yarın annemi hatırlat", "görev ekle"] {
            assert!(!only_names(q), "{q}");
        }
    }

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
            assert_eq!(period(q).map(|p| p.days(d(today))), Some((d(from), d(to))), "{q}");
        }
        for q in [
            "son 7 günde kaç saat uyudum?",
            "last 7 days",
            "over the last week",
            "in the last month",
            "dün gece kaç saat uyudum?",
            "how long did I sleep last night?",
            "geçen hafta sonu kaç adım attım?",
            "bu hafta geçen haftaya göre nasıl uyudum?",
            "dün ve bugün ne kadar su içtim",
            "bugüne kadar kaç adım attım",
            "haftaya kaç işim var",
            "kaç kiloyum?",
        ] {
            assert_eq!(period(q), None, "{q}");
        }
        for q in ["Peki geçen hafta?", "ya geçen ay", "bu hafta ne kadar?", "and last month?", "what about yesterday?"] {
            assert!(only_a_period(q), "{q}");
        }
        for q in ["peki geçen hafta ne yaptım?", "peki son 3 günde?", "geçen hafta toplantı nasıldı", "peki"] {
            assert!(!only_a_period(q), "{q}");
        }
    }
}
