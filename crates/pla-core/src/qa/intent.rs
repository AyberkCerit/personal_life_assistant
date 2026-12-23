//! What a message asks for, read from its words alone: the checks around the small model that keep
//! it from saying or doing what nobody asked (user test 2026-12-23). They are narrow on purpose, in
//! Turkish and English: when a sentence is not clearly one of these, the model decides as before.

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
fn is_item(w: &str) -> bool {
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

/// B-03, Y11: whether the user asks to delete or cancel something PLA keeps ("bütün görevlerimi sil",
/// "hepsini sil", "cancel the reminder"). The assistant has no tool for that (FR-QA-006), so the
/// answer is not left to the model. The thing must be named, or be a pronoun: "aboneliği iptal et" is
/// something to do, not something to delete.
pub fn asks_to_delete(text: &str) -> bool {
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
}
