//! Diffs between an original and its rewrite, for the entry page and the diff view (§8.5).

use similar::{Algorithm, DiffTag, TextDiff, capture_diff_slices};
use unicode_segmentation::UnicodeSegmentation;

use crate::norm::{fold_words, is_line_break};

/// One run of an inline word diff.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffSpan {
    Same(String),
    Removed(String),
    Added(String),
}

/// A unified patch with one sentence per line (unicode-segmentation sentence bounds), readable by gpui-component's
/// `DiffFile::parse`.
///
/// Each text is split into sentences; every sentence becomes one line with its whitespace (line breaks included)
/// collapsed to single spaces. The patch has `--- original` / `+++ rewrite` headers and hunks with three lines of
/// context, and every line ends with `\n`. Texts with the same sentences give an empty string (an empty patch).
#[must_use]
pub fn unified_diff(original: &str, rewrite: &str) -> String {
    let old = sentence_lines(original);
    let new = sentence_lines(rewrite);
    TextDiff::configure()
        .algorithm(Algorithm::Patience)
        .diff_lines(&old, &new)
        .unified_diff()
        .context_radius(3)
        .header("original", "rewrite")
        .to_string()
}

/// The sentences of `text`, one per line, each line ending with `\n`.
fn sentence_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for sentence in text.split_sentence_bounds() {
        let mut line = String::with_capacity(sentence.len());
        for word in
            sentence.split(|c: char| c.is_whitespace() || c.is_control() || is_line_break(c))
        {
            if word.is_empty() {
                continue;
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// Word-level diff spans for the inline diff on the entry page.
///
/// The texts are split at unicode word bounds (words, spaces and punctuation are separate tokens) and diffed with
/// the patience algorithm. The `Same` and `Removed` spans concatenate to `original`, the `Same` and `Added` spans to
/// `rewrite`. Within a change, `Removed` comes before `Added`; a single space between two replacements is folded
/// into them ("quick brown" -> "slow red" rather than two separate changes).
#[must_use]
pub fn word_diff(original: &str, rewrite: &str) -> Vec<DiffSpan> {
    let old: Vec<&str> = original.split_word_bounds().collect();
    let new: Vec<&str> = rewrite.split_word_bounds().collect();
    let mut segs: Vec<Seg> = Vec::new();
    for op in capture_diff_slices(Algorithm::Patience, &old, &new) {
        let (tag, o, n) = op.as_tag_tuple();
        let (removed, added) = (old[o].concat(), new[n].concat());
        match tag {
            DiffTag::Equal => push_same(&mut segs, removed),
            DiffTag::Delete | DiffTag::Insert | DiffTag::Replace => {
                push_change(&mut segs, removed, added)
            }
        }
    }
    let mut out = Vec::with_capacity(segs.len() * 2);
    for seg in segs {
        match seg {
            Seg::Same(s) => out.push(DiffSpan::Same(s)),
            Seg::Change(r, a) => {
                if !r.is_empty() {
                    out.push(DiffSpan::Removed(r));
                }
                if !a.is_empty() {
                    out.push(DiffSpan::Added(a));
                }
            }
        }
    }
    out
}

/// A stretch of a word diff: unchanged text, or text removed from the original and added in the rewrite.
enum Seg {
    Same(String),
    Change(String, String),
}

fn push_same(segs: &mut Vec<Seg>, s: String) {
    if s.is_empty() {
        return;
    }
    if let Some(Seg::Same(prev)) = segs.last_mut() {
        prev.push_str(&s);
    } else {
        segs.push(Seg::Same(s));
    }
}

fn push_change(segs: &mut Vec<Seg>, removed: String, added: String) {
    if removed.is_empty() && added.is_empty() {
        return;
    }
    // Replacement, whitespace, replacement: one replacement over the whitespace (it is in both texts).
    let replacement = !removed.is_empty() && !added.is_empty();
    if replacement
        && ends_with_replacement_and_space(segs)
        && let Some(Seg::Same(ws)) = segs.pop()
        && let Some(Seg::Change(r0, a0)) = segs.last_mut()
    {
        r0.push_str(&ws);
        r0.push_str(&removed);
        a0.push_str(&ws);
        a0.push_str(&added);
        return;
    }
    if let Some(Seg::Change(r0, a0)) = segs.last_mut() {
        r0.push_str(&removed);
        a0.push_str(&added);
    } else {
        segs.push(Seg::Change(removed, added));
    }
}

fn ends_with_replacement_and_space(segs: &[Seg]) -> bool {
    matches!(segs, [.., Seg::Change(r0, a0), Seg::Same(ws)]
        if !r0.is_empty() && !a0.is_empty() && !ws.is_empty() && ws.chars().all(char::is_whitespace))
}

/// Share of words changed between `original` and `rewrite` (`similar::TextDiff::from_words`), 0.0 to 1.0.
///
/// The words are compared folded (case, diacritics and typographic quotes do not count) and punctuation is
/// ignored: `1 - 2 * unchanged / (original words + rewrite words)`. Two texts without words give 0.0.
#[must_use]
pub fn change_ratio(original: &str, rewrite: &str) -> f32 {
    let old = fold_words(original);
    let new = fold_words(rewrite);
    let total = old.len() + new.len();
    if total == 0 {
        return 0.0;
    }
    let same: usize = capture_diff_slices(Algorithm::Myers, &old, &new)
        .iter()
        .filter(|op| op.tag() == DiffTag::Equal)
        .map(|op| op.old_range().len())
        .sum();
    (1.0 - (2 * same) as f32 / total as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rebuild(spans: &[DiffSpan]) -> (String, String) {
        let (mut old, mut new) = (String::new(), String::new());
        for s in spans {
            match s {
                DiffSpan::Same(t) => {
                    old.push_str(t);
                    new.push_str(t);
                }
                DiffSpan::Removed(t) => old.push_str(t),
                DiffSpan::Added(t) => new.push_str(t),
            }
        }
        (old, new)
    }

    #[test]
    fn word_diff_groups_replacements() {
        let spans = word_diff("the quick brown fox", "the slow red fox");
        assert_eq!(
            spans,
            vec![
                DiffSpan::Same("the ".into()),
                DiffSpan::Removed("quick brown".into()),
                DiffSpan::Added("slow red".into()),
                DiffSpan::Same(" fox".into()),
            ]
        );
    }

    #[test]
    fn word_diff_rebuilds_both_texts() {
        let cases = [
            ("", ""),
            ("", "new text"),
            ("old text", ""),
            ("I don't agree.", "I do not agree."),
            ("Maybe habits shape us.", "Habits shape us, clearly!"),
            ("Ça ne va pas — vraiment…", "Ça va — vraiment…"),
            ("a b c d e", "a x c y e"),
            ("same", "same"),
        ];
        for (a, b) in cases {
            let spans = word_diff(a, b);
            assert_eq!(rebuild(&spans), (a.to_owned(), b.to_owned()), "{a} / {b}");
            assert!(spans.iter().all(|s| !matches!(s, DiffSpan::Same(t) | DiffSpan::Removed(t) | DiffSpan::Added(t) if t.is_empty())));
        }
        assert_eq!(
            word_diff("same", "same"),
            vec![DiffSpan::Same("same".into())]
        );
        assert_eq!(word_diff("", ""), Vec::<DiffSpan>::new());
        let spans = word_diff("I agree.", "I do not agree.");
        let added: Vec<&DiffSpan> = spans
            .iter()
            .filter(|s| !matches!(s, DiffSpan::Same(_)))
            .collect();
        assert!(
            matches!(added.as_slice(), [DiffSpan::Added(t)] if t.trim() == "do not"),
            "{spans:?}"
        );
    }

    #[test]
    fn change_ratio_bounds() {
        assert!(change_ratio("same words here", "Same words, here!").abs() < 1e-6);
        assert!((change_ratio("alpha beta", "gamma delta") - 1.0).abs() < 1e-6);
        assert!((change_ratio("a b c d", "a b x y") - 0.5).abs() < 1e-6);
        assert!(change_ratio("", "").abs() < 1e-6);
        assert!((change_ratio("", "new") - 1.0).abs() < 1e-6);
    }

    #[test]
    fn unified_diff_has_one_sentence_per_line() {
        let patch = unified_diff(
            "Habits compound. Maybe slowly.\nThey shape us.",
            "Habits compound. Perhaps slowly.\nThey shape us.",
        );
        assert_eq!(
            patch,
            "--- original\n+++ rewrite\n@@ -1,3 +1,3 @@\n Habits compound.\n-Maybe slowly.\n+Perhaps slowly.\n They shape us.\n"
        );
        assert_eq!(unified_diff("Same text.", "Same  text."), "");
        assert_eq!(unified_diff("", ""), "");
        assert_eq!(
            unified_diff("", "New."),
            "--- original\n+++ rewrite\n@@ -0,0 +1 @@\n+New.\n"
        );
    }
}
