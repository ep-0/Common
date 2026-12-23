//! Prototype editing operations: block quote, links, task ticks, copy/paste, find.

use std::time::Instant;

use cb_richtext::{Editor, FindOptions, Position, Selection};

fn sel(ed: &mut Editor, b0: usize, o0: usize, b1: usize, o1: usize) {
    let (a, h) = (ed.doc.blocks[b0].id, ed.doc.blocks[b1].id);
    ed.set_selection(Selection { anchor: Position { block: a, offset: o0 }, head: Position { block: h, offset: o1 } });
}

#[test]
fn quote_toggles_on_and_off() {
    let src = "# T\n\nOne.\n\nTwo.\n";
    let mut ed = Editor::from_markdown(src);
    sel(&mut ed, 1, 0, 2, 2);
    ed.toggle_quote(Instant::now());
    assert_eq!(ed.to_markdown(), "# T\n\n> One.\n>\n> Two.\n");
    assert!(ed.in_quote());
    ed.toggle_quote(Instant::now());
    assert_eq!(ed.to_markdown(), src);
    assert!(ed.undo());
    assert!(ed.to_markdown().contains("> One."));
}

#[test]
fn links_set_edit_remove() {
    let mut ed = Editor::from_markdown("Hello world.\n");
    sel(&mut ed, 0, 6, 0, 11);
    ed.set_link(Some("https://example.com"), Instant::now());
    assert_eq!(ed.to_markdown(), "Hello [world](https://example.com).\n");
    // Caret inside the link: edit its target, then remove it.
    sel(&mut ed, 0, 8, 0, 8);
    assert_eq!(ed.link_at_caret().map(|(_, r, _)| r), Some(6..11));
    ed.set_link(Some("https://b.example"), Instant::now());
    assert_eq!(ed.to_markdown(), "Hello [world](https://b.example).\n");
    ed.set_link(None, Instant::now());
    assert_eq!(ed.to_markdown(), "Hello world.\n");
    // Caret outside a link: the address is inserted as linked text.
    sel(&mut ed, 0, 0, 0, 0);
    ed.set_link(Some("https://c.example"), Instant::now());
    assert!(ed.to_markdown().starts_with("[https://c.example](https://c.example)Hello"), "{}", ed.to_markdown());
}

#[test]
fn task_checkbox_toggles() {
    let mut ed = Editor::from_markdown("- [ ] buy ink\n- [x] write\n");
    let id = ed.doc.blocks[0].id;
    assert!(ed.toggle_checked_at(id, Instant::now()));
    assert_eq!(ed.to_markdown(), "- [x] buy ink\n- [x] write\n");
    assert!(ed.undo());
    assert_eq!(ed.to_markdown(), "- [ ] buy ink\n- [x] write\n");
}

#[test]
fn copy_paste_markdown_is_one_undo_step() {
    let src = "# T\n\nSome **bold** text.\n\n- one\n- two\n\nEnd.\n";
    let mut ed = Editor::from_markdown(src);
    sel(&mut ed, 1, 5, 3, 3);
    let md = ed.selection_markdown();
    assert!(md.contains("**bold**") && md.contains("- one"), "{md}");
    // Paste over a selection in the last paragraph.
    sel(&mut ed, 4, 0, 4, 3);
    ed.paste_markdown(&md, Instant::now());
    let out = ed.to_markdown();
    assert!(out.contains("**bold** text."), "{out}");
    assert!(ed.undo());
    assert_eq!(ed.to_markdown(), src);
}

#[test]
fn paste_plain_splits_lines_into_paragraphs() {
    let mut ed = Editor::from_markdown("A.\n");
    sel(&mut ed, 0, 2, 0, 2);
    ed.paste_plain(" one\ntwo *not bold*", Instant::now());
    assert_eq!(ed.doc.blocks.len(), 2);
    assert!(ed.to_markdown().contains("two \\*not bold\\*"), "{}", ed.to_markdown());
    assert!(ed.undo());
    assert_eq!(ed.to_markdown(), "A.\n");
}

#[test]
fn find_is_case_insensitive() {
    let ed = Editor::from_markdown("# The Room\n\nthe room was empty. ROOM.\n");
    let hits = ed.find("room", FindOptions::default());
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[1].1, 4..8);
    assert!(ed.find("", FindOptions::default()).is_empty());
}

/// Notes that begin with headings get an empty line to write in under each, and what is saved is as before until
/// something is written there.
#[test]
fn there_is_room_under_the_headings_of_a_sheet() {
    let sheet = "# Forces\n\nFrom a course\n\n## Pairs\n\n## Part\n\n### In it\n\n## With words\n\nThere are some.\n\n## Last\n";
    let mut doc = cb_richtext::markdown::parse(sheet);
    let before = doc.blocks.len();
    let first = doc.make_room_under_headings().expect("room");
    let empty: Vec<usize> = (0..doc.blocks.len()).filter(|ix| doc.blocks[*ix].inline.is_blank()).collect();
    assert_eq!(empty.len(), 3, "under Pairs, In it and Last, not under Part, which has a heading of its own");
    assert_eq!((doc.blocks.len(), doc.blocks[empty[0]].id), (before + 3, first));
    assert_eq!(Editor::new(doc).to_markdown(), sheet);
    assert_eq!(cb_richtext::markdown::parse("Only words.\n").make_room_under_headings(), None);
}
