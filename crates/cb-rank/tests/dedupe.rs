//! Acceptance: DOI and edition dedupe tables, encyclopedia non-merges (DESIGN §8.7, §12 `cb-rank`, §13 `rank`).

mod common;

use std::collections::{BTreeSet, HashMap, HashSet};

use cb_rank::{Candidate, dedupe, dedupe_key, normalize_doi, title_key};
use cb_types::{Resource, ResourceKind, SourceHit, SourceId};
use common::{ResourceExt, res};
use proptest::prelude::*;

use ResourceKind::{Book, Encyclopedia, Paper};
use SourceId::{
    Crossref, Iep, OpenAlex, OpenAlexSemantic, OpenLibrary, SemanticScholar, Sep, Wikipedia,
};

const STEEL: &str = "10.1037/0033-2909.133.1.65";

#[test]
fn doi_variants_normalize_to_one_form() {
    let variants = [
        "10.1037/0033-2909.133.1.65",
        "https://doi.org/10.1037/0033-2909.133.1.65",
        "http://doi.org/10.1037/0033-2909.133.1.65",
        "https://dx.doi.org/10.1037/0033-2909.133.1.65",
        "http://dx.doi.org/10.1037/0033-2909.133.1.65",
        "https://www.doi.org/10.1037/0033-2909.133.1.65",
        "HTTPS://DOI.ORG/10.1037/0033-2909.133.1.65",
        "doi.org/10.1037/0033-2909.133.1.65",
        "doi:10.1037/0033-2909.133.1.65",
        "DOI: 10.1037/0033-2909.133.1.65",
        "doi 10.1037/0033-2909.133.1.65",
        "urn:doi:10.1037/0033-2909.133.1.65",
        "info:doi/10.1037/0033-2909.133.1.65",
        "https://doi.org/10.1037%2F0033-2909.133.1.65",
        "  10.1037/0033-2909.133.1.65 \n",
    ];
    for v in variants {
        assert_eq!(normalize_doi(v).as_deref(), Some(STEEL), "{v:?}");
    }
    let kept = [
        (
            "10.1093/ACPROF:OSO/9780199572052.001.0001",
            "10.1093/acprof:oso/9780199572052.001.0001",
        ),
        ("10.1000.10/123", "10.1000.10/123"),
        (
            "https://doi.org/10.1002/(SICI)1097-4571(199806)49:8%3C693::AID-ASI4%3E3.0.CO;2-O",
            "10.1002/(sici)1097-4571(199806)49:8<693::aid-asi4>3.0.co;2-o",
        ),
        ("10.48550/arXiv.2101.00001", "10.48550/arxiv.2101.00001"),
    ];
    for (input, want) in kept {
        assert_eq!(normalize_doi(input).as_deref(), Some(want), "{input:?}");
    }
    let not_dois = [
        "",
        "   ",
        "not a doi",
        "10.1037",
        "10.1037/",
        "10./abc",
        "11.1037/abc",
        "10.ab/x",
        "10..1/x",
        "https://example.com/10.1037/abc",
        "https://doi.org/",
        "10.1037/abc def",
        "doi:",
    ];
    for s in not_dois {
        assert_eq!(normalize_doi(s), None, "{s:?}");
    }
}

#[test]
fn title_key_table() {
    let table = [
        ("The Republic", "republic"),
        ("Republic", "republic"),
        ("Meditations: A New Translation", "meditations"),
        ("Thinking, Fast and Slow", "thinking fast and slow"),
        ("Pride & Prejudice", "pride and prejudice"),
        ("A Theory of Justice", "theory of justice"),
        (
            "An Essay Concerning Human Understanding",
            "essay concerning human understanding",
        ),
        (
            "Die Welt als Wille und Vorstellung",
            "welt als wille und vorstellung",
        ),
        ("Les Misérables", "miserables"),
        ("L’Être et le néant", "letre et le neant"),
        ("Plato's Republic", "platos republic"),
        ("  Self-Deception  ", "self deception"),
        ("Über die Freiheit", "uber die freiheit"),
        ("Œuvres complètes", "oeuvres completes"),
        ("Ｍｅｄｉｔａｔｉｏｎｓ：ｂｏｏｋ ｏｎｅ", "meditations"),
        ("De Anima", "de anima"),
        ("I, Robot", "i robot"),
        ("The", "the"),
        ("A", "a"),
        (": Untitled", "untitled"),
        ("Ἠθικὰ Νικομάχεια", "ηθικα νικομαχεια"),
        ("", ""),
        ("?!", ""),
    ];
    for (title, key) in table {
        assert_eq!(title_key(title), key, "{title:?}");
    }
}

#[test]
fn dedupe_key_table() {
    let id_res = res(OpenAlex, Paper, "");
    let id_key = format!("id:{}", id_res.id);
    let table: Vec<(Resource, String)> = vec![
        (
            res(OpenAlex, Paper, "Anything").doi("https://doi.org/10.1/ABC"),
            "doi:10.1/abc".into(),
        ),
        (
            res(Crossref, Paper, "Anything").url("https://doi.org/10.1/abc"),
            "doi:10.1/abc".into(),
        ),
        (
            // A malformed DOI falls through to the title key.
            res(OpenAlex, Paper, "The Thing")
                .doi("n/a")
                .authors(&["Ann Lee"])
                .year(2001),
            "t:thing|lee|2001".into(),
        ),
        (
            res(Sep, Encyclopedia, "Stoicism").url("https://plato.stanford.edu/entries/stoicism/"),
            "enc:sep:stoicism".into(),
        ),
        (
            res(Iep, Encyclopedia, "Stoicism").url("https://iep.utm.edu/stoicism/"),
            "enc:iep:stoicism".into(),
        ),
        (
            res(Wikipedia, Encyclopedia, "Stoicism").url("https://en.wikipedia.org/wiki/Stoicism"),
            "enc:wikipedia:en:stoicism".into(),
        ),
        // The source alone makes an encyclopedia entry, whatever the kind; without a URL the native ID is the slug.
        (
            res(Sep, Paper, "Stoicism").native("stoicism"),
            "enc:sep:stoicism".into(),
        ),
        (
            {
                let mut r = res(Sep, Encyclopedia, "Stoicism")
                    .url("https://plato.stanford.edu/entries/stoicism/");
                r.hits.clear();
                r
            },
            "enc:sep:stoicism".into(),
        ),
        (
            res(OpenLibrary, Book, "The Republic")
                .authors(&["Plato"])
                .year(1991),
            "t:republic|plato|1991".into(),
        ),
        (
            res(OpenLibrary, Book, "The Republic").authors(&["Plato"]),
            "t:republic|plato|".into(),
        ),
        (
            res(OpenLibrary, Book, "The Republic").year(1991),
            "t:republic||1991".into(),
        ),
        (
            res(OpenAlex, Paper, "  ").url("https://Example.org/X"),
            "u:https://example.org/x".into(),
        ),
        (id_res, id_key),
        // Titles of the "Author: Work" form are keyed by the work.
        (
            res(OpenLibrary, Book, "Kant: Critique of Pure Reason")
                .authors(&["Immanuel Kant"])
                .year(1998),
            "t:critique of pure reason|kant|1998".into(),
        ),
        (
            res(OpenLibrary, Book, "Kant: Critique of Pure Reason")
                .authors(&["Paul Guyer"])
                .year(1998),
            "t:kant|guyer|1998".into(),
        ),
        (
            res(OpenAlex, Paper, "Introduction: Free Will")
                .authors(&["Kane, Robert"])
                .year(2011),
            "t:introduction free will|kane|2011".into(),
        ),
        // Numbers cut off with the subtitle are kept in the key; numbers the key still holds are not repeated.
        (
            res(OpenLibrary, Book, "Capital: Volume I")
                .authors(&["Karl Marx"])
                .year(1992),
            "t:capital|marx|1992|n:1".into(),
        ),
        (
            res(OpenLibrary, Book, "Capital: Volume 1")
                .authors(&["Karl Marx"])
                .year(1992),
            "t:capital|marx|1992|n:1".into(),
        ),
        (
            res(OpenLibrary, Book, "Collected Works, Volume II")
                .authors(&["Mill"])
                .year(1963),
            "t:collected works volume ii|mill|1963".into(),
        ),
        (
            res(OpenLibrary, Book, "1984")
                .authors(&["George Orwell"])
                .year(1949),
            "t:1984|orwell|1949".into(),
        ),
        // Wikipedia titles may contain '/'.
        (
            res(Wikipedia, Encyclopedia, "Either/Or")
                .url("https://en.wikipedia.org/wiki/Either/Or"),
            "enc:wikipedia:en:either/or".into(),
        ),
        // An index record of an encyclopedia entry is keyed by the entry, whatever its kind and source.
        (
            res(OpenAlex, Paper, "Stoicism")
                .authors(&["Dirk Baltzly"])
                .year(2018)
                .url("https://plato.stanford.edu/entries/stoicism/"),
            "enc:sep:stoicism".into(),
        ),
        (
            res(OpenAlex, Paper, "Stoicism").url("https://en.wikipedia.org/wiki/Stoicism"),
            "enc:wikipedia:en:stoicism".into(),
        ),
        // An encyclopedia's own hit keeps its source even with another encyclopedia's URL.
        (
            res(Iep, Encyclopedia, "Stoicism").url("https://plato.stanford.edu/entries/stoicism/"),
            "enc:iep:stoicism".into(),
        ),
    ];
    for (r, key) in table {
        assert_eq!(dedupe_key(&r), key, "{r:?}");
    }
    // SEP and IEP entries of the same name get different keys on purpose.
    assert_ne!(
        dedupe_key(
            &res(Sep, Encyclopedia, "Stoicism").url("https://plato.stanford.edu/entries/stoicism/")
        ),
        dedupe_key(&res(Iep, Encyclopedia, "Stoicism").url("https://iep.utm.edu/stoicism/")),
    );
}

#[test]
fn doi_dedupe_merges_across_sources_with_field_precedence() {
    let openalex = res(
        OpenAlex,
        Paper,
        "The nature of procrastination: a meta-analytic and theoretical review of quintessential self-regulatory failure",
    )
    .authors(&["Piers Steel"])
    .year(2007)
    .doi(&format!("https://doi.org/{STEEL}"))
    .citations(4000)
    .oa("https://oa.example/steel.pdf")
    .snippet("Procrastination is a prevalent and pernicious form of self-regulatory failure.")
    .venue("Psychological Bulletin")
    .url("https://openalex.org/W2104")
    .hit("procrastination", 2);
    let crossref = res(
        Crossref,
        Paper,
        "The Nature of Procrastination: A Meta-Analytic and Theoretical Review of Quintessential Self-Regulatory Failure",
    )
    .authors(&["Steel, Piers"])
    .year(2007)
    .doi(STEEL)
    .citations(3500)
    .url(&format!("https://doi.org/{STEEL}"))
    .hit("procrastination", 1);
    let s2 = res(SemanticScholar, Paper, "The nature of procrastination")
        .doi(&format!("DOI:{}", STEEL.to_uppercase()))
        .citations(5000)
        .snippet("S2 abstract")
        .hit("procrastination self-regulation", 4);
    let semantic = res(OpenAlexSemantic, Paper, "The nature of procrastination")
        .doi(&format!("http://dx.doi.org/{STEEL}"))
        .hit("why people delay", 1);
    let other = res(
        OpenAlex,
        Paper,
        "Procrastination and the priority of short-term mood repair",
    )
    .authors(&["Tice, Dianne"])
    .year(2013)
    .doi("10.1111/spc3.12011")
    .hit("procrastination", 3);
    let first_id = openalex.id;

    let out = dedupe(vec![openalex, crossref, s2, other, semantic]);
    assert_eq!(out.len(), 2, "{out:#?}");
    let merged = &out[0];
    let r = &merged.resource;
    assert_eq!(r.id, first_id, "the first appearance's id is kept");
    // Crossref: canonical bibliographic data.
    assert!(
        r.title
            .starts_with("The Nature of Procrastination: A Meta-Analytic"),
        "{}",
        r.title
    );
    assert_eq!(r.authors, ["Steel, Piers"]);
    assert_eq!(r.doi.as_deref(), Some(STEEL));
    assert_eq!(r.url, format!("https://doi.org/{STEEL}"));
    // Filled from the next source that has it.
    assert_eq!(r.venue.as_deref(), Some("Psychological Bulletin"));
    assert_eq!(r.year, Some(2007));
    // OpenAlex: citations, OA URL and abstract.
    assert_eq!(r.citations, Some(4000));
    assert_eq!(r.oa_url.as_deref(), Some("https://oa.example/steel.pdf"));
    assert!(
        r.snippet
            .as_deref()
            .is_some_and(|s| s.starts_with("Procrastination is"))
    );
    // Every list the resource appeared in, in order of first appearance.
    assert_eq!(
        merged.ranks,
        vec![
            (OpenAlex, "procrastination".to_owned(), 2),
            (Crossref, "procrastination".to_owned(), 1),
            (
                SemanticScholar,
                "procrastination self-regulation".to_owned(),
                4
            ),
            (OpenAlexSemantic, "why people delay".to_owned(), 1),
        ]
    );
    assert_eq!(r.hits.len(), 4);
    assert_eq!(
        out[1].resource.title,
        "Procrastination and the priority of short-term mood repair"
    );
}

/// `(a, b, merged?)`: edition duplicates and source overlaps collapse; different works stay apart.
#[test]
fn edition_dedupe_table() {
    let ol = |t: &str, a: &str, y: i32| res(OpenLibrary, Book, t).authors(&[a]).year(y);
    let oa = |t: &str, a: &str, y: i32| res(OpenAlex, Book, t).authors(&[a]).year(y);
    // Crossref's native ID is the DOI, so two Crossref records are two distinct hits.
    let cr = |t: &str, a: &str, y: i32, doi: &str| {
        res(Crossref, Paper, t)
            .authors(&[a])
            .year(y)
            .doi(doi)
            .native(doi)
    };
    let table: Vec<(&str, Resource, Resource, bool)> = vec![
        (
            "article and year +1",
            ol("The Republic", "Plato", 1991),
            oa("Republic", "Plato", 1992),
            true,
        ),
        (
            "subtitle and inverted name",
            ol("Meditations: A New Translation", "Marcus Aurelius", 2002),
            oa("Meditations", "Aurelius, Marcus", 2002),
            true,
        ),
        (
            "punctuation",
            ol("Thinking, Fast and Slow", "Daniel Kahneman", 2011),
            oa("Thinking Fast and Slow", "Kahneman, Daniel", 2011),
            true,
        ),
        (
            "ampersand",
            ol("Pride & Prejudice", "Jane Austen", 1813),
            oa("Pride and Prejudice", "Austen, Jane", 1813),
            true,
        ),
        (
            "diacritics",
            ol("Über die Freiheit", "John Stuart Mill", 1859),
            oa("Uber die Freiheit", "Mill, J. S.", 1860),
            true,
        ),
        (
            "typo (Jaro-Winkler)",
            ol("The Procrastination Equation", "Piers Steel", 2011),
            oa("The Procrastinaton Equation", "Steel, Piers", 2010),
            true,
        ),
        (
            "Crossref edition duplicates with different DOIs",
            cr(
                "The Oxford Handbook of Free Will",
                "Robert Kane",
                2011,
                "10.1093/oxfordhb/9780195399691.001.0001",
            ),
            cr(
                "The Oxford Handbook of Free Will",
                "Kane, Robert",
                2012,
                "10.1093/oxfordhb/9780195399691.013.0001",
            ),
            true,
        ),
        (
            "DOI and no DOI",
            cr(
                "Akrasia and Self-Control",
                "Alfred Mele",
                1987,
                "10.2307/2185249",
            ),
            ol("Akrasia and self control", "Mele, Alfred R.", 1987),
            true,
        ),
        (
            "years two apart",
            ol("The Republic", "Plato", 1991),
            oa("The Republic", "Plato", 1993),
            false,
        ),
        (
            "other author",
            ol("The Republic", "Plato", 1991),
            oa("The Republic", "Cicero", 1991),
            false,
        ),
        (
            "other work",
            ol("Being and Time", "Martin Heidegger", 1962),
            oa("Being and Nothingness", "Jean-Paul Sartre", 1962),
            false,
        ),
        (
            "same author and year, other title",
            ol("The Problem of Pain", "C. S. Lewis", 1940),
            oa("The Screwtape Letters", "Lewis, C. S.", 1940),
            false,
        ),
        (
            "different DOIs, different works",
            cr("On Liberty", "Mill", 1859, "10.1/a"),
            cr("Utilitarianism", "Mill", 1859, "10.1/b"),
            false,
        ),
        (
            "one year missing",
            ol("The Republic", "Plato", 1991),
            res(OpenAlex, Book, "The Republic").authors(&["Plato"]),
            false,
        ),
        (
            "no author on either side (fuzzy pass needs a surname)",
            res(OpenLibrary, Book, "Stoicism").year(2000),
            res(OpenAlex, Book, "Stoicism").year(2001),
            false,
        ),
        (
            "Medline author form",
            oa("The Nature of Procrastination", "Piers Steel", 2007),
            res(SemanticScholar, Paper, "The nature of procrastination")
                .authors(&["Steel P"])
                .year(2007),
            true,
        ),
        (
            "volume number written two ways",
            ol("Collected Works, Volume II", "John Stuart Mill", 1963),
            oa("Collected Works, Volume 2", "Mill, John Stuart", 1963),
            true,
        ),
        (
            "volumes with different DOIs are different works",
            cr(
                "Collected Works, Volume 2",
                "John Stuart Mill",
                1963,
                "10.3138/9781442656543",
            ),
            cr(
                "Collected Works, Volume 3",
                "John Stuart Mill",
                1963,
                "10.3138/9781442656550",
            ),
            false,
        ),
        (
            "volume numbers after the subtitle colon",
            cr("Collected Works: Volume II", "Mill", 1963, "10.1/v2"),
            cr("Collected Works: Volume III", "Mill", 1963, "10.1/v3"),
            false,
        ),
        (
            "generic titles with different DOIs",
            cr(
                "Introduction",
                "Robert Kane",
                2011,
                "10.1093/oxfordhb/9780195399691.003.0001",
            ),
            cr(
                "Introduction",
                "Kane, Robert",
                2011,
                "10.1093/oxfordhb/9780195399691.003.0002",
            ),
            false,
        ),
        (
            "generic heads are not cut at the colon",
            ol("Introduction: The Problem of Evil", "Robert Kane", 2011),
            oa("Introduction: The Nature of Mind", "Kane, Robert", 2011),
            false,
        ),
        (
            "author-name heads name the author, not the work",
            ol("Kant: Critique of Pure Reason", "Immanuel Kant", 1998),
            oa(
                "Kant: Groundwork of the Metaphysics of Morals",
                "Kant, Immanuel",
                1998,
            ),
            false,
        ),
        (
            "author-name head dropped",
            ol("Kant: Critique of Pure Reason", "Immanuel Kant", 1998),
            oa("Critique of Pure Reason", "Kant, Immanuel", 1999),
            true,
        ),
        (
            "volumes without DOIs, numbers after the subtitle colon (exact keys differ too)",
            ol("Capital: Volume I", "Karl Marx", 1992),
            ol("Capital: Volume II", "Karl Marx", 1992),
            false,
        ),
        (
            "the same volume without DOIs, numbered two ways",
            ol("Capital: Volume I", "Karl Marx", 1992),
            oa("Capital: Volume 1", "Marx, Karl", 1992),
            true,
        ),
        (
            "distinct DOIs whose titles differ only after the colon",
            cr(
                "Moral Luck: A Defense",
                "Jane Doe",
                2015,
                "10.1111/phpr.11111",
            ),
            cr(
                "Moral Luck: Replies to My Critics",
                "Doe, Jane",
                2015,
                "10.1111/phpr.22222",
            ),
            false,
        ),
        (
            "no DOI on one side: the subtitle is not compared",
            cr(
                "Moral Luck: A Defense",
                "Jane Doe",
                2015,
                "10.1111/phpr.11111",
            ),
            ol("Moral Luck", "Doe, Jane", 2015),
            true,
        ),
    ];
    for (name, a, b, merged) in table {
        let out = dedupe(vec![a.clone(), b.clone()]);
        assert_eq!(out.len(), if merged { 1 } else { 2 }, "{name}: {out:#?}");
        if merged {
            assert_eq!(out[0].resource.id, a.id, "{name}: keeps the first id");
            assert_eq!(out[0].resource.hits.len(), 2, "{name}");
        }
        // Order does not change the outcome.
        let rev = dedupe(vec![b, a]);
        assert_eq!(rev.len(), out.len(), "{name} (reversed)");
    }
}

#[test]
fn encyclopedia_entries_are_never_merged_across_sources_or_fuzzily() {
    let sep = res(Sep, Encyclopedia, "Stoicism")
        .authors(&["Dirk Baltzly"])
        .url("https://plato.stanford.edu/entries/stoicism/")
        .snippet("Stoicism was one of the new philosophical movements of the Hellenistic period.")
        .hit("stoicism", 1);
    let iep = res(Iep, Encyclopedia, "Stoicism")
        .url("https://iep.utm.edu/stoicism/")
        .hit("stoicism", 1);
    let wiki = res(Wikipedia, Encyclopedia, "Stoicism")
        .url("https://en.wikipedia.org/wiki/Stoicism")
        .hit("stoicism", 1);
    let book = res(OpenLibrary, Book, "Stoicism")
        .authors(&["John Sellars"])
        .year(2006)
        .hit("stoicism", 1);
    let book_again = res(OpenAlex, Book, "Stoicism")
        .authors(&["Sellars, John"])
        .year(2006)
        .hit("stoicism", 5);
    let sep_other_query = res(Sep, Encyclopedia, "Stoicism")
        .url("https://plato.stanford.edu/entries/stoicism/")
        .hit("stoic ethics", 3);
    let sep_same_list_again = res(Sep, Encyclopedia, "Stoicism")
        .url("https://plato.stanford.edu/entries/stoicism/")
        .hit("stoicism", 2);
    // Two SEP entries with near-identical titles by the same author: never fuzzily merged.
    let sep_a = res(Sep, Encyclopedia, "Divine Freedom")
        .authors(&["Kevin Timpe"])
        .url("https://plato.stanford.edu/entries/divine-freedom/");
    let sep_b = res(Sep, Encyclopedia, "Divine Freedoms")
        .authors(&["Kevin Timpe"])
        .url("https://plato.stanford.edu/entries/divine-freedoms/");
    let (sep_id, iep_id, wiki_id, book_id) = (sep.id, iep.id, wiki.id, book.id);

    let out = dedupe(vec![
        sep,
        iep,
        wiki,
        book,
        book_again,
        sep_other_query,
        sep_same_list_again,
        sep_a,
        sep_b,
    ]);
    let ids: Vec<_> = out.iter().map(|c| c.resource.id).collect();
    assert_eq!(out.len(), 6, "{out:#?}");
    assert_eq!(
        &ids[..4],
        &[sep_id, iep_id, wiki_id, book_id],
        "first-appearance order"
    );
    assert_eq!(
        out[0].ranks,
        vec![
            (Sep, "stoicism".to_owned(), 1),
            (Sep, "stoic ethics".to_owned(), 3)
        ],
        "one entry per list, at its best rank"
    );
    assert_eq!(
        out[0].resource.snippet.as_deref().map(|s| s.len() <= 300),
        Some(true)
    );
    assert_eq!(
        out[3].ranks,
        vec![
            (OpenLibrary, "stoicism".to_owned(), 1),
            (OpenAlex, "stoicism".to_owned(), 5)
        ]
    );
    assert_eq!(out[4].resource.title, "Divine Freedom");
    assert_eq!(out[5].resource.title, "Divine Freedoms");
}

#[test]
fn duplicate_hits_in_one_list_keep_the_best_rank() {
    let a = res(OpenAlex, Paper, "Akrasia")
        .authors(&["Mele"])
        .year(1987)
        .native("W1")
        .hit("akrasia", 4);
    let b = res(OpenAlex, Paper, "Akrasia")
        .authors(&["Mele"])
        .year(1987)
        .native("W1")
        .hit("akrasia", 2);
    let out = dedupe(vec![a, b]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].ranks, vec![(OpenAlex, "akrasia".to_owned(), 2)]);
    assert_eq!(out[0].resource.hits.len(), 1);
    assert_eq!(out[0].resource.hits[0].rank, 2);
}

#[test]
fn empty_input() {
    assert!(dedupe(Vec::new()).is_empty());
}

/// The candidates as sets of hit native IDs.
fn partition(out: &[Candidate]) -> BTreeSet<BTreeSet<String>> {
    out.iter()
        .map(|c| {
            c.resource
                .hits
                .iter()
                .map(|h| h.native_id.clone())
                .collect()
        })
        .collect()
}

const PERMUTATIONS_OF_3: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

/// Every permutation of `items` gives the same candidates (by hits); each candidate keeps the ID of its first
/// appearance and the candidates come in order of first appearance.
fn assert_order_independent(name: &str, items: [Resource; 3]) -> BTreeSet<BTreeSet<String>> {
    let expected = partition(&dedupe(items.to_vec()));
    for perm in PERMUTATIONS_OF_3 {
        let input: Vec<Resource> = perm.iter().map(|&i| items[i].clone()).collect();
        let out = dedupe(input.clone());
        assert_eq!(partition(&out), expected, "{name}: permutation {perm:?}");
        let firsts: Vec<usize> = out
            .iter()
            .map(|c| {
                input
                    .iter()
                    .position(|r| r.id == c.resource.id)
                    .expect("the candidate ID is a member's")
            })
            .collect();
        assert!(
            firsts.windows(2).all(|w| w[0] < w[1]),
            "{name}: order of first appearance"
        );
        for (c, &first) in out.iter().zip(&firsts) {
            let earliest = input
                .iter()
                .position(|r| {
                    c.resource
                        .hits
                        .iter()
                        .any(|h| h.native_id == r.hits[0].native_id)
                })
                .expect("a member");
            assert_eq!(first, earliest, "{name}: the ID of the first appearance");
        }
    }
    expected
}

#[test]
fn fuzzy_pass_does_not_depend_on_arrival_order() {
    let set = |groups: &[&[&str]]| -> BTreeSet<BTreeSet<String>> {
        groups
            .iter()
            .map(|g| g.iter().map(|s| (*s).to_owned()).collect())
            .collect()
    };
    // Editions one year apart each: 2010 and 2012 are two years apart, so they never share a candidate.
    let ed = |y: i32| {
        res(OpenAlex, Book, "The Procrastination Equation")
            .authors(&["Piers Steel"])
            .year(y)
            .native(&format!("W{y}"))
    };
    let got = assert_order_independent("year chain", [ed(2010), ed(2011), ed(2012)]);
    assert_eq!(got, set(&[&["W2010", "W2011"], &["W2012"]]));

    // A DOI-less "Introduction" cannot bridge two chapters with distinct DOIs.
    let ch = |doi: Option<&str>, n: &str| {
        let r = res(Crossref, Paper, "Introduction")
            .authors(&["Robert Kane"])
            .year(2011)
            .native(n);
        match doi {
            Some(d) => r.doi(d),
            None => r,
        }
    };
    let got = assert_order_independent(
        "generic bridge",
        [
            ch(Some("10.1093/oxfordhb/9780195399691.003.0001"), "a"),
            ch(None, "bridge"),
            ch(Some("10.1093/oxfordhb/9780195399691.003.0002"), "c"),
        ],
    );
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got.iter().all(|g| !(g.contains("a") && g.contains("c"))),
        "{got:?}"
    );

    // A record without a year joins neither dated record; the two dated ones merge.
    let undated = res(OpenLibrary, Book, "The Republic")
        .authors(&["Plato"])
        .native("undated");
    let got = assert_order_independent(
        "undated",
        [
            res(OpenLibrary, Book, "The Republic")
                .authors(&["Plato"])
                .year(1991)
                .native("ol"),
            undated,
            res(OpenAlex, Book, "Republic")
                .authors(&["Plato"])
                .year(1992)
                .native("oa"),
        ],
    );
    assert_eq!(got, set(&[&["ol", "oa"], &["undated"]]));
}

#[test]
fn merged_fields_do_not_depend_on_arrival_order() {
    // Open Library and Gutenberg have equal precedence: the member with the smaller exact key wins, whatever arrived
    // first, so the merged resource (and the store key computed from it) is stable.
    let ol = res(OpenLibrary, Book, "The Republic")
        .authors(&["Plato"])
        .year(1991)
        .native("OL1W");
    let gut = res(SourceId::Gutenberg, Book, "Republic")
        .authors(&["Plato"])
        .year(1992)
        .native("1497");
    let a = dedupe(vec![ol.clone(), gut.clone()]);
    let b = dedupe(vec![gut.clone(), ol.clone()]);
    assert_eq!((a.len(), b.len()), (1, 1));
    let (ra, rb) = (&a[0].resource, &b[0].resource);
    assert_eq!(ra.id, ol.id, "first appearance");
    assert_eq!(rb.id, gut.id, "first appearance");
    assert_eq!(
        (&ra.title, ra.year),
        (&"The Republic".to_owned(), Some(1991))
    );
    assert_eq!((&rb.title, rb.year), (&ra.title, ra.year));
    assert_eq!(dedupe_key(ra), dedupe_key(rb));
}

#[test]
fn index_records_of_encyclopedia_entries_merge_with_the_entry() {
    let sep = res(Sep, Encyclopedia, "Stoicism")
        .authors(&["Dirk Baltzly"])
        .url("https://plato.stanford.edu/entries/stoicism/")
        .snippet("Stoicism was one of the new philosophical movements of the Hellenistic period.")
        .hit("stoicism", 2);
    let mag = res(OpenAlex, Paper, "Stoicism")
        .authors(&["Baltzly, Dirk"])
        .year(2018)
        .citations(40)
        .url("https://plato.stanford.edu/entries/stoicism/")
        .hit("stoicism", 1);
    let wiki = res(Wikipedia, Encyclopedia, "Stoicism")
        .url("https://en.wikipedia.org/wiki/Stoicism")
        .hit("stoicism", 1);
    let iep = res(Iep, Encyclopedia, "Stoicism")
        .url("https://iep.utm.edu/stoicism/")
        .hit("stoicism", 1);
    let (mag_id, wiki_id, iep_id) = (mag.id, wiki.id, iep.id);
    let out = dedupe(vec![mag, wiki, sep, iep]);
    assert_eq!(out.len(), 3, "{out:#?}");
    let ids: Vec<_> = out.iter().map(|c| c.resource.id).collect();
    assert_eq!(ids, [mag_id, wiki_id, iep_id]);
    let merged = &out[0].resource;
    // The encyclopedia for its own entries; OpenAlex still gives the citations.
    assert_eq!(merged.kind, Encyclopedia);
    assert_eq!(merged.authors, ["Dirk Baltzly"]);
    assert_eq!(merged.citations, Some(40));
    assert!(
        merged
            .snippet
            .as_deref()
            .is_some_and(|s| s.starts_with("Stoicism was"))
    );
    assert_eq!(
        out[0].ranks,
        vec![
            (OpenAlex, "stoicism".to_owned(), 1),
            (Sep, "stoicism".to_owned(), 2)
        ]
    );
}

#[test]
fn merged_dois_are_canonical() {
    // A single member's DOI is normalized too.
    let s2 = res(SemanticScholar, Paper, "The nature of procrastination")
        .doi(&format!("DOI:{}", STEEL.to_uppercase()));
    assert_eq!(dedupe(vec![s2])[0].resource.doi.as_deref(), Some(STEEL));
    let url_only = res(Crossref, Paper, "Anything").url("https://doi.org/10.1/ABC");
    assert_eq!(
        dedupe(vec![url_only])[0].resource.doi.as_deref(),
        Some("10.1/abc"),
        "taken from a doi.org URL"
    );
    let junk = res(OpenAlex, Paper, "Anything").doi("n/a");
    assert_eq!(
        dedupe(vec![junk])[0].resource.doi.as_deref(),
        Some("n/a"),
        "kept when nothing parses"
    );
    // Two members: a valid DOI anywhere beats an invalid one of higher precedence.
    let cr = res(Crossref, Paper, "Akrasia")
        .authors(&["Mele"])
        .year(1987)
        .doi("n/a");
    let oa = res(OpenAlex, Paper, "Akrasia")
        .authors(&["Mele"])
        .year(1987)
        .doi("https://doi.org/10.2307/2185249");
    let out = dedupe(vec![cr, oa]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].resource.doi.as_deref(), Some("10.2307/2185249"));
}

fn arb_resource() -> impl Strategy<Value = Resource> {
    let titles = prop::sample::select(vec![
        "The Republic",
        "Republic",
        "Meditations: A New Translation",
        "Meditations",
        "Stoicism",
        "On Liberty",
        "",
    ]);
    let authors = prop::sample::select(vec![
        "Plato",
        "Aurelius, Marcus",
        "Mill",
        "",
        "John Sellars",
    ]);
    let years = prop::option::of(1990i32..1994);
    let dois = prop::option::of(prop::sample::select(vec![
        "10.1/a",
        "https://doi.org/10.1/A",
        "10.1/b",
        "junk",
    ]));
    let sources = prop::sample::select(vec![OpenAlex, Crossref, OpenLibrary, Sep, Iep, Wikipedia]);
    let urls = prop::sample::select(vec![
        "",
        "https://plato.stanford.edu/entries/stoicism/",
        "https://iep.utm.edu/stoicism/",
        "https://openalex.org/W1",
    ]);
    (
        titles,
        authors,
        years,
        dois,
        sources,
        urls,
        1u32..6,
        prop::sample::select(vec!["q1", "q2"]),
    )
        .prop_map(|(t, a, y, d, s, u, rank, q)| {
            let kind = if matches!(s, Sep | Iep | Wikipedia) {
                Encyclopedia
            } else {
                Book
            };
            let mut r = res(s, kind, t).url(u).hit(q, rank);
            if !a.is_empty() {
                r = r.authors(&[a]);
            }
            r.year = y;
            // Encyclopedia entries carry no DOI (one shared DOI would legitimately merge them).
            if kind != Encyclopedia {
                r.doi = d.map(str::to_owned);
            }
            r
        })
}

proptest! {
    /// Every hit survives in exactly one candidate, equal keys always share a candidate, and each candidate's ranks
    /// hold one entry per (source, query) list at its best rank.
    #[test]
    fn dedupe_invariants(mut input in prop::collection::vec(arb_resource(), 0..24)) {
        for (i, r) in input.iter_mut().enumerate() {
            for h in &mut r.hits {
                h.native_id = format!("n{i}");
            }
        }
        let keys: Vec<String> = input.iter().map(dedupe_key).collect();
        let out = dedupe(input.clone());
        prop_assert!(out.len() <= input.len());

        let mut home: HashMap<String, usize> = HashMap::new();
        for (ci, c) in out.iter().enumerate() {
            for h in &c.resource.hits {
                prop_assert!(home.insert(h.native_id.clone(), ci).is_none(), "hit {} twice", h.native_id);
            }
            let mut lists = HashSet::new();
            for (s, q, rank) in &c.ranks {
                prop_assert!(lists.insert((*s, q.clone())), "list {s:?}/{q} twice");
                let best = c.resource.hits.iter().filter(|h| h.source == *s && &h.query == q).map(|h| h.rank).min();
                prop_assert_eq!(best, Some(*rank));
            }
            prop_assert_eq!(lists.len(), c.ranks.len());
        }
        prop_assert_eq!(home.len(), input.len(), "every input hit is kept");
        for i in 0..input.len() {
            for j in 0..i {
                if keys[i] == keys[j] {
                    prop_assert_eq!(home[&format!("n{i}")], home[&format!("n{j}")], "{}", keys[i]);
                }
            }
        }
        // Encyclopedia entries from different encyclopedias never share a candidate.
        for c in &out {
            let enc_sources: HashSet<SourceId> = c
                .resource
                .hits
                .iter()
                .map(|h: &SourceHit| h.source)
                .filter(|s| matches!(s, Sep | Iep | Wikipedia))
                .collect();
            prop_assert!(enc_sources.len() <= 1, "{c:#?}");
        }
    }

    /// Sources race, so the same hits arrive in any order: the candidates (as sets of hits) never depend on it, and
    /// each candidate keeps the ID of its first appearance, in order of first appearance.
    #[test]
    fn dedupe_does_not_depend_on_input_order(
        mut input in prop::collection::vec(arb_resource(), 0..24),
        shuffle in prop::collection::vec(any::<u32>(), 24),
    ) {
        for (i, r) in input.iter_mut().enumerate() {
            for h in &mut r.hits {
                h.native_id = format!("n{i}");
            }
        }
        let mut perm: Vec<usize> = (0..input.len()).collect();
        perm.sort_by_key(|&i| (shuffle[i], i));
        let shuffled: Vec<Resource> = perm.iter().map(|&i| input[i].clone()).collect();
        let a = dedupe(input.clone());
        let b = dedupe(shuffled.clone());
        prop_assert_eq!(partition(&a), partition(&b));
        for (out, arrived) in [(&a, &input), (&b, &shuffled)] {
            let mut last = None;
            for c in out {
                let first = arrived
                    .iter()
                    .position(|r| c.resource.hits.iter().any(|h| h.native_id == r.hits[0].native_id));
                prop_assert_eq!(first.map(|i| arrived[i].id), Some(c.resource.id));
                prop_assert!(first > last, "order of first appearance");
                last = first;
            }
        }
    }
}
