//! Footnotes: a mark in the text (the atom `[^1]`) and its note, a block of its own (`[^1]: ...`) that shows at the end.
//! What a mark shows is the place of its note in the order of the text, never its label.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::{Block, BlockKind, Document, Inline};

/// The label of a footnote mark, from the Markdown of its atom.
pub fn mark_label(atom: &str) -> Option<&str> {
    atom.strip_prefix("[^")?.strip_suffix(']').filter(|l| !l.is_empty())
}

/// A label as Markdown compares it: without regard to case and the width of spaces.
pub fn note_key(label: &str) -> String {
    super::markdown::norm_label(label)
}

/// A label without the number that tells it from others like it (`cb_text::cite::label_keys` says what labels mean).
fn label_base(label: &str) -> &str {
    match label.rsplit_once('.') {
        Some((base, n)) if !base.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => label,
    }
}

/// What a label says about its note: the works it cites, if it is no bare number.
fn label_works(label: &str) -> impl Iterator<Item = &str> {
    label_base(label).split('+').filter(|w| !w.is_empty() && !w.bytes().all(|b| b.is_ascii_digit()))
}

/// The label of a note that cites what `a` and `b` cite.
pub(crate) fn join_labels(a: &str, b: &str) -> String {
    let mut works: Vec<&str> = Vec::new();
    for w in label_works(a).chain(label_works(b)) {
        if !works.contains(&w) {
            works.push(w);
        }
    }
    works.join("+")
}

/// A label like `wanted` whose key is not in `used`, which it joins: the smallest free number in place of a number.
pub(crate) fn free_label(used: &mut HashSet<String>, wanted: &str) -> String {
    let base = join_labels(wanted, "");
    let labels = |n: u32| match (base.is_empty(), n) {
        (true, n) => n.to_string(),
        (false, 1) => base.clone(),
        (false, n) => format!("{base}.{n}"),
    };
    let label = (1..).map(labels).find(|l| !used.contains(&note_key(l))).unwrap_or_default();
    used.insert(note_key(&label));
    label
}

/// The footnote marks in `inline`: where each stands and the key of its note.
pub fn marks_in(inline: &Inline) -> impl Iterator<Item = (Range<usize>, String)> + '_ {
    inline.spans().filter_map(|(r, s)| Some((r, note_key(mark_label(s.atom.as_deref()?)?))))
}

impl Block {
    /// The footnote this block is the text of. One of several paragraphs is kept as it was written.
    pub fn note_label(&self) -> Option<&str> {
        match &self.kind {
            BlockKind::Note(label) => Some(label),
            BlockKind::Raw if self.path.is_empty() => {
                let rest = self.inline.text.strip_prefix("[^")?;
                Some(&rest[..rest.find("]:")?])
            }
            _ => None,
        }
    }
}

impl Document {
    /// The number every footnote shows, by its key: 1 for the first one the text comes to.
    pub fn note_numbers(&self) -> HashMap<String, usize> {
        let mut numbers = HashMap::new();
        for (_, key) in self.blocks.iter().flat_map(|b| marks_in(&b.inline)) {
            let next = numbers.len() + 1;
            numbers.entry(key).or_insert(next);
        }
        numbers
    }

    /// Where the notes at the end begin: the number of blocks of the text itself.
    pub fn notes_start(&self) -> usize {
        self.blocks.len() - self.blocks.iter().rev().take_while(|b| b.kind.is_note()).count()
    }
}
