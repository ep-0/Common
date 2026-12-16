//! Citations and bibliographies from stored keys, in every style.

use cb_docs::cite::{BibItem, bibliography, inline, quote_block};
use cb_types::CiteStyle;

fn seneca() -> BibItem {
    BibItem {
        key: "seneca-letters-13".into(),
        authors: vec!["Seneca".into()],
        year: Some(1917),
        title: "Moral Letters to Lucilius".into(),
        venue: None,
        url: Some("https://en.wikisource.org/wiki/Moral_letters_to_Lucilius/Letter_13".into()),
        doi: None,
    }
}

fn smith() -> BibItem {
    BibItem {
        key: "Smith:2020/virtue".into(),
        authors: vec!["Jane Smith".into(), "Robert Jones".into()],
        year: Some(2020),
        title: "Virtue and Fear".into(),
        venue: Some("Journal of Ethics".into()),
        url: Some("https://example.org/ignored-when-a-doi-exists".into()),
        doi: Some("https://doi.org/10.1000/xyz123".into()),
    }
}

const SENECA_URL: &str = "https://en.wikisource.org/wiki/Moral_letters_to_Lucilius/Letter_13";

#[test]
fn chicago() {
    assert_eq!(
        inline(&seneca(), CiteStyle::Chicago, Some("13")),
        "(Seneca 1917, 13)"
    );
    assert_eq!(
        inline(&smith(), CiteStyle::Chicago, Some("pp. 3-5")),
        "(Smith and Jones 2020, 3\u{2013}5)"
    );
    assert_eq!(
        bibliography(&[smith(), seneca()], CiteStyle::Chicago),
        format!(
            "## References\n\n\
             Seneca. 1917. *Moral Letters to Lucilius*. <{SENECA_URL}>.\n\n\
             Smith, Jane, and Robert Jones. 2020. \u{201C}Virtue and Fear.\u{201D} *Journal of Ethics*. \
             <https://doi.org/10.1000/xyz123>.\n"
        )
    );
}

#[test]
fn mla() {
    assert_eq!(inline(&seneca(), CiteStyle::Mla, Some("13")), "(Seneca 13)");
    assert_eq!(inline(&smith(), CiteStyle::Mla, None), "(Smith and Jones)");
    assert_eq!(
        bibliography(&[seneca(), smith()], CiteStyle::Mla),
        format!(
            "## Works Cited\n\n\
             Seneca. *Moral Letters to Lucilius*. 1917, <{SENECA_URL}>.\n\n\
             Smith, Jane, and Robert Jones. \u{201C}Virtue and Fear.\u{201D} *Journal of Ethics*, 2020, \
             <https://doi.org/10.1000/xyz123>.\n"
        )
    );
}

#[test]
fn apa() {
    assert_eq!(
        inline(&seneca(), CiteStyle::Apa, Some("13")),
        "(Seneca, 1917, p. 13)"
    );
    assert_eq!(
        inline(&smith(), CiteStyle::Apa, None),
        "(Smith & Jones, 2020)"
    );
    assert_eq!(
        bibliography(&[seneca(), smith()], CiteStyle::Apa),
        format!(
            "## References\n\n\
             Seneca. (1917). *Moral Letters to Lucilius*. <{SENECA_URL}>\n\n\
             Smith, J., & Jones, R. (2020). Virtue and Fear. *Journal of Ethics*. <https://doi.org/10.1000/xyz123>\n"
        )
    );
}

#[test]
fn author_year() {
    assert_eq!(
        inline(&seneca(), CiteStyle::AuthorYear, Some("13")),
        "(Seneca 1917, p. 13)"
    );
    assert_eq!(
        bibliography(&[smith()], CiteStyle::AuthorYear),
        "## References\n\n\
         Smith, J. and Jones, R. (2020) \u{2018}Virtue and Fear\u{2019}, *Journal of Ethics*. \
         Available at: <https://doi.org/10.1000/xyz123>.\n"
    );
}

#[test]
fn pandoc_keeps_the_stored_keys() {
    assert_eq!(
        inline(&seneca(), CiteStyle::Pandoc, None),
        "[@seneca-letters-13]"
    );
    assert_eq!(
        inline(&smith(), CiteStyle::Pandoc, Some("3")),
        "[@Smith:2020/virtue, 3]"
    );
    // The key reads back unchanged through the same parser the reconcile uses.
    for item in [seneca(), smith()] {
        let cite = inline(&item, CiteStyle::Pandoc, Some("12"));
        let keys = cb_text::md::cite_keys(&format!("As argued {cite}."));
        assert_eq!(keys.len(), 1, "{cite}");
        assert_eq!(keys[0].0, item.key);
    }
    let odd = BibItem {
        key: "key with spaces".into(),
        ..seneca()
    };
    let cite = inline(&odd, CiteStyle::Pandoc, None);
    assert_eq!(cite, "[@{key with spaces}]");
    assert_eq!(cb_text::md::cite_keys(&cite)[0].0, "key with spaces");

    // A locator cannot break the citation: `;` would start a keyless item, brackets would end or split it, and a
    // line break could end the paragraph.
    for (locator, written) in [
        ("pp. 3; 7", "[@Smith:2020/virtue, pp. 3, 7]"),
        ("chap. [2]", "[@Smith:2020/virtue, chap. (2)]"),
        ("n. ]1[", "[@Smith:2020/virtue, n. )1(]"),
        ("3\n\n4", "[@Smith:2020/virtue, 3  4]"),
    ] {
        let cite = inline(&smith(), CiteStyle::Pandoc, Some(locator));
        assert_eq!(cite, written);
        let keys = cb_text::md::cite_keys(&format!("As argued {cite}."));
        assert_eq!(keys.len(), 1, "{cite}");
        assert_eq!(keys[0].0, "Smith:2020/virtue", "{cite}");
    }

    let yaml = bibliography(&[smith(), seneca(), smith()], CiteStyle::Pandoc);
    assert_eq!(
        yaml,
        "---\nreferences:\n\
         - id: \"seneca-letters-13\"\n  type: webpage\n  author:\n  - family: \"Seneca\"\n  \
         title: \"Moral Letters to Lucilius\"\n  issued:\n    date-parts:\n    - [1917]\n  \
         URL: \"https://en.wikisource.org/wiki/Moral_letters_to_Lucilius/Letter_13\"\n\
         - id: \"Smith:2020/virtue\"\n  type: article-journal\n  author:\n  - family: \"Smith\"\n    given: \"Jane\"\n  \
         - family: \"Jones\"\n    given: \"Robert\"\n  title: \"Virtue and Fear\"\n  \
         container-title: \"Journal of Ethics\"\n  issued:\n    date-parts:\n    - [2020]\n  \
         DOI: \"10.1000/xyz123\"\n  URL: \"https://example.org/ignored-when-a-doi-exists\"\n...\n"
    );
}

#[test]
fn keys_are_never_changed_or_generated() {
    let items = [seneca(), smith()];
    for style in [
        CiteStyle::AuthorYear,
        CiteStyle::Chicago,
        CiteStyle::Apa,
        CiteStyle::Mla,
        CiteStyle::Pandoc,
    ] {
        let _ = bibliography(&items, style);
        let _ = inline(&items[1], style, Some("3"));
    }
    assert_eq!(items[0], seneca());
    assert_eq!(items[1], smith());
    let keyless = BibItem {
        key: String::new(),
        ..seneca()
    };
    assert_eq!(inline(&keyless, CiteStyle::Chicago, None), "(Seneca 1917)");
    assert!(bibliography(&[], CiteStyle::Chicago).is_empty());
    assert!(bibliography(&[], CiteStyle::Pandoc).is_empty());
}

#[test]
fn awkward_items() {
    let anonymous = BibItem {
        key: "beowulf".into(),
        title: "Beowulf: A Verse Translation".into(),
        ..BibItem::default()
    };
    assert_eq!(
        inline(&anonymous, CiteStyle::Chicago, Some("12")),
        "(*Beowulf* n.d., 12)"
    );
    assert_eq!(
        bibliography(&[anonymous], CiteStyle::Chicago),
        "## References\n\n*Beowulf: A Verse Translation*. n.d.\n"
    );
    // Markdown in metadata is escaped, so it cannot inject formatting or links.
    let hostile = BibItem {
        key: "h".into(),
        authors: vec!["*Evil* [x](javascript:alert(1))".into()],
        year: Some(2000),
        title: "# Not a heading".into(),
        url: Some("javascript:alert(1)".into()),
        ..BibItem::default()
    };
    let md = bibliography(&[hostile], CiteStyle::Mla);
    assert!(!md.contains("[x]("), "{md}");
    assert!(!md.contains("<javascript"), "{md}");
    assert!(md.contains("\\*Evil\\*"), "{md}");
    let many = BibItem {
        key: "many".into(),
        authors: [
            "Anna Aalto",
            "Bea Berg",
            "Cai Chen",
            "Dan Dahl",
            "Eva Ek",
            "Fay Fox",
            "Gus Gray",
            "Hal Hill",
            "Ida Ivy",
            "Jo Jay",
            "Kai Kim",
            "Lu Lee",
        ]
        .map(String::from)
        .to_vec(),
        year: Some(1999),
        title: "Collective Work".into(),
        ..BibItem::default()
    };
    assert_eq!(
        inline(&many, CiteStyle::Chicago, None),
        "(Aalto et al. 1999)"
    );
    assert_eq!(inline(&many, CiteStyle::Apa, None), "(Aalto et al., 1999)");
    let chicago = bibliography(std::slice::from_ref(&many), CiteStyle::Chicago);
    assert!(
        chicago.contains(
            "Aalto, Anna, Bea Berg, Cai Chen, Dan Dahl, Eva Ek, Fay Fox, Gus Gray, et al. 1999."
        ),
        "{chicago}"
    );
    assert!(!chicago.contains("Hill"), "{chicago}");
    // A name with a digit or a connector is used as written.
    let org = BibItem {
        key: "who".into(),
        authors: vec!["Society for Ethics".into(), "Seneca the Younger".into()],
        year: Some(2020),
        title: "Report".into(),
        ..BibItem::default()
    };
    assert_eq!(
        inline(&org, CiteStyle::Apa, None),
        "(Society for Ethics & Seneca the Younger, 2020)"
    );
}

#[test]
fn quote_blocks_match_the_conformance_shape() {
    let quote = "We suffer more often in imagination than in reality.";
    let block = quote_block(
        quote,
        Some("Seneca, *Moral Letters* 13 [@seneca-letters-13]"),
    );
    assert!(block.lines().all(|l| l.starts_with('>')), "{block}");
    assert!(block.contains(quote));
    assert!(block.contains("[@seneca-letters-13]"));
    let keys = cb_text::md::cite_keys(&block);
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].0, "seneca-letters-13");
    // Multi-line quotations keep every line, blank ones as a bare marker.
    let poem = "Line one\n\nLine *two* [not a link]";
    let block = quote_block(poem, None);
    assert_eq!(block, "> Line one\n>\n> Line *two* [not a link]");
}
