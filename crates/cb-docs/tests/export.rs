//! Export: Markdown with the bibliography, HTML, print HTML, DOCX (re-opened with docx-rs) and entry Markdown.

use cb_docs::cite::BibItem;
use cb_docs::export::{docx, entry_markdown, html, html_page, markdown_with_bib, print_html};
use cb_types::{
    AttributionStatus, CiteStyle, DocId, EntryDetail, EntryId, EntryKind, EntryOrigin, EntryStatus,
    EntrySummary, HeadlinePref, InsertKind, LinkKind, OriginalText, Placement, Provenance,
    QuoteAttribution, RefineStyle, Refinement, RefinementId, RefinementKind, RefinementStatus,
    RelatedEntry, StatedSource, TagView, TextAuthor, Timestamp,
};
use docx_rs::{DocumentChild, ParagraphChild, RunChild};

fn bib() -> Vec<BibItem> {
    vec![
        BibItem {
            key: "seneca-letters-13".into(),
            authors: vec!["Seneca".into()],
            year: Some(1917),
            title: "Moral Letters to Lucilius".into(),
            url: Some("https://en.wikisource.org/wiki/Letter_13".into()),
            ..BibItem::default()
        },
        BibItem {
            key: "Smith:2020/virtue".into(),
            authors: vec!["Jane Smith".into(), "Robert Jones".into()],
            year: Some(2020),
            title: "Virtue and Fear".into(),
            venue: Some("Journal of Ethics".into()),
            doi: Some("10.1000/xyz123".into()),
            ..BibItem::default()
        },
        BibItem {
            key: "never-cited".into(),
            authors: vec!["Nobody".into()],
            title: "Unused".into(),
            ..BibItem::default()
        },
    ]
}

const ESSAY: &str = "---\ntitle: On Fear\n---\n\n# On Fear\n\n\
Seneca warns that we suffer more in imagination [@seneca-letters-13, 13]. \
Others agree [see @Smith:2020/virtue, pp. 3-5; @missing].\n\n\
> We suffer more often in imagination than in reality.\n\n\
- a [source](https://example.org/a)\n- an [entry](cb://entry/0192f0c1-0000-7000-8000-000000000001)\n\n\
A note.[^1]\n\n\
| Term | Meaning |\n|---|---|\n| fear | *phobos* |\n\n\
<script>alert(1)</script>\n\n\
[^1]: The footnote text.\n";

#[test]
fn premises_are_numbered_wherever_the_essay_goes() {
    let md = "(@all) All *men* are mortal [@seneca-letters-13].\n\n(@p-12abc) Socrates is one.\n\nBy (@all) and (@p-12abc), so it is.\n";
    let page = html(md, &bib(), CiteStyle::Chicago);
    assert!(page.contains("<p class=\"premise\"><span class=\"number\">(1)</span>All <em>men</em> are mortal (<a"), "{page}");
    assert!(page.contains("<span class=\"number\">(2)</span>Socrates is one.</p>\n<p>By (1) and (2), so it is.</p>"), "{page}");
    let out = markdown_with_bib(md, &bib(), CiteStyle::Chicago);
    assert!(out.starts_with("(1) All *men* are mortal (Seneca 1917).\n\n(2) Socrates is one.\n\nBy (1) and (2), so it is.\n"), "{out}");
    let file = docx(md, &bib(), CiteStyle::Chicago).expect("a file");
    let words = format!("{:?}", docx_rs::read_docx(&file).expect("opens").document);
    assert!(words.contains("Premise") && !words.contains("12abc") && !words.contains('\u{E0F1}'));
}

#[test]
fn markdown_export_renders_citations_and_appends_the_bibliography() {
    let out = markdown_with_bib(ESSAY, &bib(), CiteStyle::Chicago);
    assert!(
        out.starts_with("---\ntitle: On Fear\n---\n\n# On Fear\n"),
        "{out}"
    );
    assert!(out.contains("in imagination (Seneca 1917, 13)."), "{out}");
    assert!(
        out.contains("Others agree (see Smith and Jones 2020, 3\u{2013}5; @missing)."),
        "{out}"
    );
    // Entry links stay: the Markdown is for this app and other editors alike.
    assert!(out.contains("(cb://entry/"), "{out}");
    assert!(out.ends_with(
        "\n\n## References\n\n\
         Seneca. 1917. *Moral Letters to Lucilius*. <https://en.wikisource.org/wiki/Letter_13>.\n\n\
         Smith, Jane, and Robert Jones. 2020. \u{201C}Virtue and Fear.\u{201D} *Journal of Ethics*. \
         <https://doi.org/10.1000/xyz123>.\n"
    ), "{out}");
    assert!(!out.contains("Unused"));

    let mla = markdown_with_bib(ESSAY, &bib(), CiteStyle::Mla);
    assert!(mla.contains("(Seneca 13)"), "{mla}");
    assert!(mla.contains("## Works Cited"), "{mla}");
    let apa = markdown_with_bib(ESSAY, &bib(), CiteStyle::Apa);
    assert!(apa.contains("(Seneca, 1917, p. 13)"), "{apa}");
    assert!(
        apa.contains("(see Smith & Jones, 2020, pp. 3\u{2013}5; @missing)"),
        "{apa}"
    );

    // Nothing cited: the text comes back as it is.
    assert_eq!(
        markdown_with_bib("No citations here.\n", &bib(), CiteStyle::Chicago),
        "No citations here.\n"
    );
}

#[test]
fn pandoc_export_keeps_keys_and_adds_csl_references() {
    let out = markdown_with_bib(ESSAY, &bib(), CiteStyle::Pandoc);
    assert!(out.starts_with(ESSAY.trim_end()), "the text is unchanged");
    let keys: Vec<String> = cb_text::md::cite_keys(&out)
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(keys, ["seneca-letters-13", "Smith:2020/virtue", "missing"]);
    assert!(
        out.contains("\n\n---\nreferences:\n- id: \"seneca-letters-13\"\n"),
        "{out}"
    );
    assert!(out.contains("- id: \"Smith:2020/virtue\"\n"), "{out}");
    assert!(!out.contains("never-cited"), "{out}");
    assert!(out.ends_with("...\n"));
}

#[test]
fn html_export() {
    let out = html(ESSAY, &bib(), CiteStyle::Chicago);
    assert!(out.contains("<h1>On Fear</h1>"), "{out}");
    assert!(
        !out.contains("title: On Fear"),
        "front matter is not body text: {out}"
    );
    assert!(
        out.contains("(<a href=\"#ref-seneca-letters-13\">Seneca 1917, 13</a>)"),
        "{out}"
    );
    assert!(out.contains("<a href=\"#ref-Smith:2020/virtue\">"), "{out}");
    assert!(out.contains("<blockquote>"), "{out}");
    assert!(
        out.contains("<a href=\"https://example.org/a\">source</a>"),
        "{out}"
    );
    // Entry links keep their text but not the in-app address.
    assert!(!out.contains("cb://"), "{out}");
    assert!(out.contains("an entry</li>"), "{out}");
    assert!(out.contains("<table>"), "{out}");
    assert!(out.contains("footnote"), "{out}");
    assert!(!out.contains("<script>"), "raw HTML is not copied: {out}");
    assert!(
        out.contains("<section class=\"references\" id=\"references\">"),
        "{out}"
    );
    assert!(out.contains("<p class=\"reference\" id=\"ref-seneca-letters-13\">Seneca. 1917. <i>Moral Letters to Lucilius</i>. <a href=\"https://en.wikisource.org/wiki/Letter_13\">"), "{out}");
    assert!(out.contains("id=\"ref-Smith:2020/virtue\""), "{out}");
    assert!(!out.contains("Unused"), "{out}");

    // Pandoc style renders as Chicago author-date where text is needed.
    let pandoc = html(ESSAY, &bib(), CiteStyle::Pandoc);
    assert!(pandoc.contains("Seneca 1917, 13"), "{pandoc}");
}

#[test]
fn print_html_is_a_standalone_page_with_the_print_stylesheet() {
    let out = print_html(ESSAY, &bib(), CiteStyle::Apa, "On Fear & <Hope>");
    assert!(out.starts_with("<!DOCTYPE html>"), "{out}");
    assert!(out.contains("<meta charset=\"utf-8\">"));
    assert!(
        out.contains("<title>On Fear &amp; &lt;Hope&gt;</title>"),
        "{out}"
    );
    assert!(out.contains("<style id=\"cb-print\">"));
    assert!(out.contains("@page"));
    assert!(out.contains("max-width: 72ch"));
    assert!(out.contains("serif"));
    assert!(out.contains("@media print"));
    assert!(out.contains("window.print()"));
    assert!(out.contains("<h1>On Fear</h1>"));
    assert!(out.contains("Seneca, 1917, p. 13"));
    assert!(out.trim_end().ends_with("</html>"));
    let untitled = print_html("x", &[], CiteStyle::Chicago, "  ");
    assert!(untitled.contains("<title>Untitled</title>"));
}

#[test]
fn html_page_is_a_utf8_page_without_the_print_script() {
    let out = html_page(ESSAY, &bib(), CiteStyle::Chicago, "On Fear");
    assert!(out.starts_with("<!DOCTYPE html>"), "{out}");
    assert!(out.contains("<meta charset=\"utf-8\">"));
    assert!(out.contains("<title>On Fear</title>"));
    assert!(out.contains("<h1>On Fear</h1>"));
    assert!(out.contains("Smith and Jones 2020, 3\u{2013}5"), "{out}");
    assert!(!out.contains("window.print"), "{out}");
    assert!(out.trim_end().ends_with("</html>"));
}

/// Only front matter at the very start, by the strict rule the reconcile and counts use, is left out: an essay that
/// opens with a `---` rule, or uses `---` and `...` as section breaks, keeps every section in HTML and DOCX alike.
#[test]
fn section_rules_keep_their_text_in_every_export() {
    let md = "---\nOpening section.\n\n---\nMiddle section.\n\n...\n\nLast section.\n";
    let page = html(md, &[], CiteStyle::Chicago);
    let bytes = docx(md, &[], CiteStyle::Chicago).expect("docx");
    let doc = docx_rs::read_docx(&bytes).expect("re-opens");
    let texts: Vec<String> = doc
        .document
        .children
        .iter()
        .filter_map(|c| match c {
            DocumentChild::Paragraph(p) => Some(paragraph_text(p)),
            _ => None,
        })
        .collect();
    for section in ["Opening section.", "Middle section.", "Last section."] {
        assert!(page.contains(section), "HTML lost {section:?}: {page}");
        assert!(
            texts.iter().any(|t| t == section),
            "DOCX lost {section:?}: {texts:?}"
        );
    }
}

/// Paragraph text including hyperlinks and footnote markers.
fn paragraph_text(p: &docx_rs::Paragraph) -> String {
    let mut out = String::new();
    let mut runs = Vec::new();
    for child in &p.children {
        match child {
            ParagraphChild::Run(r) => runs.push(r.as_ref()),
            ParagraphChild::Hyperlink(h) => {
                for c in &h.children {
                    if let ParagraphChild::Run(r) = c {
                        runs.push(r.as_ref());
                    }
                }
            }
            _ => {}
        }
    }
    for run in runs {
        for c in &run.children {
            match c {
                RunChild::Text(t) => out.push_str(&t.text),
                RunChild::Tab(_) => out.push('\t'),
                RunChild::Break(_) => out.push('\n'),
                _ => {}
            }
        }
    }
    out
}

#[test]
fn docx_export_reopens_with_docx_rs() {
    let bytes = docx(ESSAY, &bib(), CiteStyle::Chicago).expect("docx");
    assert!(bytes.starts_with(b"PK"), "a zip package");
    assert!(
        bytes.windows(18).any(|w| w == b"word/footnotes.xml"),
        "the footnote part is written"
    );
    let doc = docx_rs::read_docx(&bytes).expect("re-opens");
    let mut texts = Vec::new();
    let mut tables = 0;
    for child in &doc.document.children {
        match child {
            DocumentChild::Paragraph(p) => texts.push(paragraph_text(p)),
            DocumentChild::Table(_) => tables += 1,
            _ => {}
        }
    }
    assert_eq!(tables, 1);
    assert_eq!(texts[0], "On Fear");
    assert!(
        texts
            .iter()
            .any(|t| t.contains("in imagination (Seneca 1917, 13).")
                && t.contains("(see Smith and Jones 2020, 3\u{2013}5; @missing)")),
        "{texts:#?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t == "We suffer more often in imagination than in reality.")
    );
    assert!(texts.iter().any(|t| t == "a source"), "{texts:#?}");
    assert!(texts.iter().any(|t| t == "an entry"), "{texts:#?}");
    assert!(!texts.iter().any(|t| t.contains("alert(1)")), "{texts:#?}");
    assert!(!texts.iter().any(|t| t.contains("[^1]")), "{texts:#?}");
    let refs = texts
        .iter()
        .position(|t| t == "References")
        .expect("bibliography heading");
    assert_eq!(
        texts[refs + 1],
        "Seneca. 1917. Moral Letters to Lucilius. https://en.wikisource.org/wiki/Letter_13."
    );
    assert_eq!(
        texts[refs + 2],
        "Smith, Jane, and Robert Jones. 2020. \u{201C}Virtue and Fear.\u{201D} Journal of Ethics. https://doi.org/10.1000/xyz123."
    );
    assert_eq!(texts.len(), refs + 3, "{texts:#?}");
    // The named styles are in the package.
    let styles: Vec<&str> = doc
        .styles
        .styles
        .iter()
        .map(|s| s.style_id.as_str())
        .collect();
    for id in [
        "Heading1",
        "Quote",
        "Bibliography",
        "Hyperlink",
        "FootnoteText",
    ] {
        assert!(styles.contains(&id), "{id} missing from {styles:?}");
    }

    // An empty essay is still a valid document.
    let empty = docx("", &[], CiteStyle::Mla).expect("empty docx");
    docx_rs::read_docx(&empty).expect("re-opens");
}

fn ts(s: &str) -> Timestamp {
    s.parse().expect("timestamp")
}

fn detail(kind: EntryKind, text: &str) -> EntryDetail {
    let id = EntryId::new();
    EntryDetail {
        summary: EntrySummary {
            id,
            kind,
            title: "On *imagined* fear".into(),
            display_text: text.into(),
            showing_refinement: false,
            tags: vec![
                TagView {
                    name: "stoicism".into(),
                    provenance: Provenance::User,
                },
                TagView {
                    name: "fear \"and\" hope".into(),
                    provenance: Provenance::Model,
                },
            ],
            created_at: ts("2026-03-01T10:00:00Z"),
            updated_at: ts("2026-03-02T11:30:00Z"),
            status: EntryStatus::Ready,
            pinned: true,
            archived: false,
            private: false,
            placed_in_docs: 1,
            saved_resources: 0,
            resources: 0,
            attribution: None,
            flagged: false,
            starred: false,
            insight_kind: None,
            author: Some("Seneca".into()),
            last_seen_at: None,
            cite_key: "seneca-letters-13".into(),
            in_inbox: false,
        },
        originals: vec![
            OriginalText {
                version: 1,
                text: "An earlier wording.".into(),
                author: TextAuthor::User,
                created_at: ts("2026-03-01T10:00:00Z"),
            },
            OriginalText {
                version: 2,
                text: text.into(),
                author: TextAuthor::User,
                created_at: ts("2026-03-02T11:00:00Z"),
            },
        ],
        refinements: vec![
            Refinement {
                id: RefinementId::new(),
                entry: id,
                original_version: 2,
                kind: RefinementKind::Rephrase(RefineStyle::Clarify),
                text: "Fear is worse in the mind than in the world.".into(),
                provenance: None,
                faith: None,
                status: RefinementStatus::Ok,
                created_at: ts("2026-03-02T11:01:00Z"),
            },
            Refinement {
                id: RefinementId::new(),
                entry: id,
                original_version: 2,
                kind: RefinementKind::Gloss,
                text: "Seneca on anticipatory anxiety.".into(),
                provenance: None,
                faith: None,
                status: RefinementStatus::Ok,
                created_at: ts("2026-03-02T11:02:00Z"),
            },
        ],
        analysis: None,
        resources: Vec::new(),
        attribution: Some(QuoteAttribution {
            claimed_author: Some("Seneca".into()),
            found_author: Some("Seneca".into()),
            author_basis: None,
            work: Some("Moral Letters to Lucilius".into()),
            status: AttributionStatus::Verified,
            similarity: 0.97,
            evidence_url: Some("https://en.wikisource.org/wiki/Letter_13".into()),
            citation_text: None,
            wikidata_qid: None,
            checked_at: ts("2026-03-02T12:00:00Z"),
        }),
        related: vec![RelatedEntry {
            id: EntryId::new(),
            title: "Premeditatio malorum".into(),
            excerpt: String::new(),
            score: 0.8,
            kind: LinkKind::Semantic,
        }],
        stages: Vec::new(),
        origin: EntryOrigin::QuickCapture,
        user_source: Some("Letters, book 1".into()),
        source: StatedSource::default(),
        placements: vec![Placement {
            doc: DocId::new(),
            doc_title: "On Fear".into(),
            kind: InsertKind::Quote,
        }],
        headline: HeadlinePref::Auto,
        near_duplicates: Vec::new(),
        sent_to_internet: Vec::new(),
    }
}

#[test]
fn entry_markdown_keeps_the_original_verbatim() {
    let quote = "We suffer more often in imagination than in reality.";
    let d = detail(EntryKind::Quote, quote);
    let md = entry_markdown(&d);
    assert!(md.starts_with("---\n"), "{md}");
    assert!(md.contains(&format!("id: \"{}\"\n", d.summary.id)), "{md}");
    assert!(md.contains("cite_key: \"seneca-letters-13\"\n"), "{md}");
    assert!(md.contains("kind: \"quote\"\n"), "{md}");
    assert!(
        md.contains("tags: [\"stoicism\", \"fear \\\"and\\\" hope\"]\n"),
        "{md}"
    );
    assert!(md.contains("created: 2026-03-01T10:00:00Z\n"), "{md}");
    assert!(md.contains("pinned: true\n"), "{md}");
    assert!(md.contains("source: \"Letters, book 1\"\n"), "{md}");
    assert!(md.contains("\n# On \\*imagined\\* fear\n"), "{md}");
    // The quotation is the current original, verbatim, with its attribution and key.
    assert!(
        md.contains(&format!(
            "> {quote}\n>\n> \u{2014} Seneca, *Moral Letters to Lucilius* [@seneca-letters-13]\n"
        )),
        "{md}"
    );
    // Verbatim kinds are glossed, never shown rephrased.
    assert!(!md.contains("## Refined"), "{md}");
    assert!(
        md.contains("## Gloss\n\nSeneca on anticipatory anxiety.\n"),
        "{md}"
    );
    assert!(md.contains("## Attribution\n\n- Status: verified\n- Author: Seneca\n- Work: *Moral Letters to Lucilius*\n- Evidence: <https://en.wikisource.org/wiki/Letter_13>\n"), "{md}");
    assert!(
        md.contains(&format!(
            "## Related\n\n- [Premeditatio malorum](cb://entry/{})\n",
            d.related[0].id
        )),
        "{md}"
    );
    assert!(md.contains("## Used in\n\n- On Fear\n"), "{md}");
    assert!(
        md.contains(
            "## Earlier versions\n\n### Version 1 (2026-03-01T10:00:00Z)\n\nAn earlier wording.\n"
        ),
        "{md}"
    );

    let thought = detail(
        EntryKind::Thought,
        "Most fear is *rehearsal*.\n\nSecond paragraph.",
    );
    let md = entry_markdown(&thought);
    assert!(
        md.contains("\nMost fear is *rehearsal*.\n\nSecond paragraph.\n"),
        "{md}"
    );
    assert!(
        md.contains("## Refined\n\nFear is worse in the mind than in the world.\n"),
        "{md}"
    );
    let mut original_only = thought.clone();
    original_only.headline = HeadlinePref::Original;
    assert!(!entry_markdown(&original_only).contains("## Refined"));
}

#[test]
fn the_title_goes_above_a_text_without_one() {
    use cb_docs::export::with_title;
    assert_eq!(with_title("Some words.", "What is *time*?"), "# What is \\*time\\*?\n\nSome words.");
    assert_eq!(with_title("## A section\n", "On time"), "# On time\n\n## A section\n");
    assert_eq!(with_title("# Time\n\nSome words.", "On time"), "# Time\n\nSome words.", "it has one");
    assert_eq!(with_title("Some words.", "Untitled"), "Some words.", "nobody named it");
}

/// Underlined text, and emphasis inside a word, which the editor writes as tags.
#[test]
fn formatting_written_as_tags_is_kept() {
    let md = "An <u>under*lined*</u> w<strong>or</strong>d, <script>alert(1)</script> and <u class=\"x\">this</u>.\n";
    let page = html(md, &[], CiteStyle::Chicago);
    assert!(page.contains("<u>under<em>lined</em></u> w<strong>or</strong>d"), "{page}");
    assert!(!page.contains("<script>") && !page.contains("class="), "{page}");

    let doc = docx_rs::read_docx(&docx(md, &[], CiteStyle::Chicago).expect("docx")).expect("re-opens");
    let Some(DocumentChild::Paragraph(p)) = doc.document.children.first() else {
        panic!("a paragraph");
    };
    let runs: Vec<(String, bool, bool, bool)> = p
        .children
        .iter()
        .filter_map(|c| match c {
            ParagraphChild::Run(r) => Some(r),
            _ => None,
        })
        .map(|r| {
            let how = &r.run_property;
            let text = r.children.iter().map(|c| match c {
                RunChild::Text(t) => t.text.as_str(),
                _ => "",
            });
            (text.collect(), how.underline.is_some(), how.italic.is_some(), how.bold.is_some())
        })
        .collect();
    let has = |text: &str, underline, italic, bold| {
        assert!(runs.contains(&(text.to_owned(), underline, italic, bold)), "{text}: {runs:?}");
    };
    has("under", true, false, false);
    has("lined", true, true, false);
    has("or", false, false, true);
}

/// The bibliography of the essay itself takes the place of the automatic one, and the notes come last.
#[test]
fn an_essay_with_its_own_bibliography_gets_no_second_one() {
    let md = "# On time\n\nShort[^1], as they say [@seneca-letters-13].\n\n## Bibliography\n\nSeneca. *Letters*.\n\n[^1]: Seneca, 13.\n";
    let items = bib();
    let page = html(md, &items, CiteStyle::Chicago);
    assert_eq!(page.matches("class=\"references\"").count(), 1, "{page}");
    assert!(!page.contains(">References<") && !page.contains("#ref-"), "{page}");
    let (own, notes) = (page.find("Bibliography").expect("a heading"), page.find("class=\"footnotes\"").expect("notes"));
    assert!(own < notes && page[own..notes].contains("</section>"), "{page}");
    assert!(!markdown_with_bib(md, &items, CiteStyle::Chicago).contains("## References"));
}
