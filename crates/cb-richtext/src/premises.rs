//! Numbered premises: paragraphs with a number of their own (`(@label) All men are mortal.`, as Pandoc writes numbered
//! examples) and references to them in the text (the atom `(@label)`). What either shows is the place of the premise in
//! the order of the text, never its label, so the numbers stay right whatever is added or moved.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher as _, Hasher as _};
use std::ops::Range;

use super::{Block, BlockKind, Document, Inline};

/// What the app's own labels begin with, and how many letters follow. They are drawn by lot, so that a sentence pasted
/// into another essay never refers to a premise of that one.
const OWN: &str = "p-";
const LETTERS: usize = 5;

fn is_label(label: &str) -> bool {
    let first = label.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    first && label.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

/// A label the app made. A reference with one stays a reference when its premise is gone.
pub(crate) fn is_own(label: &str) -> bool {
    let rest = label.strip_prefix(OWN).unwrap_or_default();
    rest.len() == LETTERS && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// A label that is not in `used`, which it joins.
pub(crate) fn fresh_label(used: &mut HashSet<String>) -> String {
    loop {
        let mut lot = std::hash::RandomState::new().build_hasher().finish();
        let letters = std::iter::repeat_with(|| {
            let letter = char::from_digit((lot % 36) as u32, 36).unwrap_or('0');
            lot /= 36;
            letter
        });
        let label = format!("{OWN}{}", letters.take(LETTERS).collect::<String>());
        if used.insert(label.clone()) {
            return label;
        }
    }
}

/// The label of a reference, from the Markdown of its atom.
pub fn reference_label(atom: &str) -> Option<&str> {
    atom.strip_prefix("(@")?.strip_suffix(')').filter(|l| is_label(l))
}

/// The Markdown of a reference.
pub(crate) fn reference(label: &str) -> String {
    format!("(@{label})")
}

/// The label `text` begins with, as a premise and a reference do.
pub(crate) fn first_label(text: &str) -> Option<&str> {
    reference_label(&text[..=text.find(')')?])
}

/// The label a paragraph begins with, if it is written as a premise.
pub(crate) fn opening(text: &str) -> Option<&str> {
    let label = first_label(text)?;
    let after = &text[reference(label).len()..];
    (after.is_empty() || after.starts_with(' ')).then_some(label)
}

/// Every `(@label)` in `text`.
pub(crate) fn written_in(text: &str) -> Vec<Range<usize>> {
    let starts = text.match_indices("(@").map(|(at, _)| at);
    starts
        .filter_map(|at| {
            let end = at + text[at..].find(')')? + 1;
            reference_label(&text[at..end]).map(|_| at..end)
        })
        .collect()
}

/// The references in `inline`: where each stands and the label of its premise.
pub fn references_in(inline: &Inline) -> impl Iterator<Item = (Range<usize>, &str)> + '_ {
    inline.spans().filter_map(|(r, s)| Some((r, reference_label(s.atom.as_deref()?)?)))
}

impl BlockKind {
    pub fn is_premise(&self) -> bool {
        matches!(self, BlockKind::Premise(_))
    }
}

impl Block {
    pub fn premise_label(&self) -> Option<&str> {
        match &self.kind {
            BlockKind::Premise(label) => Some(label),
            _ => None,
        }
    }
}

impl Document {
    /// The number every premise shows, by its label.
    pub fn premise_numbers(&self) -> HashMap<String, usize> {
        let mut numbers = HashMap::new();
        for (ix, label) in self.blocks.iter().filter_map(Block::premise_label).enumerate() {
            numbers.entry(label.to_owned()).or_insert(ix + 1);
        }
        numbers
    }

    /// `inline` as plain words, with the numbers its references show.
    pub fn with_numbers(&self, inline: &Inline) -> String {
        if references_in(inline).next().is_none() {
            return inline.text.clone();
        }
        let numbers = self.premise_numbers();
        let mut out = String::new();
        for (r, s) in inline.spans() {
            match s.atom.as_deref().and_then(reference_label) {
                Some(label) => out.push_str(&numbers.get(label).map_or("(?)".to_owned(), |n| format!("({n})"))),
                None => out.push_str(&inline.text[r]),
            }
        }
        out
    }
}
