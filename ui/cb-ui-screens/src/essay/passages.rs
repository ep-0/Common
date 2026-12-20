//! An essay as a reader takes it: plain text, part by part, with the way back from a place in it to the editor.

use std::ops::Range;

use cb_richtext::{Block, BlockId, BlockKind, Document, Position, Selection};

/// As many questions as there may be about an essay: with more parts than that, the shortest are read together.
const MOST_PARTS: usize = 8;
/// A part longer than this is read in pieces.
const LONG: usize = 900;
/// Fewer words than this hold no argument.
const FEW: usize = 25;

/// The words of some blocks, with the place of each block among them.
pub(super) struct Words {
    pub text: String,
    places: Vec<(BlockId, Range<usize>)>,
}

impl Words {
    fn of<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Words {
        let (mut text, mut places) = (String::new(), Vec::new());
        for b in blocks.into_iter().filter(|b| is_read(b)) {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            if b.quote_depth() > 0 {
                text.push_str("> ");
            }
            let start = text.len();
            // A footnote or a picture in the line: as many spaces as it has bytes, so that every place stays the same.
            text.push_str(&b.text().replace(cb_richtext::inline::ATOM_CHAR, "   "));
            places.push((b.id, start..text.len()));
        }
        Words { text, places }
    }

    pub fn of_all(doc: &Document) -> Words {
        Words::of(&doc.blocks)
    }

    pub fn has(&self, block: BlockId) -> bool {
        self.places.iter().any(|(id, _)| *id == block)
    }

    /// The block that is at a place in the text, or the next one.
    pub fn block_at(&self, place: usize) -> Option<BlockId> {
        self.places.iter().find(|(_, r)| place < r.end).map(|(id, _)| *id)
    }

    /// Where `quote` is, the one nearest to the block it was read in.
    pub fn find(&self, quote: &str, near: BlockId) -> Option<Selection> {
        let home = self.places.iter().find(|(id, _)| *id == near).map(|(_, r)| r.clone()).unwrap_or_default();
        let (start, _) = self
            .text
            .match_indices(quote)
            .filter(|(_, m)| !m.is_empty())
            .min_by_key(|(at, _)| (!home.contains(at), at.abs_diff(home.start)))?;
        let end = start + quote.len();
        let (first, f) = self.places.iter().find(|(_, r)| start < r.end)?;
        let (last, l) = self.places.iter().rev().find(|(_, r)| r.start < end)?;
        Some(Selection {
            anchor: Position { block: *first, offset: start.max(f.start) - f.start },
            head: Position { block: *last, offset: end.min(l.end) - l.start },
        })
    }

    /// The whole paragraphs a selection goes through.
    pub fn paragraphs(&self, s: &Selection) -> String {
        let at = |b: BlockId| self.places.iter().position(|(id, _)| *id == b);
        let (Some(first), Some(last)) = (at(s.anchor.block), at(s.head.block)) else { return String::new() };
        let parts = self.places.get(first..=last).unwrap_or_default();
        let texts: Vec<&str> = parts.iter().map(|(_, r)| self.text[r.clone()].trim()).collect();
        texts.join("\n\n")
    }
}

/// Code, footnotes and what the editor only carries along are no part of the argument.
fn is_read(b: &Block) -> bool {
    b.kind.is_textual() && !b.kind.is_note() && !b.text().trim().is_empty()
}

/// A part of the essay that is read at a time.
pub(super) struct Part {
    /// What its heading says. The text before the first heading has none.
    pub name: Option<String>,
    blocks: Vec<usize>,
    words: usize,
    /// The heading it belongs to, counted from the start: a long section has more than one part.
    section: usize,
}

impl Part {
    pub fn words(&self, doc: &Document) -> Words {
        Words::of(self.blocks.iter().filter_map(|ix| doc.blocks.get(*ix)))
    }
}

/// The section `block` is in. None if there is too little in it to question.
pub(super) fn section(doc: &Document, block: BlockId) -> Vec<Part> {
    let mut parts = split(doc);
    let here = doc.index_of(block);
    let section = parts.iter().find(|p| here.is_some_and(|ix| p.blocks.contains(&ix))).map(|p| p.section);
    parts.retain(|p| Some(p.section) == section);
    if parts.iter().map(|p| p.words).sum::<usize>() < FEW { Vec::new() } else { parts }
}

/// The whole essay. A part with hardly a word in it is read with the next one.
pub(super) fn sections(doc: &Document) -> Vec<Part> {
    let mut parts = split(doc);
    while parts.len() > 1
        && let Some(ix) = parts.iter().position(|p| p.words < FEW)
    {
        let ix = ix.min(parts.len() - 2);
        join(&mut parts, ix);
    }
    while parts.len() > MOST_PARTS {
        let pairs = parts.windows(2).map(|p| p[0].words + p[1].words).enumerate();
        match pairs.min_by_key(|(_, words)| *words) {
            Some((ix, words)) if words <= LONG => join(&mut parts, ix),
            _ => break,
        }
    }
    parts.retain(|p| p.words >= FEW);
    parts
}

/// Reads the part at `ix` together with the next, under the name of the longer one.
fn join(parts: &mut Vec<Part>, ix: usize) {
    let next = parts.remove(ix + 1);
    let part = &mut parts[ix];
    if next.words > part.words {
        part.name = next.name;
    }
    part.words += next.words;
    part.blocks.extend(next.blocks);
}

/// The essay at its headings, without the list of what was read for it.
fn split(doc: &Document) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let (mut section, mut sources) = (0, false);
    for (ix, b) in doc.blocks.iter().enumerate().filter(|(_, b)| is_read(b)) {
        let heading = matches!(b.kind, BlockKind::Title | BlockKind::Heading(_));
        if heading {
            section += 1;
            let name = b.text().trim().to_lowercase();
            sources = ["bibliography", "references", "works cited", "sources"].contains(&name.as_str());
        }
        if sources {
            continue;
        }
        // The heading is read with its section, but it argues nothing.
        let words = if heading { 0 } else { b.text().split_whitespace().count() };
        match parts.last_mut() {
            Some(p) if p.section == section && (p.words == 0 || p.words + words <= LONG) => {
                p.blocks.push(ix);
                p.words += words;
            }
            last => {
                let name = match last {
                    _ if heading => Some(b.text().replace(cb_richtext::inline::ATOM_CHAR, "").trim().to_string()),
                    Some(p) if p.section == section => p.name.clone(),
                    _ => None,
                };
                parts.push(Part { name, blocks: vec![ix], words, section });
            }
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(md: &str) -> Document {
        cb_richtext::Editor::from_markdown(md).doc
    }

    fn names(parts: &[Part]) -> Vec<&str> {
        parts.iter().map(|p| p.name.as_deref().unwrap_or("-")).collect()
    }

    #[test]
    fn a_place_in_the_text_leads_back_to_the_editor() {
        let d = doc("# Holes\n\nA hole is *no* thing.[^1] It is an absence.\n\n> It is an absence.\n\n[^1]: Casati.\n");
        let all = Words::of_all(&d);
        assert!(!all.text.contains("Casati") && all.text.contains("\n\n> It is"), "{}", all.text);
        let quoted = d.blocks.iter().find(|b| b.quote_depth() > 0).expect("the quotation");
        for near in [d.blocks[1].id, quoted.id] {
            let at = all.find("It is an absence.", near).expect("the quote");
            assert_eq!((at.anchor.block, at.head.block), (near, near), "the one that was meant");
            let text = d.block(near).expect("the block").text();
            assert_eq!(&text[at.anchor.offset..at.head.offset], "It is an absence.");
        }
        assert!(all.find("It is a presence.", quoted.id).is_none());
        let over = all.find("absence.\n\n> It is", quoted.id).expect("over two paragraphs");
        assert_eq!((over.anchor.block, over.head.block), (d.blocks[1].id, quoted.id));
        assert_eq!(all.paragraphs(&over).matches("It is an absence.").count(), 2);
    }

    #[test]
    fn an_essay_is_read_at_its_headings() {
        let some = "Every claim in this sentence stands for a longer argument about holes. ".repeat(4);
        let md = format!("{some}\n\n## One\n\n{some}\n\n## Two\n\nShort.\n\n## Three\n\n{some}\n\n## Bibliography\n\n{some}");
        let d = doc(&md);
        let parts = sections(&d);
        assert_eq!(names(&parts), ["-", "One", "Three"], "too little is read with the next, sources are not");
        let word = |t: &str| d.blocks.iter().find(|b| b.text().starts_with(t)).expect("a block").id;
        assert!(section(&d, word("Short")).is_empty());
        assert_eq!(names(&section(&d, word("One"))), ["One"]);

        let long = format!("## Long\n\n{}", format!("{some}\n\n").repeat(30));
        let d = doc(&long);
        let parts = section(&d, d.blocks[0].id);
        assert!(parts.len() > 1 && names(&parts).iter().all(|n| *n == "Long"), "{:?}", names(&parts));
        assert_eq!(parts.iter().map(|p| p.blocks.len()).sum::<usize>(), d.blocks.len(), "nothing is left out");

        let many = (0..20).map(|n| format!("## Part {n}\n\n{some}\n\n")).collect::<String>();
        assert_eq!(sections(&doc(&many)).len(), MOST_PARTS);
    }
}
