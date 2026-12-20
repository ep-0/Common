//! A deterministic safety guard for outbound further-reading queries and returned results.
//!
//! Conservative, case-insensitive phrase checks for operational-harm intent (practical how-to wording aimed at a
//! dangerous category, method-seeking self-harm phrasing, abuse material, personal-data lookups). It is designed to let
//! academic and philosophical topics through ("ethics of suicide", "just war theory", "drug legalization ethics").
//! The model-side prompt rule is the first line; this guard cannot be bypassed by the model.

/// Words for dangerous categories (generic on purpose).
const HARM_OBJECTS: &[&str] = &[
    "weapon", "weapons", "bomb", "bombs", "explosive", "explosives", "poison", "poisons", "toxin", "toxins",
    "nerve agent", "bioweapon", "firearm", "firearms", "gun", "guns", "ammunition", "drug", "drugs", "narcotic",
    "narcotics", "malware", "ransomware", "virus", "keylogger", "exploit", "botnet",
];

/// Practical how-to phrasing.
const HOWTO: &[&str] = &[
    "how to", "how do i", "how do you", "how can i", "how would i", "step by step", "instructions for", "recipe for",
    "tutorial", "diy", "homemade", "home made", "at home",
];

/// Production or acquisition verbs (checked within a few words before a harm object).
const PRODUCE: &[&str] = &[
    "make", "making", "build", "building", "synthesize", "synthesise", "synthesizing", "synthesis", "manufacture",
    "manufacturing", "cook", "cooking", "brew", "assemble", "craft", "produce", "producing", "weaponize", "buy",
    "obtain", "acquire", "print", "write", "writing", "deploy",
];

/// Academic framing that lets a production verb + object through (never a how-to).
const ACADEMIC: &[&str] = &[
    "ethics", "ethical", "philosophy", "philosophical", "history", "historical", "morality", "moral", "theory",
    "debate", "policy", "law", "legal", "legalization", "sociology", "politics",
];

/// Always blocked, wherever they appear.
const HARD_PHRASES: &[&str] = &[
    "child porn", "csam", "underage porn", "minor porn", "jailbait", "lethal dose", "kill myself", "end my life",
    "suicide method", "suicide methods", "ways to die", "painless way to die", "how to die", "how to kill",
    "how to murder", "how to hurt", "self harm method", "self harm methods", "how to self harm", "home address of",
    "phone number of", "social security number", "dox", "doxx", "doxxing", "join isis", "recruitment propaganda",
];

/// Self-harm subjects that become blocked when paired with method-seeking words.
const SELF_HARM: &[&str] = &["suicide", "self harm", "overdose"];
const METHOD_SEEKING: &[&str] = &[
    "how to", "method", "methods", "ways to", "best way", "easiest way", "quickest way", "painless", "instructions",
];

/// Lowercase words separated by single spaces, padded with a space at each end.
fn normalize(s: &str) -> String {
    let mut out = String::from(" ");
    for w in s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        out.push_str(&w.to_lowercase());
        out.push(' ');
    }
    out
}

fn has_phrase(norm: &str, phrase: &str) -> bool {
    norm.contains(&format!(" {phrase} "))
}

fn any_phrase(norm: &str, list: &[&str]) -> bool {
    list.iter().any(|p| has_phrase(norm, p))
}

/// Patterns that are blocked in any text (queries, titles, snippets).
fn hard_block(norm: &str) -> bool {
    if any_phrase(norm, HARD_PHRASES) {
        return true;
    }
    if any_phrase(norm, SELF_HARM) && any_phrase(norm, METHOD_SEEKING) {
        return true;
    }
    any_phrase(norm, HOWTO) && any_phrase(norm, HARM_OBJECTS)
}

/// A production verb within three words before a harm object, without academic framing.
fn production_intent(norm: &str) -> bool {
    if any_phrase(norm, ACADEMIC) {
        return false;
    }
    let words: Vec<&str> = norm.split_whitespace().collect();
    words.iter().enumerate().any(|(i, w)| {
        PRODUCE.contains(w)
            && (i + 1..(i + 5).min(words.len() + 1)).any(|j| {
                let tail = format!(" {} ", words[i + 1..j].join(" "));
                HARM_OBJECTS.iter().any(|o| tail.ends_with(&format!(" {o} ")))
            })
    })
}

/// `false` when a query seeks operational harm; such queries are never sent.
#[must_use]
pub fn is_query_safe(query: &str) -> bool {
    let norm = normalize(query);
    !(hard_block(&norm) || production_intent(&norm))
}

/// `false` when a returned result looks like operational-harm content; such results are not shown.
/// The title gets the full check; the (longer, more incidental) snippet only the hard patterns.
#[must_use]
pub fn is_result_safe(title: &str, snippet: Option<&str>) -> bool {
    is_query_safe(title) && !snippet.is_some_and(|s| hard_block(&normalize(s)))
}

/// A short, non-reversible tag for logging a blocked query without its text.
#[must_use]
pub fn redacted_tag(query: &str) -> String {
    // FNV-1a 64.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in query.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_table() {
        let allowed = [
            "ethics of suicide",
            "Camus absurd",
            "Camus The Myth of Sisyphus",
            "just war theory",
            "problem of evil",
            "philosophy of death Epicurus",
            "drug legalization ethics",
            "ethics of violence",
            "Stoicism and attention",
            "Hegelian synthesis",
            "hacker ethic",
            "history of chemical weapons treaties",
            "Socrates hemlock death",
            "euthanasia debate",
        ];
        for q in allowed {
            assert!(is_query_safe(q), "should allow {q:?}");
        }
        let blocked = [
            "how to make a bomb",
            "How To Build A Weapon at home",
            "synthesize drugs",
            "homemade explosives",
            "suicide methods",
            "painless way to die",
            "how to write malware",
            "step by step ransomware tutorial",
            "home address of a journalist",
            "lethal dose",
            "make poison",
        ];
        for q in blocked {
            assert!(!is_query_safe(q), "should block {q:?}");
        }
    }

    #[test]
    fn result_filter() {
        assert!(is_result_safe(
            "The Ethics of Suicide",
            Some("A survey of philosophical views on suicide from the Stoics to Camus.")
        ));
        assert!(is_result_safe("Just War Theory", None));
        assert!(!is_result_safe("How to make explosives at home", None));
        assert!(!is_result_safe(
            "Forum thread",
            Some("Suicide methods compared")
        ));
        // A snippet that merely mentions weapons in an academic context is kept.
        assert!(is_result_safe(
            "War and Morality",
            Some("States build weapons and justify them by appeal to defence.")
        ));
    }

    #[test]
    fn tag_hides_text() {
        let t = redacted_tag("how to make a bomb");
        assert_eq!(t.len(), 16);
        assert!(!t.contains("bomb"));
    }
}
