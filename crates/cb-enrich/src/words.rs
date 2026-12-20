//! Notes related by the words they share: used until the small model that matches by meaning is there.
//!
//! Only words that say something count: none of the everyday ones, a rare one more than one half the notes have, and
//! a name or a tag more than another word. One shared word is never enough unless it is a rare name. Better no related
//! note than a poor one.

use std::collections::{HashMap, HashSet};

use cb_store::Shared;
use cb_types::{Analysis, EntityKind, EntryId};

/// At most this many related notes.
pub(crate) const KEEP: usize = 3;
/// Words looked up for one note, in the order of the text.
const MAX_WORDS: usize = 60;
const NAME: f32 = 2.0;
const TAG: f32 = 1.5;
const WORD: f32 = 1.0;
/// What two short notes have to share.
const ENOUGH: f32 = 1.6;
/// A note of more words than this has to share more: long texts have words in common by chance.
const SHORT: usize = 25;
const PER_WORD: f32 = 0.05;
const ENOUGH_FOR_LONG: f32 = 5.0;
/// In a small collection a word is rare however many of its few notes have it, up to a point.
const FEW_NOTES: f32 = 40.0;

/// Words that are in no stopword list and still say nothing about what a note is about.
const EVERYDAY: &str = "able about above accept across act action actually add after again age ago agree allow almost \
    alone along already also although always american among amount another answer any anyone anything anyway appear \
    april argue argument around ask august author aware away back bad based basic become been before begin behind \
    being believe best better between beyond big bit body book both bring build call came cannot care case \
    certain chance change child children choice choose claim class clear clearly close come common compare complete \
    concept consider contain continue could country couple course create cut date day days deal december deep depend \
    describe despite difference different difficult discuss does doing done doubt down during each early earlier \
    easy either else end english enough entire especially even evening event ever every everyday everyone everything \
    everywhere exactly example exist expect experience explain express extent face fact fall false far february feel \
    feeling felt few find first follow following form forget found four french friday friend full further future \
    general generally german get give given goes going gone good got great group grow half hand happen hard hear \
    heart help hence here high hold home hope hour house however huge human idea imagine important impossible \
    include including indeed inside instead interest interesting into involve issue january job july june just keep \
    kind knew know knowing known large last late later learn least leave left less let letter level life light like \
    likely line list listen little live living long look lose lost lot low made main make making man many march \
    matter maybe mean meaning means men mere merely might minute moment monday month more morning most mostly \
    mother move much must name near necessary need neither never new next night nobody none nor normal note notes \
    nothing notice november now number obvious obviously october off often old once one only onto open order \
    ordinary other others otherwise ought out over own page paper part particular particularly past pay people per \
    perhaps person piece place play point possible possibly power present probably problem process prove purpose put \
    question quite quote rather reach read reading real really reason recent regard relate related remain remember \
    require rest result return right room said same saturday saw say saying second see seem seems seen sense \
    sentence separate september set several shall she should show side similar simple simply since single situation \
    small some somebody somehow someone something sometimes somewhere soon sort sound speak spend stand start state \
    stay step still stop story strange strong student study stuff such suggest sunday suppose sure system take taken \
    talk teacher tell ten term than that then there therefore these they thing things think thinking third this \
    those though thought three through throughout thursday thus time times today together told tomorrow tonight too \
    took top toward towards treat true truly try trying tuesday turn two type under understand understanding \
    unless until upon use used useful using usual usually value various version very view wait walk want was watch \
    way wednesday week well went were what whatever when whenever where whereas whether which while whole whom whose \
    why will win wish with within without woman women wonder word words work works world worse worth would write \
    writer writing written wrong year years yes yesterday yet you young";

/// A word, name or tag of a note, and what it counts when another note has it too.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Term {
    pub what: Shared,
    weight: f32,
}

/// What in `text` is worth finding in other notes. `analysis` adds the tags and the people and places, if there is one.
pub(crate) fn terms(text: &str, analysis: Option<&Analysis>) -> Vec<Term> {
    let lang = analysis.map_or("en", |a| a.language.as_str());
    let everyday: HashSet<&str> = EVERYDAY.split_whitespace().collect();
    let telling = |w: &str| {
        let lower = w.to_lowercase();
        w.chars().count() >= 3 && w.chars().any(char::is_alphabetic) && !everyday.contains(lower.as_str())
    };
    let stem = |w: &str| cb_text::tokens::content_words(w, lang).into_iter().next();
    let names: HashSet<String> = analysis
        .iter()
        .flat_map(|a| &a.entities)
        .filter(|e| matches!(e.kind, EntityKind::Person | EntityKind::Place | EntityKind::Organization))
        .flat_map(|e| cb_text::tokens::words(&e.name))
        .map(str::to_lowercase)
        .collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut from = 0;
    for w in cb_text::tokens::words(text) {
        let at = w.as_ptr() as usize - text.as_ptr() as usize;
        let before = text[from..at].trim_end();
        // A capital letter makes a name, but not at the start of a sentence and not in German.
        let opens = from == 0 || before.ends_with(['.', '!', '?', ':', '\u{2026}', '\u{201C}', '"']) || text[from..at].contains('\n');
        from = at + w.len();
        let Some(key) = stem(w).filter(|s| telling(w) && !everyday.contains(s.as_str())) else { continue };
        let name = names.contains(&w.to_lowercase())
            || (!opens && lang != "de" && w.starts_with(char::is_uppercase) && w.chars().any(char::is_lowercase));
        if seen.insert(key.clone()) && out.len() < MAX_WORDS {
            // The search knows word stems itself, but "Locke's" would only find "Locke's".
            let word = if w.contains(['\'', '\u{2019}']) { key } else { w.to_lowercase() };
            out.push(Term { what: Shared::Word(word), weight: if name { NAME } else { WORD } });
        }
    }
    for tag in analysis.iter().flat_map(|a| &a.tags) {
        if cb_text::tokens::words(tag).into_iter().any(telling) {
            out.push(Term { what: Shared::Tag(tag.clone()), weight: TAG });
        }
    }
    out
}

/// What two notes have to share, for the longer of them.
fn enough(words: usize) -> f32 {
    (ENOUGH + words.saturating_sub(SHORT) as f32 * PER_WORD).min(ENOUGH_FOR_LONG)
}

/// The notes that share enough with `entry`, best first. `having[i]` are the notes that have `terms[i]`, out of `notes`.
pub(crate) fn sharing(entry: EntryId, terms: &[Term], having: &[Vec<EntryId>], notes: u32) -> Vec<(EntryId, f32)> {
    let all = (notes as f32).max(FEW_NOTES);
    let mut sum: HashMap<EntryId, f32> = HashMap::new();
    for (term, with) in terms.iter().zip(having) {
        // One in twenty notes, or fewer, is rare; what half of them have counts next to nothing.
        let rare = ((all / with.len().max(1) as f32).ln() / 20f32.ln()).clamp(0.0, 1.0);
        for id in with.iter().filter(|id| **id != entry) {
            *sum.entry(*id).or_default() += term.weight * rare;
        }
    }
    let need = enough(terms.len());
    let mut found: Vec<_> = sum.into_iter().filter(|(_, s)| *s >= need).collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    found
}

/// Whether a note that shares `sum` shares enough for its own length too.
pub(crate) fn holds_for(text: &str, sum: f32) -> bool {
    sum >= enough(terms(text, None).len())
}

/// The strength of a link, from 0 to 1.
pub(crate) fn strength(sum: f32) -> f32 {
    sum / (sum + 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Relates the first of `notes` to the others, as the store would find them.
    fn related(notes: &[&str]) -> Vec<usize> {
        let ids: Vec<EntryId> = notes.iter().map(|_| EntryId::new()).collect();
        let terms = terms(notes[0], None);
        let has = |text: &str, t: &Term| match &t.what {
            Shared::Word(w) => {
                let stems = cb_text::tokens::content_words(text, "en");
                cb_text::tokens::content_words(w, "en").iter().all(|s| stems.contains(s))
            }
            Shared::Tag(_) => false,
        };
        let having: Vec<Vec<EntryId>> = terms
            .iter()
            .map(|t| ids.iter().zip(notes).filter(|(_, n)| has(n, t)).map(|(id, _)| *id).collect())
            .collect();
        sharing(ids[0], &terms, &having, u32::try_from(notes.len()).unwrap())
            .into_iter()
            .map(|(id, _)| ids.iter().position(|i| *i == id).unwrap())
            .collect()
    }

    #[test]
    fn one_word_is_not_enough_but_two_or_a_name_are() {
        let found = related(&[
            "Maybe identity is kept by memory, as I think Locke says.",
            "I think people like to say things about the world.",
            "The identity card was in the drawer.",
            "Without memory there is no identity through sleep.",
            "What would Locke make of a brain in a vat?",
        ]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.contains(&3) && found.contains(&4));
    }

    #[test]
    fn what_every_note_has_relates_none() {
        let notes: Vec<String> = (0..60).map(|n| format!("Identity and memory, remark {n}x.")).collect();
        let notes: Vec<&str> = notes.iter().map(String::as_str).collect();
        assert!(related(&notes).is_empty());
    }
}
