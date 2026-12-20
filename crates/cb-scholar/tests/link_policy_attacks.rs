//! Adversarial review of the further-reading link policy (`cb_scholar::links`, defined in `cb_types::links`).
//! Every case here is a URL a source (or a tampered record) could hand us; none may open anything but a trusted
//! scholarly page or an open-repository PDF/HTML copy.

use cb_scholar::links::{LinkKind, SafeLink, SourceLinks, is_safe_url, library_search, recheck, resolve_links};
use cb_types::ids::ResourceId;
use cb_types::resource::{Resource, ResourceKind};

fn res(kind: ResourceKind, url: &str, doi: Option<&str>, oa: Option<&str>) -> Resource {
    Resource {
        id: ResourceId::new(),
        kind,
        title: "Akrasia".into(),
        authors: vec!["A. Author".into()],
        year: None,
        venue: None,
        doi: doi.map(Into::into),
        url: url.into(),
        oa_url: oa.map(Into::into),
        snippet: None,
        citations: None,
        hits: Vec::new(),
    }
}

/// URLs that must be refused both as a primary page and as a free copy.
const REFUSED: &[&str] = &[
    // Host spelling tricks.
    "https://PLATO.STANFORD.EDU.evil.com/entries/x/",
    "https://evil.wikipedia.org.attacker.net/wiki/X",
    "https://notwikipedia.org/wiki/X",
    "https://wikipedia.org-evil.com/wiki/X",
    "https://evil.com#@plato.stanford.edu/entries/x/",
    "https://evil.com?@plato.stanford.edu/entries/x/",
    "https://evil.com%2F@plato.stanford.edu/entries/x/",
    "https://plato.stanford.edu%40evil.com/entries/x/",
    "https://plato.stanford.edu%2eevil.com/entries/x/",
    "https://plato.stanford.edu\u{3002}evil.com/entries/x/",
    "https://evil\u{ff0e}com/entries/x/",
    "https://wikiped\u{0456}a.org/wiki/X",
    // Backslashes and scheme confusion.
    "https:\\\\evil.com/",
    "https:/\\evil.com/",
    "https:evil.com/",
    "https:/plato.stanford.edu/entries/x/",
    "\u{feff}https://evil.com/",
    "jAvAsCrIpT:alert(1)",
    "ftp://plato.stanford.edu/entries/x/",
    // IP literals in every spelling.
    "https://2130706433/",
    "https://0177.0.0.1/",
    "https://0x7f000001/",
    "https://127.1/",
    "https://[::ffff:7f00:1]/",
    "https://[0:0:0:0:0:0:0:1]/",
    "https://\u{2460}\u{2461}\u{2466}.0.0.1/",
    // Subdomains of trusted operators that are not the trusted service (user uploads, raw file nodes, web archive).
    "https://sandbox.zenodo.org/records/1",
    "https://web.archive.org/details/x",
    "https://web.archive.org/web/2020/https://evil.com/x.exe",
    "https://ia800100.us.archive.org/details/x",
    "https://scholar.archive.org/details/x",
    "https://evil.cambridge.org/core/x",
    "https://lists.jstor.org/stable/1",
    // Redirectors on trusted hosts.
    "https://philpapers.org/go.pl?id=SMIA-2",
    "https://philpapers.org/go.pl?aid=SMIA-2&u=x",
    "https://philpapers.org/rec/X?redir=%2F%2Fevil.com",
    "https://onlinelibrary.wiley.com/action/cookieAbsent?redirectUri=%252F%252Fevil.com",
    "https://www.tandfonline.com/servlet/linkout?suffix=x&dbid=16&doi=10.1/x",
    "https://academic.oup.com/x?returnUrl=evil.com",
    "https://openlibrary.org/account/login?redir_to=evil.com",
    "https://iep.utm.edu/wp-login.php?redirect_to=https%253A%252F%252Fevil.com",
    "https://muse.jhu.edu/x?callback=https%253A%252F%252Fevil.com",
    "https://www.jstor.org/action/redirectToExternal?x=1",
    "https://openlibrary.org/goto/amazon",
    "https://en.wikipedia.org/wiki/Special:Search?search=google%3Aevil&go=Go",
    "https://en.wikipedia.org/wiki/Special:GoToInterwiki/google:evil.com",
    "https://en.wikipedia.org/wiki/special:redirect/file/X.svg",
    "https://en.wikipedia.org/wiki/Special%3AFilePath/X.pdf",
    "https://en.wikipedia.org/w/index.php?title=MediaWiki:Common.js&action=raw",
    "https://en.wikipedia.org/wiki/MediaWiki:Common.js?action=raw&ctype=text/javascript",
    "https://en.wikipedia.org/wiki/X?action=raw",
    "https://archive.org/details/%2e%2e/download/x/x.exe",
    "https://archive.org/details/x/../../download/x/x.pdf",
    "https://doi.org/10.1/../../evil",
    "https://doi.org/10.1/x?u=%68ttps://evil.com",
    // Downloads: executables hidden behind encodings, NULs, queries and extension-less file endpoints.
    "https://zenodo.org/records/1/files/setup.exe?download=1",
    "https://zenodo.org/records/1/files/setup.EXE#x.pdf",
    "https://zenodo.org/records/1/files/setup.exe%00.pdf",
    "https://zenodo.org/records/1/files/setup.exe%2500.pdf",
    "https://zenodo.org/records/1/files/setup.exe%3F.pdf",
    "https://zenodo.org/records/1/files/setup.exe%09",
    "https://zenodo.org/records/1/files/setup.ex%2565",
    "https://zenodo.org/records/1/files/setup",
    "https://zenodo.org/records/1/files/help.chm",
    "https://zenodo.org/records/1/files/shortcut.url",
    "https://zenodo.org/records/1/files/x.appref-ms",
    "https://zenodo.org/api/records/1/files/x/content",
    "https://osf.io/abc12/download",
    "https://osf.io/download/abc12/",
    "https://osf.io/abc12/?action=download",
    "https://iep.utm.edu/akrasia/?s=https%3A%2F%2Fevil.com",
    "https://zenodo.org/records/1/files/x.svg",
    "https://zenodo.org/records/1/files/paper.pdf.lnk",
    "https://www.gutenberg.org/cache/epub/1/pg1.epub?setup.exe",
    "https://hal.science/hal-01/file/x.zip?download=1",
    "https://europepmc.org/x?download=1",
];

#[test]
fn attack_urls_are_refused() {
    let mut leaked = Vec::new();
    for url in REFUSED {
        for free in [false, true] {
            if is_safe_url(url, free) {
                leaked.push(format!("{url} (free copy: {free})"));
            }
        }
    }
    assert!(leaked.is_empty(), "unsafe URLs passed the policy:\n{}", leaked.join("\n"));
    // Over the length cap, including when the excess hides in the query or fragment.
    for tail in ["/entries/", "/entries/x/?q=", "/entries/x/#"] {
        let long = format!("https://plato.stanford.edu{tail}{}", "a".repeat(2100));
        assert!(!is_safe_url(&long, false), "{tail}");
    }
}

/// Spellings that normalize onto the trusted host itself are harmless: either refused or opened at the real host.
#[test]
fn host_spellings_land_on_the_real_host_or_nowhere() {
    for raw in [
        "PLATO.STANFORD.EDU./entries/x/",
        "plato\u{ff0e}stanford\u{ff0e}edu/entries/x/",
        "plato\u{3002}stanford\u{3002}edu/entries/x/",
        "\u{ff50}lato.stanford.edu/entries/x/",
        "plato.stanford.edu\u{200b}/entries/x/",
    ] {
        let r = res(ResourceKind::Encyclopedia, &format!("https://{raw}"), None, None);
        if let Some(p) = resolve_links(&r).primary {
            assert!(p.url.starts_with("https://plato.stanford.edu/"), "{raw} -> {}", p.url);
            assert_eq!(p.host, "plato.stanford.edu");
        }
    }
    let padded = res(ResourceKind::Encyclopedia, " https://plato.stanford.edu/entries/x/ ", None, None);
    assert_eq!(resolve_links(&padded).primary.unwrap().url, "https://plato.stanford.edu/entries/x/");
}

/// Real shapes from docs/research/api-samples and the parsers keep working after tightening.
#[test]
fn real_source_urls_still_link() {
    for (url, free) in [
        ("https://plato.stanford.edu/entries/weakness-will/", false),
        ("https://plato.stanford.edu/archives/fall2024/entries/akrasia/", false),
        ("https://iep.utm.edu/weakness-of-will/", false),
        ("https://en.wikipedia.org/wiki/Procrastination", false),
        ("https://en.wikipedia.org/wiki/Akrasia#Plato", false),
        ("https://de.m.wikipedia.org/wiki/Prokrastination", false),
        ("https://en.wikipedia.org/wiki/Being_and_Time?oldid=123", false),
        ("https://en.wikiquote.org/wiki/Seneca_the_Younger", false),
        ("https://en.wikisource.org/wiki/Meditations", true),
        ("https://www.wikidata.org/wiki/Q2054", false),
        ("https://openlibrary.org/works/OL28774087W", false),
        ("https://openlibrary.org/books/OL1M", false),
        ("https://openlibrary.org/authors/OL1A", false),
        ("https://archive.org/details/meditations00marc", true),
        ("https://www.gutenberg.org/ebooks/2680", false),
        ("https://www.gutenberg.org/files/2680/2680-h/2680-h.htm", true),
        ("https://doi.org/10.3389/fpsyg.2014.00611", false),
        ("https://dx.doi.org/10.3389/fpsyg.2014.00611", false),
        ("https://www.frontiersin.org/articles/10.3389/fpsyg.2014.00611/pdf", true),
        ("https://www.escholarship.org/uc/item/5r26k54p.pdf;origin=repeccitec", true),
        ("https://zenodo.org/records/1", true),
        ("https://zenodo.org/records/1/files/paper.pdf?download=1", true),
        ("https://hal.science/hal-01234567/document", true),
        ("https://shs.hal.science/halshs-01234567", true),
        ("https://arxiv.org/abs/2605.11483v1", false),
        ("https://arxiv.org/pdf/2605.11483v1", true),
        ("https://europepmc.org/article/MED/123456", false),
        ("https://pmc.ncbi.nlm.nih.gov/articles/PMC123/", true),
        ("https://www.ncbi.nlm.nih.gov/pmc/articles/PMC123/", true),
        ("https://philpapers.org/rec/SMIA-2", false),
        ("https://philpapers.org/s/weakness%20of%20will", false),
        ("https://philarchive.org/rec/SMIA-2", true),
        ("https://philarchive.org/archive/SMIA-2", true),
        ("https://www.jstor.org/stable/2026756", false),
        ("https://doaj.org/article/abc123", false),
        ("https://osf.io/abc12/", true),
    ] {
        assert!(is_safe_url(url, free), "{url} (free copy: {free}) should link");
    }
}

#[test]
fn tampered_library_search_links_are_refused() {
    for url in [
        "https://philpapers.org/go.pl?id=X",
        "https://philpapers.org/rec/X",
        "https://openlibrary.org/works/OL1W",
        "https://openlibrary.org/account/login",
    ] {
        let host = url.split('/').nth(2).unwrap().to_owned();
        let l = SafeLink { url: url.into(), host, kind: LinkKind::LibrarySearch };
        assert_eq!(recheck(&l), None, "{url} as a library search");
    }
    let r = res(ResourceKind::Paper, "", None, None);
    let s = library_search(&r).unwrap();
    assert_eq!(recheck(&s).as_deref(), Some("https://philpapers.org/s/Akrasia"));
    let mut b = res(ResourceKind::Book, "", None, None);
    b.title = "https://evil.com/setup.exe".into();
    assert_eq!(library_search(&b), None, "a URL-like title never becomes a search link");
}

#[test]
fn resources_with_only_unsafe_urls_get_no_links() {
    let r = res(
        ResourceKind::Paper,
        "https://philpapers.org/go.pl?id=SMIA-2",
        Some("10.1/x?url=https://evil.com"),
        Some("https://zenodo.org/records/1/files/setup"),
    );
    assert_eq!(resolve_links(&r), SourceLinks::default());
}
