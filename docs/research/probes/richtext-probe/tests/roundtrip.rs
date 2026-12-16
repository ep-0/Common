//! Property tests for the Markdown codec.
//!
//! P1 (content round trip): for any model document D built from supported constructs,
//!     parse(serialize(D)) has the same blocks as D under `Block::same_content`.
//! P2 (canonical fixpoint): if S = serialize(D), then rewriting every block of parse(S)
//!     canonically gives S again (the canonical writer is deterministic and stable).
//! P3 (clean bytes): parse(S) re-serialized without edits is byte-identical to S.

use std::sync::Arc;

use proptest::prelude::*;
use richtext_probe::doc::{
    Block, BlockKind, Container, Document, Inline, Link, LinkKind, ListItem, ListKind, Marks, Style, markdown,
};

fn text_strategy(allow_newline: bool) -> impl Strategy<Value = String> {
    let alphabet: Vec<char> = if allow_newline {
        "ab Z9*_`[]<>#&\\~!-+.()|=é\n".chars().collect()
    } else {
        "ab Z9*_`[]<>#&\\~!-+.()|=é".chars().collect()
    };
    proptest::collection::vec(proptest::sample::select(alphabet), 1..10).prop_map(|v| v.into_iter().collect())
}

fn link_strategy() -> impl Strategy<Value = Option<Arc<Link>>> {
    prop_oneof![
        4 => Just(None),
        1 => (proptest::sample::select(vec!["https://ex.com/x", "u(1)", "a b", "x_y*z"]), proptest::sample::select(vec!["", "T \"q\""]))
            .prop_map(|(u, t)| Some(Arc::new(Link { url: u.to_string(), title: t.to_string(), kind: LinkKind::Inline }))),
    ]
}

fn inline_strategy(allow_newline: bool) -> impl Strategy<Value = Inline> {
    proptest::collection::vec((text_strategy(allow_newline), 0u8..32, link_strategy()), 1..5).prop_map(|segs| {
        let mut inl = Inline::default();
        for (t, m, link) in segs {
            inl.push(&t, Style { marks: Marks(m), link, atom: None });
        }
        inl
    })
}

#[derive(Clone, Debug)]
enum Gen {
    Para(Inline),
    Title(Inline),
    Heading(u8, Inline),
    Quote(Inline),
    Bullet(Inline),
    Ordered(Inline),
    Task(bool, Inline),
    Nested(Inline),
    Code(String, String),
    Rule,
}

fn gen_strategy() -> impl Strategy<Value = Gen> {
    let plain = || text_strategy(false).prop_map(|t| Inline::plain(t.trim()).clone());
    prop_oneof![
        3 => inline_strategy(true).prop_map(Gen::Para),
        1 => plain().prop_map(Gen::Title),
        2 => (1u8..=3, plain()).prop_map(|(n, i)| Gen::Heading(n, i)),
        2 => inline_strategy(true).prop_map(Gen::Quote),
        2 => inline_strategy(false).prop_map(Gen::Bullet),
        1 => inline_strategy(false).prop_map(Gen::Ordered),
        1 => (any::<bool>(), inline_strategy(false)).prop_map(|(c, i)| Gen::Task(c, i)),
        1 => inline_strategy(false).prop_map(Gen::Nested),
        1 => (proptest::sample::select(vec!["", "rust"]), proptest::collection::vec(proptest::sample::select("ab {}<>*\n`".chars().collect::<Vec<_>>()), 0..20))
            .prop_map(|(i, t)| Gen::Code(i.to_string(), t.into_iter().collect::<String>().replace("```", "``"))),
        1 => Just(Gen::Rule),
    ]
}

fn item(kind: ListKind, checked: Option<bool>) -> Container {
    Container::Item(ListItem::new(kind, checked))
}

/// Builds a model document; only structures the editor can create (a nested item follows a
/// top-level bullet item; non-empty text in textual blocks).
fn build(gens: &[Gen]) -> Document {
    let mut d = Document::default();
    d.blocks.clear();
    let mut prev_bullet: Option<ListItem> = None;
    for g in gens {
        let bullet = || item(ListKind::Bullet(b'-'), None);
        let (kind, path, inline) = match g.clone() {
            Gen::Para(i) => (BlockKind::Paragraph, vec![], i),
            // The Title is the first block or not at all (I5); elsewhere the editor makes it Heading 1.
            Gen::Title(i) if d.blocks.is_empty() => (BlockKind::Title, vec![], i),
            Gen::Title(i) => (BlockKind::Heading(1), vec![], i),
            Gen::Heading(n, i) => (BlockKind::Heading(n), vec![], i),
            Gen::Quote(i) => (BlockKind::Paragraph, vec![Container::quote()], i),
            Gen::Bullet(i) => (BlockKind::Paragraph, vec![bullet()], i),
            Gen::Ordered(i) => (BlockKind::Paragraph, vec![item(ListKind::Ordered(b'.'), None)], i),
            Gen::Task(c, i) => (BlockKind::Paragraph, vec![item(ListKind::Bullet(b'-'), Some(c))], i),
            Gen::Nested(i) if prev_bullet.is_some() => {
                // The nested item continues the previous top-level bullet item (same identity).
                let parent = Container::Item(prev_bullet.as_ref().unwrap().continuation());
                (BlockKind::Paragraph, vec![parent, bullet()], i)
            }
            Gen::Nested(i) => (BlockKind::Paragraph, vec![bullet()], i),
            Gen::Code(info, t) => (BlockKind::Code { info }, vec![], Inline::plain(&t)),
            Gen::Rule => (BlockKind::Rule, vec![], Inline::default()),
        };
        if kind.is_textual() && inline.canonical().is_empty() {
            prev_bullet = None;
            continue;
        }
        let b = d.new_block(kind, path, inline);
        prev_bullet = match b.path.as_slice() {
            [Container::Item(it @ ListItem { kind: ListKind::Bullet(_), checked: None, .. })] => Some(it.clone()),
            _ => None,
        };
        d.blocks.push(b);
    }
    if d.blocks.is_empty() {
        let b = d.new_block(BlockKind::Paragraph, vec![], Inline::plain("x"));
        d.blocks.push(b);
    }
    d
}

fn dirty_all(mut d: Document) -> Document {
    for b in &mut d.blocks {
        b.dirty = true;
    }
    d
}

fn describe(blocks: &[Block]) -> String {
    blocks.iter().map(|b| format!("{:?} {:?} {:?}\n", b.kind, b.path, b.inline.canonical())).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(512), .. ProptestConfig::default() })]

    #[test]
    fn inline_round_trip(inl in inline_strategy(true)) {
        // The allocation-free emptiness test the save path uses agrees with the canonical form.
        prop_assert_eq!(inl.is_blank(), inl.canonical().is_empty());
        let d = build(&[Gen::Para(inl)]);
        let s = markdown::serialize(&d);
        let back = markdown::parse(&s);
        prop_assert_eq!(back.blocks.len(), d.blocks.len(), "markdown: {:?}", s);
        prop_assert!(back.blocks[0].same_content(&d.blocks[0]),
            "markdown: {:?}\nwant: {:?}\ngot:  {:?}", s, d.blocks[0].inline.canonical(), back.blocks[0].inline.canonical());
    }

    #[test]
    fn block_sequence_round_trip(gens in proptest::collection::vec(gen_strategy(), 1..8)) {
        let mut d = build(&gens);
        // The editor normalizes after every structural step (§3.1); do the same here.
        let n = d.blocks.len();
        for (i, b) in d.normalize(0..n) {
            d.blocks[i] = b;
        }
        d.debug_check();
        let s = markdown::serialize(&d);
        let back = markdown::parse(&s);
        let ok = back.blocks.len() == d.blocks.len() && back.blocks.iter().zip(&d.blocks).all(|(a, b)| a.same_content(b));
        prop_assert!(ok, "markdown:\n{}\nwant:\n{}got:\n{}", s, describe(&d.blocks), describe(&back.blocks));
        // G3 with container structure: the skeleton (ids renamed, tightness, task state) matches.
        let verified = markdown::verify(&d, &s);
        prop_assert!(verified.is_ok(), "markdown:\n{}\n{}", s, verified.unwrap_err());
        // P3: untouched reparse is byte-identical.
        prop_assert_eq!(markdown::serialize(&back), s.clone());
        // P2: canonical writer is a fixpoint.
        let again = markdown::serialize(&dirty_all(markdown::parse(&s)));
        prop_assert_eq!(again, s);
    }
}
