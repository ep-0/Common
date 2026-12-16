//! Adversarial review tests (review of unit `docs`). The first five demonstrated findings and were `#[ignore]`d until
//! the fix pass fixed them (three were adjusted there; each says why). The others are robustness checks.

use std::fs;

use cb_docs::cite::BibItem;
use cb_docs::export::{docx, html, markdown_with_bib, print_html};
use cb_docs::{Library, content_hash, encode, external_change};
use cb_types::CiteStyle;
use docx_rs::{DocumentChild, ParagraphChild, RunChild};

fn library() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().expect("temp dir");
    let lib = Library::open(dir.path().to_path_buf()).expect("library");
    (dir, lib)
}

/// Every paragraph's text (runs and hyperlinks) of the document body.
fn docx_texts(bytes: &[u8]) -> Vec<String> {
    let doc = docx_rs::read_docx(bytes).expect("re-opens");
    let mut out = Vec::new();
    for child in &doc.document.children {
        if let DocumentChild::Paragraph(p) = child {
            let mut s = String::new();
            for c in &p.children {
                let runs: Vec<&docx_rs::Run> = match c {
                    ParagraphChild::Run(r) => vec![r.as_ref()],
                    ParagraphChild::Hyperlink(h) => h
                        .children
                        .iter()
                        .filter_map(|c| match c {
                            ParagraphChild::Run(r) => Some(r.as_ref()),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                for r in runs {
                    for rc in &r.children {
                        if let RunChild::Text(t) = rc {
                            s.push_str(&t.text);
                        }
                    }
                }
            }
            out.push(s);
        }
    }
    out
}

/// "A lone CR is content and is never changed" (encoding.rs). A file with a stray CR before a CRLF (CR CR LF, common
/// after a double line-ending conversion) used to lose that CR on an unedited open-and-save.
///
/// Fix pass: as reviewed, this test also asserted that the decoded text has no "\r\n" at all and that the LF-majority
/// file round-trips byte for byte. Neither can hold together with keeping the stray CR: the CR is content that sits
/// right before a line break, so the text is "one\r" + LF; and a mixed file's minority CRLF break is normalized (the
/// accepted behaviour the review itself names). The test now pins exactly that: CRLF files round-trip exactly, the
/// line breaks in memory are LF, and an LF file keeps its stray CR while its one CRLF break becomes LF.
#[test]
fn cr_cr_lf_survives_an_unedited_round_trip() {
    let (_dir, lib) = library();
    for (original, text, saved) in [
        (
            &b"one\r\r\ntwo\r\n"[..],
            "one\r\ntwo\n",
            &b"one\r\r\ntwo\r\n"[..],
        ),
        (
            &b"a\r\r\nb\r\nc\r\n"[..],
            "a\r\nb\nc\n",
            &b"a\r\r\nb\r\nc\r\n"[..],
        ),
        (&b"a\r\r\nb\nc\n"[..], "a\r\nb\nc\n", &b"a\r\nb\nc\n"[..]),
    ] {
        let p = lib.root().join("stray-cr.md");
        fs::write(&p, original).expect("write");
        let read = lib.read(&p).expect("read");
        assert!(!read.lossy);
        assert_eq!(
            read.text, text,
            "the stray CR stays as content before an LF"
        );
        lib.write_atomic(&p, &read.text)
            .expect("save unchanged text");
        assert_eq!(
            String::from_utf8_lossy(&fs::read(&p).expect("bytes")),
            String::from_utf8_lossy(saved),
            "an unedited save changed the file"
        );
        assert_eq!(encode(&read.text, read.format), saved);
    }
}

/// Save As writes a new file with the default format, so a CRLF + BOM document loses both (§2.1 "UTF-8 with BOM
/// preserved; CRLF/LF preserved"); write_atomic has no way to receive the document's format.
///
/// Fix pass: the frozen `write_atomic(p, text)` cannot know the format of a file that does not exist yet, so the test
/// now uses the additive `write_atomic_as(p, text, format)` that cb-core calls with the format kept from open time.
#[test]
fn save_as_keeps_the_documents_format() {
    let (_dir, lib) = library();
    let src = lib.root().join("windows.md");
    fs::write(&src, b"\xEF\xBB\xBFline one\r\nline two\r\n").expect("write");
    let read = lib.read(&src).expect("read");
    let copy = lib.root().join("copy.md");
    let hash = lib
        .write_atomic_as(&copy, &read.text, read.format)
        .expect("save as");
    let bytes = fs::read(&copy).expect("bytes");
    assert_eq!(
        bytes,
        encode(&read.text, read.format),
        "Save As must keep the document's BOM and line endings"
    );
    assert_eq!(bytes, b"\xEF\xBB\xBFline one\r\nline two\r\n");
    assert_eq!(hash, content_hash(&bytes), "the hash of the bytes written");
}

/// cb-core can only compute `last_saved_hash` from the format it read at open time, but write_atomic re-detects the
/// format from disk. After an outside tool changes the line endings and the user picks "Keep mine", the save silently
/// switches to the outside format and the next external_change() reports a change that is not there.
///
/// Fix pass: saves go through the additive `write_atomic_as` with the format from open time, which also returns the
/// hash of the bytes written.
#[test]
fn keep_mine_after_an_outside_line_ending_change_is_not_a_false_external_change() {
    let (_dir, lib) = library();
    let p = lib.root().join("essay.md");
    fs::write(&p, b"first\r\nsecond\r\n").expect("write");
    let opened = lib.read(&p).expect("read");
    // An outside tool (git autocrlf, another editor) rewrites the same text with LF.
    fs::write(&p, b"first\nsecond\n").expect("outside edit");
    // The user chooses "Keep mine": cb-core saves the editor text in the document's format and keeps the hash.
    let text = "first\nsecond\nthird\n";
    let written = lib.write_atomic_as(&p, text, opened.format).expect("save");
    let last_saved_hash = content_hash(&encode(text, opened.format));
    assert_eq!(written, last_saved_hash);
    assert_eq!(
        external_change(&p, last_saved_hash).expect("check"),
        None,
        "our own save is reported as an external change (disk bytes: {:?})",
        String::from_utf8_lossy(&fs::read(&p).expect("bytes"))
    );
}

/// GFM footnote labels are case-insensitive. comrak (HTML export) links `[^Note]` to `[^note]:`, but the DOCX export
/// looks the label up case-sensitively, prints "[^Note]" as text and drops the note.
#[test]
fn docx_footnote_labels_match_like_html() {
    let md = "Fear is rehearsal.[^Note]\n\n[^note]: Seneca, letter 13.\n";
    let page = html(md, &[], CiteStyle::Chicago);
    assert!(
        page.contains("Seneca, letter 13."),
        "comrak resolves the footnote: {page}"
    );
    assert!(!page.contains("[^Note]"), "{page}");
    let bytes = docx(md, &[], CiteStyle::Chicago).expect("docx");
    let texts = docx_texts(&bytes);
    assert!(
        !texts.iter().any(|t| t.contains("[^Note]")),
        "the DOCX shows the raw marker and loses the note: {texts:?}"
    );
}

/// pulldown-cmark's YAML metadata blocks are recognized at any block start, not only at the top of the document.
/// An essay that uses `---` as a section break followed directly by text loses everything up to the next `---` or
/// `...` line in the DOCX export, while the HTML export (comrak, front matter only at the start) keeps it.
#[test]
fn docx_keeps_text_between_section_rules() {
    let md =
        "Intro paragraph.\n\n---\nSecond section opens here.\n\nIt goes on.\n---\nThird section.\n";
    let page = html(md, &[], CiteStyle::Chicago);
    assert!(page.contains("Second section opens here."), "{page}");
    assert!(page.contains("It goes on."), "{page}");
    let texts = docx_texts(&docx(md, &[], CiteStyle::Chicago).expect("docx"));
    let all = texts.join("\n");
    assert!(
        all.contains("Second section opens here.") && all.contains("It goes on."),
        "the DOCX silently dropped a section: {texts:?}"
    );
    // A scene break written as `...` closes the "metadata" too.
    let md = "She waited.\n\n---\nThe next morning she left.\n\n...\n\nThe end.\n";
    let all = docx_texts(&docx(md, &[], CiteStyle::Chicago).expect("docx")).join("\n");
    assert!(all.contains("The next morning she left."), "{all}");
}

/// A tiny deterministic generator (no rand dependency).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        let i = usize::try_from(self.next()).expect("fits") % xs.len();
        xs[i]
    }
}

/// Hostile Markdown (citation syntax, brackets, footnotes, tables, lists, multibyte text, control characters) never
/// panics in any export, the Pandoc export never changes the text, and every DOCX re-opens.
#[test]
fn hostile_markdown_never_panics_and_docx_reopens() {
    const PIECES: &[&str] = &[
        "[",
        "]",
        "@",
        "@k",
        "@{k}",
        "@{",
        "}",
        "-@k",
        ";",
        ",",
        " ",
        "\n",
        "\n\n",
        "é",
        "\u{1F600}",
        "`",
        "\\",
        "!",
        "(",
        ")",
        ":",
        "#",
        "> ",
        "- ",
        "1. ",
        "*",
        "_",
        "^",
        "[^1]",
        "[^1]: n",
        "|",
        "~",
        "<",
        "&",
        "p. 3",
        "3--5",
        "\t",
        "\u{7}",
        "\u{FFFF}",
        "\r\n",
        "---\n",
        "```\n",
        "<script>",
        "](cb://entry/x)",
        "[@k]",
        "[see @k, p. 3; -@z]",
        "[@{a b}, *passim*]",
        "@k.",
        "x@y.z",
    ];
    let bib = vec![
        BibItem {
            key: "k".into(),
            authors: vec![
                "Simone de Beauvoir".into(),
                "J.R.R. Tolkien".into(),
                ", Jr.".into(),
            ],
            year: Some(-350),
            title: "*Hostile* [title](javascript:x) <b>".into(),
            venue: Some("# venue".into()),
            url: Some("javascript:alert(1)".into()),
            doi: Some("doi:".into()),
        },
        BibItem {
            key: "a b".into(),
            authors: vec![",".into(), "   ".into()],
            title: String::new(),
            ..BibItem::default()
        },
        BibItem {
            key: "z".into(),
            ..BibItem::default()
        },
    ];
    let styles = [
        CiteStyle::AuthorYear,
        CiteStyle::Chicago,
        CiteStyle::Apa,
        CiteStyle::Mla,
        CiteStyle::Pandoc,
    ];
    let mut rng = Lcg(0x5EED);
    for round in 0..1500 {
        let len = 1 + usize::try_from(rng.next() % 40).expect("fits");
        let md: String = (0..len).map(|_| rng.pick(PIECES)).collect();
        for style in styles {
            let out = markdown_with_bib(&md, &bib, style);
            if style == CiteStyle::Pandoc {
                assert!(
                    out.starts_with(md.trim_end()) || out == md,
                    "Pandoc export changed the text of {md:?}"
                );
            }
            let _ = html(&md, &bib, style);
        }
        let _ = print_html(&md, &bib, CiteStyle::Apa, &md);
        if round % 10 == 0 {
            let bytes = docx(&md, &bib, CiteStyle::Chicago).expect("docx");
            docx_rs::read_docx(&bytes).unwrap_or_else(|e| panic!("{md:?} does not re-open: {e}"));
        }
    }
}

/// Link targets with XML-special characters, links in footnotes, tables and headings, and a footnote referenced twice
/// still give a package that re-opens.
#[test]
fn docx_links_with_xml_special_characters_reopen() {
    let md = "# See [it](<https://e.org/?a=1&b=\"2\"&c='3'>)[^n]\n\n\
              | [t](https://e.org/t?x=1&y=2) | a[^n] |\n|---|---|\n| 1 | 2 |\n\n\
              Twice[^n] and [mail](mailto:a@b.org?subject=x&body=y).\n\n\
              [^n]: Note with [link](https://e.org/n?p=1&q=2) and `code`.\n";
    let bytes = docx(md, &[], CiteStyle::Chicago).expect("docx");
    let texts = docx_texts(&bytes);
    assert!(texts.iter().any(|t| t.starts_with("See it")), "{texts:?}");
}

/// Deep nesting (a pasted email thread, a generated outline) must not overflow the stack in any export.
#[test]
fn deeply_nested_markdown_exports() {
    let quotes = format!("{} deep\n", ">".repeat(2_000));
    let mut lists = String::new();
    for depth in 0..300 {
        lists.push_str(&"  ".repeat(depth));
        lists.push_str("- item\n");
    }
    let emphasis = format!("{}x{}", "*".repeat(5_000), "*".repeat(5_000));
    let brackets = format!("{}@k{}", "[".repeat(5_000), "]".repeat(5_000));
    for md in [quotes, lists, emphasis, brackets] {
        let _ = html(&md, &[], CiteStyle::Chicago);
        let _ = markdown_with_bib(&md, &[], CiteStyle::Mla);
        let bytes = docx(&md, &[], CiteStyle::Chicago).expect("docx");
        docx_rs::read_docx(&bytes).expect("re-opens");
    }
}
