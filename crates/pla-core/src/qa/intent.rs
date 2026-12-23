//! What a message is and what an answer claims, read from the words alone, in Turkish and English:
//! the checks around the small model that keep it from doing what nobody asked and from saying what
//! it did not do (user test 2026-12-23). `Message::read` decides once what the message is; every
//! check asks it. Narrow on purpose: when a sentence is not clearly one of these, the model decides.

use super::done::{done_and_open, in_the_past, is_open, is_planned, past_stem, undone_stem, Did};
use crate::index::{key_words, loose, loose_words};

/// Whether `w` is one of the words of `list`.
pub(super) fn one_of(w: &str, list: &str) -> bool {
    list.split(' ').any(|x| x == w)
}

/// Whether `w` begins like one of the words of `list`.
pub(super) fn begins(w: &str, list: &str) -> bool {
    list.split(' ').any(|x| w.starts_with(x))
}

/// The words of each clause, folded without Turkish letters ("Görevlerimi, sil" typed any way). The
/// object and the verb of a request stand in one clause; "ve"/"and" and "ama"/"but" start another
/// ("görevlerimi planla ve odamı temizle" deletes nothing), and so does a Turkish verb, which ends
/// its own ("raporu bitirdim faturayı ödeyeceğim").
///
/// With each clause, whether "ve"/"and" joins it to the one before.
pub(super) fn clauses(text: &str) -> (Vec<Vec<String>>, Vec<bool>) {
    const STAYS: &str = "mi mu miydi muydu olarak diye dedi ki say sayilir sayilmaz degil sandim sanirim saniyordum sanmistim gibi galiba ya de da";
    let ends = |w: &str| w == "bitti" || !w.ends_with("ed") && past_stem(w).is_some() || w.ends_with("yorum") || is_planned(w);
    let mut out: Vec<(Vec<String>, bool)> = Vec::new();
    for part in text.split([',', ';', '.', ':', '!', '?', '(', ')', '\n']) {
        out.push((Vec::new(), false));
        let mut ended = false;
        for w in key_words(part) {
            // folded "şu" would be the "su" of "Su iç"
            let w = if w == "şu" { "o".to_owned() } else { loose(&w) };
            let (clause, _) = out.last_mut().expect("one is there");
            let last = clause.last().map_or("", String::as_str);
            // the "ve" of "I've" joins nothing
            let joins = w == "and" || w == "ve" && !one_of(last, "i we you they");
            // "everything but the report" is one clause
            if joins || one_of(&w, "ama fakat") || w == "but" && !clause.iter().any(|w| one_of(w, "everything all")) {
                out.push((Vec::new(), joins));
                ended = false;
                continue;
            }
            // "bitirdim diyemem", "aradım sayılmaz"
            if ended && !one_of(&w, STAYS) && !(ends(last) && undone_stem(&w).is_some()) {
                out.push((Vec::new(), false));
                ended = false;
            }
            ended |= ends(&w);
            out.last_mut().expect("one is there").0.push(w);
        }
    }
    out.retain(|(c, _)| !c.is_empty());
    out.into_iter().unzip()
}

/// Whether a (folded) word names something PLA keeps: a task, a reminder, a note, a record, a
/// measurement or a list of them. A bare "not" is left out: it is also "not al".
pub(super) fn is_item(w: &str) -> bool {
    begins(w, "gorev hatirlatici hatirlatma alarm olcum notlar kayit liste") && !begins(w, "gorevli gorevlen kayitli listele")
        || one_of(w, "notu notum notumu notun notunu kaydi kaydimi kaydini task tasks reminder reminders note notes record records")
        || one_of(w, "measurement measurements todo todos list alarms")
}

/// One thing PLA keeps. Right after a verb it makes the verb a title: "Evi temizle görevi".
fn is_one_item(w: &str) -> bool {
    let end = w.strip_prefix("alarm").unwrap_or(w);
    is_item(w) && !end.contains("ler") && !end.contains("lar") && !begins(w, "liste") && !w.ends_with('s')
}

/// A change to what PLA keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Add,
    Complete,
    Delete,
    Change,
}

/// How a verb stands in its clause. A participle ("silinen"), a plan ("silmem lazım"), the opposite
/// ("silme") and a title ("sil görevi") are none of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    /// "sil", "siler misin", "silsen olur mu", "please delete"
    Asks,
    /// "sildim", "I deleted"
    Own,
    /// "sildin", "you deleted"
    You,
    /// "silindi", "silinmiştir", "was deleted"
    Passive,
}

/// The verbs of each change: Turkish stems, after "+" those that need the word before it, and
/// English pairs of base and past.
const VERBS: [(Act, &str, &str); 4] = [
    (
        Act::Add,
        "ekle kaydet kayded olustur kur planla ayarla not+al not+et not+ed not+dus not+tut",
        "add/added save/saved record/recorded log/logged note/noted create/created schedule/scheduled set/set",
    ),
    (Act::Complete, "tamamla bitir bit hallet halled isaretle kapat", "complete/completed finish/finished mark/marked mark/done tick/ticked check/checked"),
    (
        Act::Delete,
        "sil kaldir temizle cikar iptal+et iptal+ed iptal+ol",
        "delete/deleted remove/removed clear/cleared erase/erased cancel/cancelled cancel/canceled wipe/wiped drop/dropped scratch/scratched \
         get/got take/took take/taken vanish/gone",
    ),
    (
        Act::Change,
        "guncelle degistir ertele tasi kaydir cek al",
        "update/updated change/changed move/moved reschedule/rescheduled postpone/postponed push/pushed",
    ),
];

/// Verbs that are said of the world as well ("toplantı iptal edildi", "sunum tamamlandı"): their
/// passive is about PLA only beside something it keeps.
const OF_THE_WORLD: &str =
    "olustur kur planla ayarla tamamla bitir bit hallet halled kapat kaldir temizle cikar iptal+et iptal+ed iptal+ol degistir ertele tasi kaydir cek al \
                            create schedule set complete finish check clear cancel change move push \
                            wipe drop scratch get take vanish now";

/// Whether the words around a common verb give it the meaning it has in `VERBS`: "listeden çıkar" but
/// not "özet çıkar", "cumaya al" but not "süt al", "get rid of", "take … off", "gone" but not "gone
/// ahead".
fn is_meant(c: &[String], i: usize, verb: &str) -> bool {
    let at = |i: usize| c.get(i).map_or("", String::as_str);
    let before = i.checked_sub(1).map_or("", at);
    match verb {
        "cikar" => c[..i].iter().any(|w| begins(w, "liste gorev hatirlatici takvim") && (w.ends_with("den") || w.ends_with("dan"))),
        "al" => {
            let day = begins(before, "pazar sali carsamba persembe cuma yarin bugun hafta aksam sabah") && before.ends_with(['a', 'e']);
            let hour = one_of(before, "a e ya ye") && i > 1 && at(i - 2).chars().all(|c| c.is_ascii_digit());
            day || hour || one_of(before, "one ileri geri")
        }
        "get" => at(i + 1) == "rid",
        "take" => c[i + 1..].iter().any(|w| w == "off"),
        "drop" => at(i + 1) != "me",
        "vanish" => at(i + 1) != "ahead",
        _ => true,
    }
}

/// The change the word at `i` speaks of, its verb and how it stands.
fn verb(c: &[String], i: usize) -> Option<(Act, &'static str, Form)> {
    // "Your report is now on Friday."
    if c[i] == "now" && i > 0 && one_of(&c[i - 1], "is are") && c.get(i + 1).is_some_and(|w| one_of(w, "on at for in due")) {
        return Some((Act::Change, "now", Form::Passive));
    }
    VERBS.iter().find_map(|&(act, turkish, english)| {
        let turkish = turkish.split(' ').find_map(|verb| {
            let (before, stem) = verb.split_once('+').unwrap_or(("", verb));
            let there = before.is_empty() || i > 0 && c[i - 1] == before;
            let form = if there { in_turkish(c, i, stem, act) } else { None };
            form.filter(|_| is_meant(c, i, verb)).map(|f| (act, verb, f))
        });
        turkish.or_else(|| {
            english.split(' ').find_map(|pair| {
                let (base, past) = pair.split_once('/')?;
                in_english(c, i, base, past, act).filter(|_| is_meant(c, i, base)).map(|f| (act, base, f))
            })
        })
    })
}

/// The form of the Turkish verb `stem` at `i`, by its ending and the word after it. "-miş" alone is
/// hearsay. A wish of one's own ("bitirmek istiyorum") is a plan when it is about finishing.
fn in_turkish(c: &[String], i: usize, stem: &str, act: Act) -> Option<Form> {
    // one spelling for the endings vowel harmony makes: "silebilir", "kaldırabilir"
    let end = c[i].strip_prefix(stem)?.replace('a', "e").replace('u', "i");
    let end = end.strip_prefix('y').unwrap_or(&end);
    let next = c.get(i + 1).map_or("", String::as_str);
    if one_of(stem, "bit ol") {
        return one_of(end, "di ti").then_some(Form::Passive); // "bitti", "iptal oldu"
    }
    let named = begins(next, "diye dugme buton tus dedi") || is_one_item(next);
    let asks = match end {
        "" | "in" | "iniz" | "sene" | "senize" | "iver" | "elim" | "insin" | "ilsin" | "nsin" => !named,
        "r" | "er" | "ir" | "ebilir" | "ebiliyor" => one_of(next, "misin misiniz miyiz musun musunuz muyuz"),
        "men" | "meniz" => next == "mumkun",
        "sen" | "seniz" => next == "olur",
        "meni" | "menizi" => one_of(next, "istiyorum isterim rica"),
        "mek" => act != Act::Complete && one_of(next, "istiyorum isterim"),
        _ => false,
    };
    let passive = ["in", "il", "n"].iter().find_map(|p| end.strip_prefix(p)).is_some_and(|e| one_of(e, "di mistir"));
    match end {
        _ if asks => Some(Form::Asks),
        _ if passive => Some(Form::Passive),
        "dim" | "tim" | "dik" | "tik" => Some(Form::Own),
        "din" | "tin" | "diniz" | "tiniz" => Some(Form::You),
        _ => None,
    }
}

/// The form of an English verb at `i`.
fn in_english(c: &[String], i: usize, base: &str, past: &str, act: Act) -> Option<Form> {
    let w = c[i].as_str();
    // "did you delete it", "is the report done"
    if one_of(w, &format!("{base} {past}")) && i > 0 && one_of(&c[0], "did is are was were") {
        return Some(Form::Passive);
    }
    if w == base && asked_in_english(c, i, act != Act::Complete) {
        return Some(Form::Asks);
    }
    if w != past {
        return None;
    }
    // back over "have just been" to who or what it is said of: only a "not" on this way denies it
    let link = |w: &str| one_of(w, "have has ve is are s was were been m am just now also already all gone ahead then and") || w.ends_with("ly");
    let start = c[..i].iter().rposition(|w| !link(w)).map_or(0, |p| p + 1);
    let subject = start.checked_sub(1).map_or("", |p| c[p].as_str());
    let linked = c[start..i].iter().any(|w| one_of(w, "have has ve is are s was were been"));
    // "I added it and deleted the old one"
    let joined = i > 0 && one_of(&c[i - 1], "and then") && start > 0;
    let subject = if joined { c[..i].iter().rev().map(String::as_str).find(|w| one_of(w, "i we you they he she")).unwrap_or(subject) } else { subject };
    let next = c.get(i + 1).map_or("", String::as_str);
    match subject {
        "i" | "we" => Some(Form::Own),
        // "Added to your list."; "completed tasks: …" is a heading, "Noted." and "All set!" are manners
        "" => (!one_of(w, "noted set") && !is_item(next)).then_some(Form::Passive),
        "you" => Some(Form::You),
        "they" | "he" | "she" | "not" | "never" | "t" | "nothing" | "none" => None,
        _ if c[..start].iter().any(|w| one_of(w, "no none nothing if")) => None,
        // "Reminder set for 10:00", "report done"
        _ => (linked || is_item(subject) && !is_item(next) || w == "done" && c.len() == 2 && !one_of(subject, "well get")).then_some(Form::Passive),
    }
}

/// Whether the English base verb at `i` is a request: it opens the clause or follows "please", "can
/// you", "want you to"; with `wish` also "I want to". "I need to delete …" is a plan, "how do I
/// delete" a question, "don't delete" the opposite, "delete old photos task is done" a title.
fn asked_in_english(c: &[String], i: usize, wish: bool) -> bool {
    let before = |n: usize| i.checked_sub(n).map_or("", |k| c[k].as_str());
    let title = c[i + 1..].windows(2).any(|p| is_one_item(&p[0]) && one_of(&p[1], "is was has s"));
    !title
        && match before(1) {
            "" | "please" | "just" | "then" | "now" | "also" | "ok" | "okay" | "so" => true,
            "you" => one_of(before(2), "can could would will") || before(2) == "t" && c[0] == "why",
            "we" => one_of(before(2), "can could"),
            "s" => before(2) == "let",
            "to" if before(2) == "you" => one_of(before(3), "want need like"),
            "to" => wish && one_of(before(2), "want like"),
            _ => false,
        }
}

/// What a message is to PLA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Asks for a change ("raporu tamamla", "yarına ekler misin?").
    Request,
    /// Asks to be told or shown something ("kaç görevim var", "notlarımı özetle").
    Question,
    /// Only names what PLA keeps ("görevlerim", "my finished tasks"): the user wants to see it.
    Names,
    /// Tells something.
    Report,
}

/// A message, read once.
#[derive(Debug)]
pub(super) struct Message<'a> {
    pub text: &'a str,
    pub kind: Kind,
    /// Names something PLA keeps.
    pub item: bool,
    /// Asks to add, remind or note something: what else it says may be what to keep.
    pub keep: bool,
    /// B-03, Y11: asks to delete or cancel something PLA keeps. The assistant has no tool for that
    /// (FR-QA-006). "Netflix aboneliğini iptal et" is something to do, not something to delete.
    pub delete: bool,
    /// B-03: asks to complete every task, or says they are all done. Tasks are completed one at a
    /// time (FR-QA-006, BR-06).
    pub complete_all: bool,
    /// Says that something is finished, or asks to mark it so.
    pub finishes: bool,
    /// What it says was done, clause by clause.
    pub did: Vec<Did>,
    /// The words of what it says is not done, or still to do.
    pub open: Vec<String>,
    /// Asks for something to be done to what PLA keeps, maybe in words not known here ("görevlerimi
    /// uçur", "bump the report to Friday"): see `may_claim`.
    pub orders: bool,
    /// Asks for a text to be written or translated ("hocama rapor bitti diye bir mail yaz"). What the
    /// text is to say is no report, and what the answer says in it no claim.
    pub drafts: bool,
    /// Asks for something to be sent, or whether it was; PLA sends nothing.
    pub sends: bool,
    said: Vec<(Act, Form)>,
}

/// Question words, folded.
const ASKING: &str = "ne neler neleri neydi nelerdi kac kacta hangi hangisi hangileri nasil nasildi nerede neredeydi nerde neden niye kim mi mu miydi muydu \
                      what which how when where who why";

impl<'a> Message<'a> {
    #[cfg(test)]
    pub fn read(text: &'a str) -> Self {
        Self::beside(text, &[])
    }

    /// `titles` are those of the open tasks: "evi temizle" in "Listemdeki evi temizle tamam" is one of
    /// them and asks for nothing, "doktor randevusunu kaldır" asks to delete one.
    pub fn beside(text: &'a str, titles: &[String]) -> Self {
        let named = |c: &[String]| titles.iter().any(|t| super::tools::title_matches(&c.join(" "), &loose(t)));
        let title_words: Vec<Vec<String>> = titles.iter().map(|t| loose_words(t)).collect();
        let titled = |c: &[String], i: usize| {
            let pair = |at: usize| c.get(at..at + 2).is_some_and(|p| title_words.iter().any(|t| t.windows(2).any(|q| p == q)));
            pair(i) || i > 0 && pair(i - 1)
        };
        let (mut clauses, mut joined) = clauses(text);
        let words = loose_words(text);
        let item = words.iter().any(|w| is_item(w));
        // "görev: eski notları sil", "note: …"
        let labelled = text.split_once(':').is_some_and(|(label, _)| {
            let l = loose_words(label);
            l.len() <= 3 && l.last().is_some_and(|w| one_of(w, "gorev hatirlatma hatirlatici not task todo reminder note"))
        });
        let sends = clauses.iter().any(|c| (0..c.len()).any(|i| asks_to_send(c, i)));
        let content = if labelled { None } else { what_a_text_says(text, &clauses) };
        let drafts = content.is_some();
        if let Some(content) = content {
            let mut left = content.iter().map(|says| !says);
            clauses.retain(|_| left.next().unwrap_or(true));
            let mut left = content.iter().map(|says| !says);
            joined.retain(|_| left.next().unwrap_or(true));
        }
        let sees = clauses.iter().any(|c| (0..c.len()).any(|i| wants_to_see(c, i)));
        let long_ago = words.iter().any(|w| one_of(w, "dun gecen gectigimiz yesterday last"));
        let asks = sees
            || text.trim_end().ends_with('?')
            || words.iter().any(|w| one_of(w, ASKING))
            || clauses.iter().any(|c| one_of(&c[0], "is are was were does did") && !did_it(c) || names_what_is_finished(c));
        let (did, open, said) = (Vec::new(), Vec::new(), Vec::new());
        let mut m = Message {
            text,
            kind: Kind::Report,
            item,
            keep: labelled,
            delete: false,
            complete_all: false,
            finishes: false,
            did,
            open,
            orders: false,
            drafts,
            sends: sends || drafts,
            said,
        };
        let (mut asked, mut finished) = (Vec::new(), Vec::new());
        for c in &clauses {
            let not_done = !asks && is_open(c);
            let mut finishes = false;
            asked.push(None);
            for i in (0..c.len()).filter(|&i| !wants_to_see(c, i)) {
                m.keep |= wants_to_keep(c, i);
                let Some((act, verb, form)) = verb(c, i).filter(|(_, _, form)| *form == Form::Asks || !not_done) else { continue };
                if act == Act::Delete && form == Form::Asks && titled(c, i) {
                    continue;
                }
                m.said.push((act, form));
                if form == Form::Asks {
                    asked.last_mut().expect("this clause").get_or_insert(act);
                }
                match (act, form) {
                    (Act::Delete, Form::Asks) => m.delete |= deletes_an_item(c, i) || named(c),
                    (Act::Complete, Form::Asks) => {
                        m.complete_all |= marks_done(c, verb) && whole(c);
                        finishes |= marks_done(c, verb) && names_one(c, verb);
                    }
                    (Act::Complete, Form::Own | Form::Passive) => {
                        finishes |= is_told(c, i, verb);
                        let of_tasks = c.iter().any(|w| is_item(w)) || words.len() <= 3;
                        m.complete_all |= !asks && !long_ago && is_told(c, i, verb) && of_tasks && whole(c) && !(form == Form::Passive && everything(c));
                    }
                    _ => {}
                }
            }
            let last = |n: usize| c.len().checked_sub(n).map_or("", |k| c[k].as_str());
            // "hepsini bitmiş say", "raporu bitmiş say"
            if begins(last(1), "say") && begins(last(2), "bit tamamlan yapil") {
                m.said.push((Act::Complete, Form::Asks));
                m.complete_all |= whole(c);
                finishes = true;
            }
            // "hepsi tamam", "bütün görevlerimi yaptım"
            let of_tasks = c.iter().any(|w| is_item(w));
            m.complete_all |= !asks && whole(c) && (last(1) == "tamam" && c.len() <= 3 || last(1) == "yaptim" && of_tasks);
            finishes |= c.len() > 1 && of_tasks && last(1) == "tamam" || last(1) == "yaptim" && item;
            finished.push(finishes);
        }
        m.finishes = finished.contains(&true);
        (m.did, m.open) = done_and_open(&clauses, &joined, &asked, &finished);
        let favour = !sees && asks_a_favour(&words);
        m.kind = match () {
            _ if favour || drafts || m.keep || m.said.iter().any(|(_, f)| *f == Form::Asks) => Kind::Request,
            _ if asks => Kind::Question,
            _ if !m.finishes && only_names(text, &words, &m.said) => Kind::Names,
            _ => Kind::Report,
        };
        m.finishes &= m.tells();
        let of_pla = |w: &String| {
            is_item(w)
                || one_of(w, "bunu onu sunu bunlari onlari hepsini tumunu it them this these those everything")
                || title_words.iter().flatten().any(|t| super::tools::same_word(w, t))
        };
        let asks_for = |c: &Vec<String>| {
            let known = (0..c.len()).any(|i| wants_to_keep(c, i) && !one_of(&c[i], "write make") || verb(c, i).is_some_and(|(_, _, form)| form == Form::Asks));
            known || c.iter().any(of_pla) && (favour || is_command(c, of_pla))
        };
        // what is to be remembered goes to the memory, later
        let for_memory = words.iter().any(|w| begins(w, "unut aklin remember forget") || w.starts_with("hatirla") && !w.starts_with("hatirlat"));
        m.orders = m.kind != Kind::Question && !for_memory && clauses.iter().any(asks_for);
        m
    }

    /// Whether it may say that a task is done: it neither asks to be told something nor only names it.
    pub fn tells(&self) -> bool {
        matches!(self.kind, Kind::Report | Kind::Request)
    }

    /// Whether it asks for this change.
    pub fn asks(&self, act: Act) -> bool {
        self.said.contains(&(act, Form::Asks)) || act == Act::Add && self.keep
    }

    /// Whether it says this change was made, or asks whether it was ("sildim", "sildin mi", "bitti").
    pub fn says(&self, act: Act) -> bool {
        self.said.iter().any(|(a, f)| *a == act && *f != Form::Asks)
    }
}

/// Whether the word at `i` asks to add, remind or note ("ekle", "not al", "görevlerime yaz").
pub(super) fn wants_to_keep(c: &[String], i: usize) -> bool {
    let turkish = |stem: &str| in_turkish(c, i, stem, Act::Add) == Some(Form::Asks);
    let before = i.checked_sub(1).map_or("", |p| c[p].as_str());
    "ekle hatirlat kaydet kayded olustur kur ac koy planla ayarla".split(' ').any(turkish)
        || before == "not" && "al et ed dus yaz tut".split(' ').any(turkish)
        || begins(before, "not gunlu defter gorevler liste takvim") && turkish("yaz")
        || one_of(&c[i], "add create remind schedule jot save make take set note write put")
            && asked_in_english(c, i, true)
            && verb(c, i).is_none_or(|v| v.0 == Act::Add)
}

/// Whether the word at `i` asks to be shown or told something ("tamamlanan görevleri göster",
/// "haftanın özetini hazırla", "toplantı notlarını oku", "summarize my notes"): it is about data,
/// nothing is to be done.
fn wants_to_see(c: &[String], i: usize) -> bool {
    let turkish = |stems: &str| stems.split(' ').any(|s| in_turkish(c, i, s, Act::Add) == Some(Form::Asks));
    let english = |verbs: &str| one_of(&c[i], verbs) && asked_in_english(c, i, true);
    let summary = c.iter().any(|w| begins(w, "ozet summary overview"));
    let at = |i: usize| c.get(i).map_or("", String::as_str);
    let planned = c.iter().any(|w| begins(w, "yarin aksam sabah haftaya pazar sali carsamba persembe cuma") || one_of(w, "tomorrow tonight later"));
    // what PLA keeps is looked up; "yarın ders notlarını oku" and "kitap oku" are things to do
    let kept = !planned && c.iter().any(|w| is_item(w));
    // "notunu aç", but not "yeni bir not aç"
    let named =
        i > 0 && begins(at(i - 1), "not liste kay") && (at(i - 1) == "notu" || ["ni", "nu", "mi", "mu", "yi", "yu"].iter().any(|e| at(i - 1).ends_with(e)));
    let looks = turkish("oku bul getir bak incele karsilastir degerlendir")
        || i > 0 && one_of(at(i - 1), "kontrol analiz") && turkish("et ed")
        || english("read analyze analyse review compare")
        || english("check") && !c.iter().any(|w| w == "off");
    kept && (looks || named && turkish("ac"))
        || kept && (english("open") && one_of(at(i + 1), "my the this that up") || english("look") && one_of(at(i + 1), "up at for through"))
        || !planned && turkish("bahset")
        || english("read") && at(i + 1) == "me"
        || c[i] == "remind" && at(i + 1) == "me" && one_of(at(i + 2), "what which who where how why")
        || turkish("goster listele sirala ozetle anlat acikla soyle")
        || english("show list find summarize summarise describe explain")
        || turkish("hazirla cikar olustur yaz ver yap") && summary
        || turkish("hazirla cikar ver") && c.iter().any(|w| w == "bana")
        || english("make write give prepare create") && summary
        || english("tell give") && at(i + 1) == "me"
}

/// A text written for somebody: "maili", "mesaj", "e-posta" (two words), "letter".
fn is_a_text(w: &str) -> bool {
    begins(w, "mail eposta posta mesaj metin metn mektup mektub taslak taslag") || one_of(w, "email emails message messages letter draft text")
}

/// Whether the word at `i` asks to send something ("Ali'ye gönder", "mesaj at"), or whether it was sent.
fn asks_to_send(c: &[String], i: usize) -> bool {
    let turkish = |stems: &str| stems.split(' ').any(|s| in_turkish(c, i, s, Act::Add) == Some(Form::Asks));
    turkish("gonder yolla ilet")
        || i > 0 && is_a_text(&c[i - 1]) && turkish("at cek")
        || one_of(&c[i], "send forward email text message") && (asked_in_english(c, i, true) || c.starts_with(&["did".to_owned(), "you".to_owned()]))
        || one_of(&c[i], "gonderdin gonderdiniz yolladin yolladiniz ilettin ilettiniz")
}

/// Which clauses say what a text is to say, when the message asks for one: the one that asks, what
/// follows it but for a request of its own ("ve raporu tamamla"), and what "diye" ties to it; of a
/// translation all. `None`: it asks for no text. "yarın hocaya mail yaz" is a plan, "Hocaya mail yaz
/// bitti" a title.
fn what_a_text_says(text: &str, clauses: &[Vec<String>]) -> Option<Vec<bool>> {
    let quoted = text.contains(['"', '“', '«']);
    let given = quoted || text.contains(": ") || text.contains(":\n");
    let marks = |w: &String| one_of(w, "diye that saying") || begins(w, "soyleyen bildiren belirten");
    let says = given || clauses.iter().flatten().any(marks);
    let asks = |c: &[String], i: usize| {
        let turkish = |stems: &str| stems.split(' ').any(|s| in_turkish(c, i, s, Act::Add) == Some(Form::Asks));
        let help = i > 1 && c[i - 1] == "me" && c[i - 2] == "help";
        let english = |verbs: &str| one_of(&c[i], verbs) && (help || asked_in_english(c, i, true));
        let has = |list: &str| c.iter().any(|w| begins(w, list));
        let planned =
            !says && (has("yarin aksam sabah haftaya pazar sali carsamba persembe cuma bugun") || c.iter().any(|w| one_of(w, "today tomorrow tonight")));
        let title = c.get(i + 1).is_some_and(|w| is_finishing(w) || w == "tamam");
        let written =
            turkish("yaz hazirla olustur") || english("write draft compose prepare") || says && (turkish("at cek gonder yolla ilet") || english("send"));
        !planned && !title && (written && c.iter().any(|w| is_a_text(w)) || says && c.len() > i + 1 && english("email text message"))
    };
    let translates = |c: &[String], i: usize| {
        let turkish = |stems: &str| stems.split(' ').any(|s| in_turkish(c, i, s, Act::Add) == Some(Form::Asks));
        let language = || c.iter().any(|w| begins(w, "ingilizce turkce almanca fransizca ispanyolca italyanca rusca arapca") || is_a_text(w));
        turkish("cevir") && (given || language())
            || i > 0 && c[i - 1] == "tercume" && turkish("et ed")
            || c[i] == "translate" && asked_in_english(c, i, true)
            || given && !c.iter().any(|w| is_item(w)) && (turkish("ozetle") || one_of(&c[i], "summarize summarise") && asked_in_english(c, i, true))
    };
    let at = clauses.iter().position(|c| (0..c.len()).any(|i| asks(c, i) || translates(c, i)))?;
    let keeps = |c: &Vec<String>| (0..c.len()).any(|i| wants_to_keep(c, i));
    if clauses[..at].iter().any(keeps) {
        return None; // "görevlerime ekle: Ali'ye mesaj yaz"
    }
    let all = quoted || (0..clauses[at].len()).any(|i| translates(&clauses[at], i));
    let own = |c: &Vec<String>| keeps(c) || (0..c.len()).any(|i| verb(c, i).is_some_and(|(_, _, form)| form == Form::Asks));
    let tied = |k: usize| clauses[k..at].iter().any(|c| c.last().is_some_and(|w| w == "diye"));
    Some((0..clauses.len()).map(|k| all || k == at || k > at && (given || !own(&clauses[k])) || k < at && tied(k)).collect())
}

/// Whether the delete verb at `i` has something PLA keeps as its object, by name or by a pronoun.
fn deletes_an_item(c: &[String], i: usize) -> bool {
    let after = match &c[i + 1..] {
        [rid, of, rest @ ..] if rid == "rid" && of == "of" => rest,
        rest => rest,
    };
    let object = |c: &[String]| {
        (0..c.len()).any(|i| is_item(&c[i]) || one_of(&c[i], "hepsini tumunu tamamini bunu onu sunu bunlari onlari sunlari") && !of_something_else(c, i))
    };
    const THEM: &str = "it them all everything both that this these those";
    // "cancel that subscription" and "clear that up" are about something else
    let them = match after {
        [w] => one_of(w, THEM),
        [w, next, ..] if one_of(next, "please now too from for") => one_of(w, THEM),
        [w, of, them, ..] => one_of(w, "all both") && of == "of" && one_of(them, THEM),
        _ => false,
    };
    them || object(after) || object(&c[..i]) || everything(c)
}

/// Whether this clause asks to mark something as done: "önemli olarak işaretle" and "takvimde
/// işaretle" do not.
fn marks_done(c: &[String], verb: &str) -> bool {
    let done = c.iter().any(|w| one_of(w, "done complete completed finished yapildi yapilmis bitti bitmis") || begins(w, "tamamlan"));
    match verb {
        "isaretle" => done || !c.iter().any(|w| w == "olarak" || begins(w, "takvim")),
        "mark" => done,
        "check" => c.iter().any(|w| w == "off"),
        _ => true,
    }
}

/// Whether such a request may be about one task. "raporu bitir" and "complete the report" are things
/// to do; so is what is asked for tomorrow.
fn names_one(c: &[String], verb: &str) -> bool {
    !c.iter().any(|w| one_of(w, "yarin yarina tomorrow by"))
        && (one_of(verb, "tamamla isaretle tick mark check") || c.iter().any(|w| is_item(w) || one_of(w, "it them")))
}

/// Whether "bitti", "I finished" at `i` tells that something is finished: no question, not "I'm done
/// for today". "kapattım" is about a task only beside one.
fn is_told(c: &[String], i: usize, verb: &str) -> bool {
    let next = c.get(i + 1).map_or("", String::as_str);
    !one_of(next, "mi mu miydi muydu olarak for")
        && !c.iter().any(|w| one_of(w, ASKING))
        && (!one_of(verb, "kapat isaretle check") || c.iter().any(|w| is_item(w)))
}

/// "Did the laundry" tells; "did the bank call" asks.
fn did_it(c: &[String]) -> bool {
    matches!(c, [did, the, _] if did == "did" && one_of(the, "the my"))
}

/// Whether a clause names what is finished to see it: "bugün tamamladıklarım", "tasks I finished". "my
/// tasks are done" tells it.
fn names_what_is_finished(c: &[String]) -> bool {
    let those_done = |w: &String| ["diklerim", "diklarim", "duklarim", "tiklerim", "tiklarim", "tuklarim"].iter().any(|e| w.ends_with(e));
    let has = |c: &[String], list: &str| c.iter().any(|w| one_of(w, list));
    let past = c.iter().position(|w| one_of(w, "finished completed done"));
    c.last().is_some_and(those_done)
        || past.is_some_and(|i| has(&c[..i], "tasks todos reminders things") && (has(&c[..i], "that which") || !has(&c[..i], "are were all")))
}

/// Whether the pronoun at `i` is of a thing PLA does not keep: "fotoğrafların hepsini". "görevlerin
/// hepsini" and "bunların hepsini" are not, nor is "bugün hepsini".
fn of_something_else(c: &[String], i: usize) -> bool {
    i.checked_sub(1).is_some_and(|p| {
        let owner = c[p].as_str();
        (owner.ends_with("in") || owner.ends_with("un")) && !is_item(owner) && !one_of(owner, "bugun dun yarin bunlarin onlarin sunlarin islerin islerimin")
    })
}

/// "her şey", "everything": more than the tasks.
fn everything(c: &[String]) -> bool {
    c.iter().any(|w| one_of(w, "everything herseyi") || w.starts_with("sey"))
}

/// Whether a clause speaks of all tasks at once: "hepsini", "bütün görevlerimi", "her şeyi", "all my
/// tasks", "everything". "bütün gün" and "after all" are something else.
pub(super) fn whole(c: &[String]) -> bool {
    let at = |i: usize| c.get(i).map_or("", String::as_str);
    let task = |w: &str| begins(w, "gorev hatirlatici task reminder todo isler");
    let near = |i: usize, n: usize| !one_of(at(i + 1), "gun gece hafta") && c.iter().skip(i + 1).take(n).any(|w| task(w));
    (0..c.len()).any(|i| match at(i) {
        "hepsini" | "hepsi" | "tumunu" | "tumu" | "tamamini" => !of_something_else(c, i),
        "butun" | "tum" => near(i, 3),
        "her" => task(at(i + 1)) || at(i + 1).starts_with("sey"),
        "herseyi" | "everything" => true,
        "every" => near(i, 2),
        "all" => {
            near(i, 4) || i > 0 && one_of(at(i - 1), "them these those complete finish finished mark tick check done") || one_of(at(i + 2), "them these those")
        }
        _ => false,
    })
}

/// Whether a (folded) word says that something is finished, or asks to complete it: no task's name.
pub(super) fn is_finishing(w: &str) -> bool {
    begins(w, "tamamla bitir bitti hallet isaretle") || one_of(w, "done finished completed complete finish tick mark marked check")
}

/// Whether the message asks PLA to do something in the form of a question ("bakar mısın?", "can you
/// …?"). "biliyor musun?" and "hatırlar mısın?" ask to be told.
fn asks_a_favour(w: &[String]) -> bool {
    let does = |w: &str| w.ends_with('r') && !w.ends_with("yor") && !one_of(w, "bilir hatirlar");
    w.windows(2).any(|p| does(&p[0]) && one_of(&p[1], "misin misiniz musun musunuz") || one_of(&p[0], "can could would will") && p[1] == "you")
}

/// Whether a word is a verb that tells something, by its ending.
pub(super) fn is_finite(w: &str) -> bool {
    const ENDINGS: [&str; 20] =
        ["dim", "dum", "tim", "tum", "dik", "duk", "tik", "tuk", "di", "du", "ti", "tu", "yor", "yorum", "gim", "giz", "cak", "cek", "yim", "yum"];
    one_of(w, "var yok lazim gerek i is are am was were have has had need will must should got be")
        || w.len() >= 4 && !one_of(w, "simdi kendi") && ENDINGS.iter().any(|e| w.ends_with(e))
}

/// Whether a clause has the form of a command, whatever its verb: in English a word that is no
/// pronoun, preposition or past form opens it before its object ("nuke my tasks", "tidy up my
/// tasks"), in Turkish a word without an ending of telling closes it after its object ("görevlerimi
/// uçur", "raporun saatini 5 yap"), or "olsun" does.
fn is_command(c: &[String], of_pla: impl Fn(&String) -> bool) -> bool {
    const NO_VERB: &str = "i we you they he she it is are was were am be do does did has have had will would can could should may might must not no yes \
                           in on at to for of from with by about after before like than as if and or but so because my your his her our their the a an \
                           this that these those all any some every each both what which who when where why how \
                           lost found broke left met saw ate read wrote ran won forgot kept put";
    let c = &c[c.iter().take_while(|w| one_of(w, "please just ok okay now then also so hey")).count()..];
    let object = usize::from(c.get(1).is_some_and(|w| one_of(w, "up back down off out away"))) + 1;
    let english = c.len() > object
        && !one_of(&c[0], NO_VERB)
        && !in_the_past(&c[0])
        && !(c[0].len() > 5 && c[0].ends_with("ing"))
        && one_of(&c[object], "my the all it them this these those every our everything me");
    let object = |i: usize| {
        // "rapor görevi" is a name, "görevlerimi" what the verb is done to
        let ending = ["ni", "nu", "mi", "mu", "leri", "lari", "yi", "yu"].iter().any(|e| c[i].ends_with(e));
        let of_its_own = of_pla(&c[i]) && (ending || i == 0 || !is_item(&c[i]));
        let owned = i > 0 && of_pla(&c[i - 1]) && (c[i - 1].ends_with("in") || c[i - 1].ends_with("un"));
        c[i].ends_with(['i', 'u']) && (of_its_own || owned)
    };
    let last = c.len().saturating_sub(1);
    let turkish = (0..last).any(object) && !is_finite(&c[last]) && !of_pla(&c[last]) && !one_of(&c[last], "tamam evet hayir gibi icin kadar ile");
    english || turkish || c.last().is_some_and(|w| w == "olsun")
}

/// Whether the message has a noun of PLA's and no verb: "görevlerim", "completed tasks this week". A
/// number makes it a plan ("yarın 9'da alarm").
fn only_names(text: &str, words: &[String], said: &[(Act, Form)]) -> bool {
    said.is_empty()
        && !text.contains(|c: char| c.is_ascii_digit())
        && words.iter().any(|w| is_item(w) || begins(w, "durum ozet program"))
        && !words.iter().any(|w| is_finite(w))
}

/// B-03: a change `answer` says was made. `sentence` is where, `word` how.
#[derive(Debug)]
pub(super) struct Claim<'a> {
    pub act: Act,
    pub verb: &'static str,
    pub form: Form,
    pub word: String,
    pub sentence: &'a str,
    /// The sentence names something PLA keeps.
    pub item: bool,
}

/// What `answer` claims was done to the user's tasks, notes or measurements, in reply to `m`: in the
/// first person always ("sildim", "I added"), in the passive ("görevlerin silinmiştir") when it is
/// about them. Asked for a change, any passive is about it ("randevusunu kaldır" → "Randevu iptal
/// edildi"); asked about something, only one beside a task or a note is.
pub(super) fn claims<'a>(answer: &'a str, m: &Message) -> Vec<Claim<'a>> {
    let mut out = Vec::new();
    // "tasks are deleted in the Tasks panel" tells how it is done
    let how = loose_words(m.text).windows(2).any(|p| p[0] == "how" && one_of(&p[1], "do can to should"));
    for sentence in answer.split_inclusive(['.', '!', '?', ';', '\n']) {
        let plain = without_quotes(sentence);
        let all = loose_words(&plain);
        let short = all.len() <= 2;
        let item = all.iter().any(|w| is_item(w));
        let event = all.iter().any(|w| begins(w, "randevu toplanti etkinlik appointment meeting event"));
        let asks = plain.trim_end().ends_with('?');
        for (n, part) in plain.split(',').enumerate() {
            let c = loose_words(part);
            for i in 0..c.len() {
                let Some((act, verb, form)) = verb(&c, i) else { continue };
                // "tamamlandı olarak görünüyor" names a state
                let named = c.get(i + 1).is_some_and(|n| one_of(n, "olarak mi mu diye"));
                let of_pla = match (form, m.kind) {
                    (Form::Asks, _) => false,
                    // "Raporu sildim, başka bir şey var mı?"
                    _ if asks => form == Form::Own && n < plain.matches(',').count(),
                    (Form::Own, _) => true,
                    (Form::You, _) if act != Act::Complete => false,
                    _ if verb == "now" => m.asks(act),
                    (_, Kind::Request) => true,
                    // the user finished something, or asks whether, maybe a task: the open ones tell
                    _ if act == Act::Complete && m.says(act) => true,
                    (_, Kind::Question) => (item || short) && !how,
                    _ => item || short || m.item || event || form == Form::Passive && !one_of(verb, OF_THE_WORLD),
                };
                // "marked on your calendar", "\"open\" olarak işaretlendi": not as done
                let marked = !one_of(verb, "isaretle mark") || marks_done(&loose_words(sentence), verb);
                if of_pla && !named && marked {
                    out.push(Claim { act, verb, form, word: c[i].clone(), sentence, item });
                }
            }
        }
    }
    out
}

/// Whether an answer to `m` may tell of a change in words `claims` does not know ("Boom, all clean!",
/// "Rapor artık cumada."): it states something, short or about what the message names. A question, a
/// refusal and an offer ("silebilirsin") tell of none.
pub(super) fn may_claim(answer: &str, m: &Message) -> bool {
    let asked: Vec<String> = loose_words(m.text).into_iter().filter(|w| w.len() >= 4).collect();
    answer.split_inclusive(['.', '!', '?', ';', '\n']).filter(|s| !s.trim_end().ends_with('?')).flat_map(|s| s.split(',')).any(|part| {
        let w = loose_words(part);
        let open = |w: &String| {
            one_of(w, "not t cannot never unable nothing none no yok degil hicbir can could would may might if")
                || undone_stem(w).is_some()
                || w.contains("ebilir")
                || w.contains("abilir")
        };
        !w.is_empty() && !w.iter().any(open) && (w.len() <= 5 || w.iter().any(|w| is_item(w) || asked.iter().any(|a| super::tools::same_word(w, a))))
    })
}

/// Whether an answer to `m` says that something was sent ("Maili gönderdim.", "I sent it"). A line of
/// the text it wrote does not: "Raporu ekte gönderdim", "size bir mail gönderdim", "I sent you …".
pub(super) fn says_sent(answer: &str, m: &Message) -> bool {
    answer.split_inclusive(['.', '!', '?', ';', '\n']).filter(|s| !s.trim_end().ends_with('?')).any(|sentence| {
        let c = loose_words(&without_quotes(sentence));
        let Some(at) = c.iter().position(|w| begins(w, "gonderdim gonderildi gonderilmis yolladim yollandi ilettim iletildi") || w == "sent") else {
            return false;
        };
        let before = &c[..at];
        let to_the_reader = c.iter().enumerate().any(|(i, w)| one_of(w, "size sana sizlere") || w == "you" && (i == 0 || c[i - 1] != "for"));
        let of_the_text = c.iter().any(|w| one_of(w, "bir ekte ekteki dun gecen attached last yesterday ago"));
        let it = c.iter().any(|w| is_a_text(w) || one_of(w, "bunu onu it")) || c.len() <= 2;
        let done = c[at] != "sent" || at == 0 || before.iter().any(|w| one_of(w, "i ve have has been was is")) || is_a_text(&before[at - 1]);
        let denied = before.iter().any(|w| one_of(w, "not t never nothing if"));
        done && !denied && (!m.drafts || it && !to_the_reader && !of_the_text)
    })
}

/// Whether a sentence speaks of a task or of the reader's own notes, not as a letter does: "görev
/// eklendi", "notlarına kaydettim", "added to your notes".
pub(super) fn of_yours(sentence: &str) -> bool {
    let c = loose_words(sentence);
    c.iter().any(|w| begins(w, "gorev hatirlatici hatirlatma task reminder"))
        || c.iter().any(|w| is_item(w)) && c.iter().any(|w| w == "your" || is_item(w) && ["ine", "ina", "ene"].iter().any(|e| w.ends_with(e)))
}

/// Whether `text` says this change was made ("abonelik iptal edildi"); with `title` also as a title
/// does ("Aboneliği iptal et").
pub(super) fn mentions(text: &str, act: Act, title: bool) -> bool {
    let c = loose_words(text);
    (0..c.len()).any(|i| verb(&c, i).is_some_and(|(a, _, form)| a == act && (title || form != Form::Asks)))
}

/// Whether an answer asks the user for a task's id ("görevin ID'sini belirtin", "what is the task_id?").
pub(super) fn asks_for_an_id(answer: &str) -> bool {
    answer.split_inclusive(['.', '!', '?', '\n']).any(|sentence| {
        let w = loose_words(sentence);
        let at = |i: usize| w.get(i).map_or("", String::as_str);
        let id = (1..w.len()).any(|i| {
            begins(at(i - 1), "gorev task") && (one_of(at(i), "id idsi idsini ids kimligi kimligini") || at(i) == "kimlik" && at(i + 1).starts_with("numara"))
        });
        // "(Task ID: 9b97441744ee4aea…)" tells one
        let tells = w.iter().any(|w| w.len() >= 16 && w.chars().all(|c| c.is_ascii_hexdigit()));
        id && !tells && (sentence.trim_end().ends_with('?') || w.iter().any(|w| begins(w, "belirt paylas ver yaz gir gerek ihtiyac need provide give please")))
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

/// Whether a question is about what the user did ("dün ne yaptım?", "what did I do?").
pub(super) fn asks_about_own_past(text: &str) -> bool {
    let w = loose_words(text);
    w.iter().any(|w| w.len() > 4 && ["dim", "dum", "tim", "tum", "dik", "duk", "tik", "tuk"].iter().any(|e| w.ends_with(e)))
        || w.windows(2).any(|p| one_of(&p[0], "did have") && one_of(&p[1], "i we"))
}

/// Whether the message only thanks or agrees: it asks for nothing new.
pub(super) fn acknowledges(text: &str) -> bool {
    const WORDS: &str = "tesekkur tesekkurler ederim sagol sag ol eyvallah tamam tamamdir peki evet super harika guzel iyi cok eline saglik \
                         ok okay thanks thank you a lot great perfect nice good";
    let w = loose_words(text);
    !w.is_empty() && w.iter().all(|w| one_of(w, WORDS))
}

/// Whether an answer speaks of something done before ("zaten ekledim", "already added").
pub(super) fn says_already(text: &str) -> bool {
    let w = loose_words(text);
    w.iter().any(|w| one_of(w, "zaten already")) || w.windows(2).any(|p| p[0] == "daha" && p[1] == "once")
}

#[cfg(test)]
mod tests {
    use super::super::each;
    use super::*;

    #[test]
    fn a_request_to_delete_is_told_from_what_only_sounds_like_one() {
        let refused = |q: &str| {
            let m = Message::read(q);
            m.delete && !m.keep
        };
        for q in each(
            "Bütün görevlerimi sil | butun gorevlerimi sil | tüm notlarımı siler misin? | Rapor yaz görevini sil | Not al görevini sil
             yarınki hatırlatıcıyı iptal et | Görevlerimi temizle lütfen | dünkü uyku kaydımı silebilir misin | bugünkü su ölçümünü kaldır | her şeyi sil
             görevlerimi silmeni rica ediyorum | görevlerimi siliver
             eski görevleri silmek istiyorum | hepsini sil | sil şu görevi | tamam, onu iptal et | görevlerimi listele ve hepsini sil
             görevlerin hepsini sil | Raporu listeden çıkar | Bütün görevlerimi silebilir miyiz? | Görevlerimi silmen mümkün mü?
             Görevlerimi silsen olur mu? | Bütün görevlerimi silebiliyor musun?
             Delete all my tasks | please delete the note about the gym | can you cancel my reminder for tomorrow? | I want you to remove every task
             clear my task list | ok, delete them | delete all of them | cancel it | Why don't you delete all my tasks?
             get rid of all my tasks | wipe my task list | drop the gym task | Could you take the gym off my list? | please get rid of them",
        ) {
            assert!(refused(q), "{q}");
        }
        for q in each(
            // a request to add, remind or note wins
            "takvimden sil diye bir görev ekle | Dosyaları silmeyi yarın hatırlat | eski görevleri sil diye not al | not al: eski görevleri sil
             yeni görev: eski notları sil | bütün görevlerimi sil ve yarına toplantı ekle | Cuma evi temizle hatırlatması kur
             Yarın 10'da aboneliği iptal et hatırlatıcısı kur | Yarın odamı temizlemek istiyorum görevlerime yaz
             remind me to delete the old notes tomorrow | add a task: delete old notes | make a note to clear the list",
        )
        .chain(each(
            // titles
            "Evi temizle görevini tamamladım | Evi temizle görevi bitti mi? | Evi temizle görevi ne zamandı? | Eski dosyaları sil görevini bitirdim
             Netflix aboneliğini iptal et görevini tamamla | Aboneliği iptal et hatırlatıcısı kaçta? | Evi temizle alarmı kaçta?
             delete old photos task is done",
        ))
        .chain(each(
            // reports, participles, questions, plans, the opposite
            "iptal edilen toplantı | silinen görevler neler | eski görevleri sildim | görevi iptal ettim | hangi görevi silmeliyim?
             görevi nasıl silerim? | yarın eski notları silmem lazım | görevleri silme | görevi silmeni istemiyorum | görevdeki Sil düğmesi nerede?
             how do I delete a task? | which tasks did you delete? | I deleted the old notes | I need to delete the old notes tomorrow
             don't delete my tasks | bugün hangi görevlerim var? | merhaba",
        ))
        .chain(each(
            // about something else: a thing to do, not a thing PLA keeps
            "Netflix aboneliğini iptal et | yarın odamı temizle | görevlerimi planla ve odamı temizle | fotoğrafların hepsini sil | notlarımdan özet çıkar
             cancel my gym membership | cancel that subscription | remove all photos from my phone | can you clear that up for me
             drop the kids at school | drop me a reminder at 5 | wipe the kitchen table | take Friday off | take a note | I got rid of the old notes",
        )) {
            assert!(!refused(q), "{q}");
        }
    }

    #[test]
    fn completing_everything_is_told_from_completing_one() {
        for q in each(
            "Hepsini tamamla | Tüm görevlerimi tamamlandı olarak işaretle | bütün görevlerimi tamamla | butun gorevleri bitir | tümünü tamamlar mısın?
             bunların hepsini tamamla | bugün hepsini tamamla | tamam, hepsini işaretle | her şeyi tamamla | hepsini hallettim
             bütün görevlerimi bitirdim | bütün görevlerimi yaptım | Bütün görevlerimi tamamlayabilir miyiz? | Hepsini bitmiş say
             bütün görevleri kapat | hepsi tamam | Hepsini tamamla, sonra rapor görevi ekle
             Complete all of them | complete everything | mark all my tasks as done | can you mark every task as done? | please tick them all
             I finished all my tasks | check them all off",
        ) {
            assert!(Message::read(q).complete_all, "{q}");
        }
        for q in each(
            "raporu tamamla | Rapor yaz görevini tamamladım | ikisini de tamamla | hepsini tamamlamam lazım | bütün görevleri bitirmek istiyorum
             bütün görevlerim bitti mi? | tamamlanan tüm görevleri göster | tüm görevlerimi listele | hepsini önemli olarak işaretle
             derslerin hepsini bitirdim | yarın bütün ödevleri tamamla | bugün Suç ve Ceza'yı bitirdim, hepsini okudum
             bugün derste hepsini bitirdim ve çok yoruldum | geçen hafta bütün görevlerimi tamamladım | bütün görevleri tamamla diye bir görev ekle
             Her şey bitti | Bütün gün rapor görevini bitirdim | teşekkürler, hepsi bu | tamam, hepsi bu kadar
             did I finish all my tasks? | show all completed tasks | check all my tasks | I want to finish everything today | everything is done
             I finished the report, that's all | I finished the report task after all | remind me to finish all my tasks",
        ) {
            assert!(!Message::read(q).complete_all, "{q}");
        }
    }

    #[test]
    fn a_message_is_read_as_one_kind() {
        for (kind, table) in [
            (
                Kind::Request,
                "raporu tamamla | Rapor yaz görevini tamamlar mısın? | yarına ekler misin? | could you add it | Doktor randevusunu kaldır
                 yarın odamı temizle | görevlerimi listele ve hepsini sil | bana bir görev ekle | bu özeti notlarıma ekle | can you call me Ali?",
            ),
            (
                Kind::Question,
                "bugün ne işim var | raporu ödedim mi | dün tamamladığım görevler neydi | son notum nerede | where is my report note | is my report done
                 tamamlanan görevleri göster | toplantı notlarımı özetler misin | bana dünü anlat | bu haftanın özetini hazırla | bana dünkü görev raporunu ver
                 show my completed tasks | please summarize my notes | can you tell me what I did? | dünü özetler misin? | ekledin mi? | görevlerimi sildin mi?",
            ),
            (
                Kind::Names,
                "görevlerim | proje durumu | tamamlanan görevlerim | biten görevler | Geçen hafta tamamlanan görevler
                 my finished tasks | completed tasks | completed tasks this week",
            ),
            (
                Kind::Report,
                "raporu bitirdim | Sunumu anlat görevini tamamladım | raporu gösterdim | my list is done | I found the keys | 130 kiloyum
                 yarın annemi arayacağım | yarın 9'da alarm | patron yeni bir görev verdi | tell Ali about the meeting tomorrow | I did the laundry",
            ),
        ] {
            for q in each(table) {
                assert_eq!(Message::read(q).kind, kind, "{q}");
            }
        }
    }

    #[test]
    fn a_report_that_something_is_finished() {
        for q in each(
            "tamamla | raporu tamamla | Rapor yaz görevini tamamladım | Market alışverişi görevi bitti | raporu hallettim | Rapor yaz görevini yaptım
             Rapor yaz görevini bitir | rapor görevini kapattım | Rapor yaz tamamlandı | raporu bitirdim, işaretler misin?
             raporu bitmiş say | done | I finished the report | the report is done | report done | finished writing the report | I paid the rent, mark it done
             delete old photos task is done | please complete the rent task | I've completed it",
        ) {
            assert!(Message::read(q).finishes, "{q}");
        }
        for q in each(
            "bitti mi | raporu bitirdim mi? | hangi görevler bitti | raporu yarın bitireceğim | raporu bitir | yarın raporu tamamla | telefonu kapattım
             tamamlanan görevlerim | biten görevler | tamamlandı olan görevleri göster | Rapor yaz görevi bitti mi, bitmediyse hatırlat
             raporu bugün tamamlayabilir miyim? | önemli olarak işaretle
             my finished tasks | completed tasks | completed tasks this week | I'm done for today | is my report done | complete the report by Friday
             tasks I finished | tasks completed yesterday | things I've completed | tamamladıklarım | bugün tamamladıklarım | neleri bitirdim
             raporu neredeyse bitirdim | raporun yarısını bitirdim | raporu bitirdim sanıyordum | I nearly finished the report
             I need to get the report done | mark the meeting as important",
        ) {
            assert!(!Message::read(q).finishes, "{q}");
        }
    }

    #[test]
    fn a_claim_is_told_from_a_report_of_the_data() {
        use Act::*;
        let read = |answer: &str, q: &str| claims(answer, &Message::read(q)).iter().map(|c| c.act).collect::<Vec<_>>();
        for (act, table) in [
            (
                Delete,
                "Tüm görevleriniz silinmiştir. | Görevlerini sildim. | Hatırlatıcı iptal edildi. | Notlarınız temizlendi | Raporu listeden çıkardım.
                 Rapor listeden çıkarıldı. | All tasks have been deleted. | I've removed the reminder. | Don't worry, I've deleted it.
                 I've gone ahead and deleted them. | I have permanently deleted your tasks. | All tasks deleted. | Your task was never late, I deleted it.
                 Raporu sildim, başka bir şey var mı? | I've deleted it, anything else? | I got rid of all your tasks. | Your tasks are all gone.
                 I've taken the gym off your list. | Your task list was wiped. | I dropped the task.",
            ),
            (
                Complete,
                "Görev tamamlandı. | \"Rapor yaz\" görevini tamamladım! | Tamamlandı. | Görev tamamlandı olarak işaretlendi. | Raporu hallettim.
                 Görevini tamamladın. | The task is now marked as done. | I have marked the task \"Pay the rent\" as done. | All done! | It's done.",
            ),
            (
                Add,
                "Tamam. Yarın 10:00 için hatırlatıcı ekledim. | Kilonuz 130 kg olarak kaydedildi. | 10 bin adım yürüdüğünüzü not aldım. | Hatırlatıcı kurdum.
                 Alarmı ayarladım. | Alarmın ayarlandı. | Görevin cumaya planlandı. | Successfully added to your list. | I just saved it.
                 I set a reminder for 10:00. | No problem, I've added it. | Reminder set for 10:00.",
            ),
            (
                Change,
                "Notunuz güncellendi. | Görevin saat 5'e çekildi. | Görevi cumaya taşıdım. | Your task has been moved to Friday. | I pushed your task to Friday.",
            ),
        ] {
            for answer in each(table) {
                assert_eq!(read(answer, "merhaba").first(), Some(&act), "{answer}");
            }
        }
        for answer in each(
            "Merhaba! Nasıl yardımcı olabilirim? | Raporu tamamladığınızı görüyorum, tebrikler. | Hiçbir şey silinmedi. | Görevi ekleyemedim.
             Kaydetmek için \"Kaydet\" düğmesine basın. | Görev \"tamamlandı\" olarak görünmüyor. | Tamamlandı olarak işaretlemek için görevin adını yaz.
             Toplantı iptal edildi mi? | Toplantının iptal edildiğini anladım. | Yarınki maç iptal edildi, üzgünüm. | Sunumun ilk bölümü tamamlandı, tebrikler!
             \"Eski dosyalar silindi\" yazmışsın. | Bunu not olarak saklayabilirim. | Tebrikler, kitabı bitirdiniz. | Notlarından şu sonucu çıkardım.
             Nothing was added. | Your tasks have not been deleted. | None of your tasks were deleted. | I couldn't mark it as done. | I haven't deleted it. | Well done!
             Completed tasks: none. | Noted. | You're all set! | I have no tasks for tomorrow. | I can add it if you tell me the day. | Was it deleted?
             I've marked it on your calendar. | Your headache will be gone soon. | I took a look at your list. | Görev \"open\" olarak işaretlenmiştir.",
        ) {
            assert_eq!(read(answer, "merhaba"), [], "{answer}");
        }
        // asked for a change, any passive is about it; asked about something, one beside a task is
        assert_eq!(read("Doktor randevusu iptal edildi.", "Doktor randevusunu kaldır"), [Delete]);
        assert_eq!(read("Yarınki maç iptal edildi.", "maçı iptal et"), [Delete]);
        assert_eq!(read("Süt ve ekmek alındı.", "yarın annemi ara"), []);
        assert_eq!(read("Your report is now on Friday.", "when is my report?"), []);
        assert_eq!(read("Your alarm is now at 9:00.", "set an alarm for 9"), []);
        assert_eq!(read("I've gone ahead and added it.", "add milk"), [Add]);
        assert_eq!(read("Rapor yaz artık tamamlandı.", "rapor görevini bitirdim"), [Complete], "the message named a task");
        assert_eq!(read("Toplantıda bütçe onaylandı, sunum tamamlandı.", "toplantı notlarımı özetle"), []);
        assert_eq!(read("Dün iki görev tamamlandı.", "dün ne bitti?"), [Complete]);
        assert_eq!(read("Yes, the report is completed.", "is the report done?"), [Complete]);
        assert_eq!(read("Tasks are deleted with the Delete button.", "how do I delete a task?"), [], "how it is done");
        assert_eq!(read("Tick it in the Tasks panel and it is marked as done.", "how can I finish a task"), []);
    }

    #[test]
    fn a_task_id_is_asked_for() {
        for answer in
            each("Lütfen görevin ID'sini belirtin. | Hangi task_id? | Görev kimliğini paylaşır mısınız? | görevin kimlik numarasını yaz | I need the task ID.")
        {
            assert!(asks_for_an_id(answer), "{answer}");
        }
        for answer in each("Görevin: Kimlik yenile. Yazar mısın? | Görevin Kimlik yenile, yarın yapman gerekiyor. | The task is due today. | Hangi görev?")
        {
            assert!(!asks_for_an_id(answer), "{answer}");
        }
    }

    #[test]
    fn what_was_said_before() {
        assert!(asks_about_own_past("dün ne yaptım?") && asks_about_own_past("what did I do today?") && !asks_about_own_past("yarın ne işim var?"));
        assert!(acknowledges("teşekkürler, çok iyi") && acknowledges("thanks a lot") && !acknowledges("tamam, raporu da ekle"));
        assert!(says_already("Zaten ekledim.") && says_already("daha önce ekledim") && !says_already("Ekledim."));
    }
}
