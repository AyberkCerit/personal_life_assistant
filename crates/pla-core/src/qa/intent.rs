//! What a message asks for, read from its words alone: the checks around the small model that keep
//! it from saying or doing what nobody asked (user test 2026-12-23). They are narrow on purpose, in
//! Turkish and English: when a sentence is not clearly one of these, the model decides as before.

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
    const SEE: [&str; 17] = [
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
        "soyle",
        "soyler",
    ];
    const SEE_EN: [&str; 9] = ["show", "list", "tell", "give", "find", "summarize", "summarise", "describe", "explain"];
    clauses(text).iter().any(|c| {
        (0..c.len()).any(|i| {
            // "Sunumu anlat görevini tamamladım": a task's title
            one_of(&c[i], &SEE) && c.get(i + 1).is_none_or(|w| !is_item(w)) || one_of(&c[i], &SEE_EN) && asked_in_english(c, i, true)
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
    let object = |c: &[String]| c.iter().any(|w| is_item(w) || one_of(w, &THEM));
    !asks_to_keep(text)
        && clauses(text).iter().any(|c| {
            (0..c.len()).any(|i| {
                let turkish = DELETE.iter().any(|v| v.asked(c, i)) || i > 0 && c[i - 1] == "iptal" && DO.asked(c, i);
                let english = one_of(&c[i], &["delete", "remove", "clear", "cancel", "erase"]) && asked_in_english(c, i, true);
                let after = &c[i + 1..];
                // "clear that up" is about something else
                let them = after.first().is_some_and(|w| one_of(w, &THEM_EN)) && after.get(1).is_none_or(|w| w != "up");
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

/// Whether a clause speaks of all tasks at once: "hepsini", "bütün görevlerimi", "her şeyi", "all my
/// tasks", "everything". "ödevlerin hepsini" is all of something else.
fn whole(c: &[String]) -> bool {
    let near = |i: usize, n: usize, f: &dyn Fn(&str) -> bool| c.iter().skip(i + 1).take(n).any(|w| f(w));
    let task = |w: &str| {
        ["gorev", "hatirlatici", "task", "reminder", "todo"].iter().any(|s| w.starts_with(s)) || one_of(w, &["isler", "isleri", "islerim", "islerimi"])
    };
    c.iter().enumerate().any(|(i, w)| match w.as_str() {
        "hepsini" | "hepsi" | "tumunu" | "tumu" | "tamamini" => i.checked_sub(1).is_none_or(|p| {
            let owner = c[p].as_str();
            let genitive = (owner.ends_with("in") || owner.ends_with("un")) && !one_of(owner, &["bugun", "dun", "yarin"]);
            !genitive || task(owner) || one_of(owner, &["bunlarin", "onlarin", "sunlarin", "islerin", "islerimin"])
        }),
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
        for q in ["Sunumu anlat görevini tamamladım", "raporu gösterdim", "my list is done", "I found the keys", "görevi tamamla"] {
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
}
