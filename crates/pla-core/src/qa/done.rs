//! B-03, B-11: what a message says was done and what it leaves open, clause by clause. A task is
//! completed only when one clause both names it and says that it is done; "raporu bitirdim ama
//! faturayı ödemedim" is about two tasks.

use super::intent::{begins, clauses, is_finishing, is_finite, is_item, one_of, wants_to_keep, Act};

/// Common English past forms whose task is written in the present ("paid" → "Pay the rent").
pub(super) const IRREGULAR: [(&str, &str); 8] =
    [("paid", "pay"), ("bought", "buy"), ("sent", "send"), ("went", "go"), ("did", "do"), ("made", "make"), ("took", "take"), ("got", "get")];

/// A first person past ("ödedim") or an English past form ("called", "paid").
pub(super) fn in_the_past(word: &str) -> bool {
    past_stem(word).is_some() || IRREGULAR.iter().any(|(past, _)| *past == word)
}

/// The stem of a past verb, folded ("odedim" → "ode"), "called" → "call".
pub(super) fn past_stem(word: &str) -> Option<&str> {
    ["dim", "dum", "tim", "tum", "ed"].iter().find_map(|e| word.strip_suffix(e)).filter(|stem| stem.chars().count() >= 2)
}

/// The stem of a Turkish verb that says something is not done ("ödemedim", "ödemeden" → "ode"). "namaz"
/// and "tamam" are none.
pub(super) fn undone_stem(word: &str) -> Option<&str> {
    const ENDINGS: [&str; 24] = [
        "medim", "madim", "medik", "madik", "medin", "madin", "medi", "madi", "mediler", "madilar", "memisim", "mamisim", "memis", "mamis", "miyorum",
        "muyorum", "miyor", "muyor", "meden", "madan", "mez", "maz", "mem", "mam",
    ];
    ENDINGS
        .iter()
        .find_map(|e| word.strip_suffix(e))
        .filter(|stem| stem.chars().count() >= if word.ends_with(['z', 'm']) && !word.ends_with("im") { 3 } else { 2 })
}

/// "ödeyeceğim", "ödemeliyim": still to be done.
pub(super) fn is_planned(w: &str) -> bool {
    w.contains("acag") || w.contains("eceg") || w.ends_with("meliyim") || w.ends_with("maliyim")
}

/// Whether a clause says that something is not done, or not yet: "I haven't paid the rent", "aradım
/// sayılmaz", "neredeyse bitirdim", "ödemem lazım". "I forgot to tick it off" does not.
pub(super) fn is_open(c: &[String]) -> bool {
    const NOT_DONE: &str = "degil neredeyse yarisi yarisini sandim saniyordum sanmistim yerine lazim gerek gerekiyor gerekli haric disinda gibi \
                            not never t havent hasnt hadnt didnt isnt arent wasnt nearly almost hardly barely neither without thought wish want supposed should if except excluding but \
                            will ll going need must";
    let next = |i: usize| c.get(i + 1).map_or("", String::as_str);
    let marks = c.iter().any(|w| begins(w, "isaretle tamamla") || one_of(w, "mark tick check"));
    c.iter().enumerate().any(|(i, w)| {
        one_of(w, NOT_DONE)
            || undone_stem(w).is_some()
            || is_planned(w)
            || one_of(w, "unuttum forgot") && !marks
            || one_of(w, "half instead") && one_of(next(i), "of the my")
            || one_of(w, "have has got") && next(i) == "to"
            || one_of(w, "could would might") && next(i) == "have"
            || w == "before" && next(i).ends_with("ing")
            || in_the_past(w) && one_of(next(i), "me us") // "the bank called me"
    })
}

/// Words that name no task: "tamam, o görevi bugün hallettim" says only that one is done.
const NAMELESS: &str =
    "tamam tamamdir evet bunu onu sunu bunlari onlari isi isini bugun bugunku simdi demin once yeni artik ben lutfen olarak nihayet sonunda olan \
                        bir icin yaptim hafta ay gun kac tane iki uc bu da de ki mi mu ne ve ya \
                        please the that this its one have just now with already and for thanks today finally yes okay did off \
                        is it am to my of on in me as so ok do ll you can could would";

/// The words that can name a task: no "görevi", no "bunu", no "tamamladım".
fn own(words: &[String]) -> impl Iterator<Item = String> + '_ {
    words.iter().filter(|w| w.chars().count() >= 2 && !one_of(w, NAMELESS) && !is_item(w) && !is_finishing(w)).cloned()
}

/// Every word of a message that can name a task.
pub(super) fn own_words(text: &str) -> Vec<String> {
    own(&clauses(text).0.concat()).collect()
}

/// "yaptım", "did": they name a task only beside what was done.
pub(super) fn is_light(w: &str) -> bool {
    one_of(w, "yaptim did")
}

/// Whether a clause says no more than that something is over: "süt bitti", "I finished the coffee". It
/// may be used up; "hallettim" and "Süt al görevi bitti" say that a task is done.
fn is_over(c: &[String]) -> bool {
    let over = |w: &String| begins(w, "bitti bitir") || w == "finished";
    c.iter().any(over) && !c.iter().any(|w| is_item(w) || is_finishing(w) && !over(w))
}

/// Whether a word speaks of getting something: "al", "satın", "buy". What ran out is still to be got.
pub(super) fn is_getting(w: &str) -> bool {
    const WORDS: &str = "al alma almak almayi alim alimi satin temin ismarla ismarlama buy buying get getting order ordering purchase purchasing grab";
    one_of(w, WORDS) || w.starts_with("siparis")
}

/// What one clause of a message says was done.
#[derive(Debug, Default)]
pub(super) struct Did {
    /// The words that can name it.
    pub own: Vec<String>,
    /// It says that something is finished, or asks to mark it so.
    pub finishes: bool,
    /// It says only that something is over (`is_over`).
    pub over: bool,
    /// Whose part it names, and the part: "raporun taslağını".
    parts: Vec<(String, String)>,
}

impl Did {
    /// Whether `word` names only what the finished thing is a part of: "raporun taslağını bitirdim" is
    /// not "Rapor yaz". "Raporun yazımını" and "faturanın ödemesini" are what their titles say.
    pub fn only_part_of(&self, word: &str, title: &str) -> bool {
        let title = crate::index::loose_words(title);
        let mut parts = self.parts.iter().filter(|(owner, _)| owner == word).map(|(_, part)| part).peekable();
        parts.peek().is_some() && parts.all(|part| !title.iter().any(|t| t.len() > 1 && part.starts_with(t.as_str())))
    }
}

/// The nouns of a clause in the genitive, each with the noun that is a part of it. "Tamamı" and
/// "hepsi" are the thing itself.
fn parts_of(c: &[String]) -> Vec<(String, String)> {
    const WHOLE: &str = "hepsi hepsini tamami tamamini tumu tumunu butunu butununu";
    let of = |w: &String| w.len() > 4 && (w.ends_with("in") || w.ends_with("un"));
    let names: Vec<String> = own(c).collect();
    let part = |w: &&String| (w.ends_with(['i', 'u']) || of(w)) && !one_of(w, WHOLE);
    names.iter().enumerate().filter(|(_, w)| of(w)).filter_map(|(i, w)| Some((w.clone(), names[i + 1..].iter().find(part)?.clone()))).collect()
}

/// What the clauses say was done, and the words of what they leave open ("faturayı ödemedim", "will
/// pay the rent"). A clause without a verb goes with the one after it ("raporu ve faturayı
/// hallettim"), or when it is `joined` with the one before ("I finished the report and the rent"), a verb alone with the clause before ("raporu teslim ettim, tamamla").
pub(super) fn done_and_open(clauses: &[Vec<String>], joined: &[bool], asks: &[Option<Act>], finishes: &[bool]) -> (Vec<Did>, Vec<String>) {
    #[derive(Clone, Copy, PartialEq)]
    enum Part {
        Did,
        Open,
        /// Says something else ("rapor görevim vardı", "the report is ready").
        Says,
        Bare,
    }
    let parts: Vec<Part> = clauses
        .iter()
        .zip(asks.iter().zip(finishes))
        .map(|(c, (asks, finishes))| match asks {
            Some(Act::Complete) => Part::Did,
            Some(_) => Part::Open,
            None if (0..c.len()).any(|i| wants_to_keep(c, i)) || is_open(c) => Part::Open,
            None if *finishes || c.iter().any(|w| is_finishing(w) || in_the_past(w)) => Part::Did,
            None if c.iter().any(|w| one_of(w, "tomorrow later next yarin sonra")) => Part::Open,
            None if c.iter().any(|w| is_finite(w)) => Part::Says,
            None => Part::Bare,
        })
        .collect();
    let mut did: Vec<Did> = Vec::new();
    let mut open = Vec::new();
    // "I finished the report but not all of it"
    let partly = |(c, part): (&Vec<String>, &Part)| {
        *part == Part::Open
            && !c.iter().any(|w| is_item(w))
            && c.iter().any(|w| one_of(w, "hepsi hepsini tamami tamamini tamamen tam all completely fully entirely"))
    };
    if clauses.iter().zip(&parts).any(partly) {
        return (did, own(&clauses.concat()).collect());
    }
    let mut waiting: Vec<String> = Vec::new(); // bare names, for the clause after them
    let mut before = Part::Bare; // the last clause that was not bare
    for (i, c) in clauses.iter().enumerate() {
        let mut names: Vec<String> = own(c).collect();
        match parts[i] {
            Part::Bare => {
                waiting.append(&mut names);
                continue;
            }
            Part::Did => {
                if names.is_empty() && i > 0 {
                    match parts[i - 1] {
                        Part::Says => names.extend(own(&clauses[i - 1])),
                        Part::Did if finishes[i] => {
                            let said = did.last_mut().expect("the clause before");
                            said.finishes = true;
                            said.over &= is_over(c); // "süt bitti, tamamla"
                            before = Part::Did;
                            continue;
                        }
                        _ => {}
                    }
                }
                // after something left open it is not clear whose names they are
                if before != Part::Open {
                    names.append(&mut waiting);
                }
                // "ödevimi yaptım": the verb of "Ödev yap"; alone it says nothing
                if !names.is_empty() {
                    names.extend(c.iter().filter(|w| is_light(w)).cloned());
                }
                did.push(Did { own: names, finishes: finishes[i], over: is_over(c), parts: parts_of(c) });
            }
            Part::Open => {
                for w in &names {
                    // "ödemedim", "ödeyemedim" as the verb that would say it is done
                    if let Some(stem) = undone_stem(w) {
                        let able = stem.trim_end_matches(['e', 'a']).trim_end_matches('y');
                        open.extend([format!("{stem}dim"), format!("{able}dim")]);
                    }
                }
                open.append(&mut names);
                open.append(&mut waiting);
            }
            Part::Says => {}
        }
        waiting.clear();
        before = parts[i];
    }
    // "I paid the rent and the report", "raporu bitirdim, faturayı da"; "sıra faturada" goes with nothing
    let last = clauses.len().saturating_sub(1);
    let too = clauses.last().is_some_and(|c| joined[last] || c.iter().any(|w| one_of(w, "da de too also well")));
    match before {
        Part::Did if !too => {}
        Part::Did => did.last_mut().expect("the clause before").own.append(&mut waiting),
        Part::Open => open.append(&mut waiting),
        _ => {}
    }
    (did, open)
}
