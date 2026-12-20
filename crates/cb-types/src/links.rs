//! Link policy for further-reading sources: which link (if any) a source row may open, and how every URL is checked.
//!
//! Sources hand back URLs of every kind: entry pages, DOIs, OpenAlex entity IDs, repository PDFs on arbitrary hosts.
//! The app links to at most ONE primary page and ONE optional free copy per source, and only on a small allowlist of
//! well-known scholarly hosts ([`TRUSTED_HOSTS`]). Everything else gets no link; the UI may offer a catalog search we
//! build ourselves ([`library_search`]) instead. The same checks run when resources are handed to the UI
//! ([`resolve_links`]) and again right before a link is opened ([`recheck`]).
//!
//! Every URL must: parse; be https (http is upgraded only on trusted hosts); carry no userinfo, IP-literal host,
//! non-default port, punycode/IDN or non-ASCII host; be at most [`MAX_URL_LEN`] bytes; not end in a downloadable,
//! executable or archive extension; carry no redirect-style query parameter (`url=`, `next=`, ...) nor a URL as a
//! query value. `utm_*` tracking parameters are stripped. PDFs are allowed only as a free copy on an open repository.
//! Hosts match exactly (or with `www.`) unless an entry allows subdomains; most entries also limit paths to content
//! pages. Login/redirect endpoints (`go.pl`, `linkout`, `Special:` wiki pages) and raw-file endpoints whose file is
//! not a readable document (`/files/setup`, `?download=1`) are refused. Adversarial cases live in
//! `crates/cb-scholar/tests/link_policy_attacks.rs`.

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::resource::{Resource, ResourceKind};

/// Longest URL we will open.
pub const MAX_URL_LEN: usize = 2000;

/// What a link leads to (drives its label in the UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// An encyclopedia or catalog entry (SEP, IEP, Wikipedia, PhilPapers).
    Entry,
    /// A book's Open Library page.
    BookPage,
    /// A public-domain text to read online (Gutenberg, Internet Archive, Wikisource).
    ReadOnline,
    /// A paper's DOI or publisher landing page.
    PublisherPage,
    /// A free full text on an open repository.
    FreeCopy,
    /// A catalog search we built ourselves ("Find in library").
    LibrarySearch,
}

/// A checked, normalized https link on a trusted host.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SafeLink {
    /// Normalized https URL.
    pub url: String,
    /// Display domain, without a leading `www.` (`plato.stanford.edu`).
    pub host: String,
    pub kind: LinkKind,
}

/// The links of one source: never more than one primary and one free copy.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceLinks {
    pub primary: Option<SafeLink>,
    pub free_copy: Option<SafeLink>,
}

/// One allowlisted host. `host` matches exactly or with a `www.` prefix; only entries marked [`Trusted::subdomains`]
/// also match deeper subdomains (`en.wikipedia.org`), so user-upload sandboxes, raw file nodes and forgotten
/// subdomains of a trusted operator (`sandbox.zenodo.org`, `ia800.us.archive.org`, `web.archive.org`) never match.
/// The longest matching entry wins.
struct Trusted {
    host: &'static str,
    /// Allowed path prefixes; empty = any path.
    paths: &'static [&'static str],
    /// An open repository: may serve a free copy (PDFs included).
    open: bool,
    /// Label for a primary link on this host.
    kind: LinkKind,
    /// Any subdomain matches (language editions of a wiki, HAL portals).
    subdomains: bool,
    /// A MediaWiki site: article titles only (no `Special:`/`MediaWiki:` pages) and a fixed set of query keys.
    wiki: bool,
}

const fn t(host: &'static str, paths: &'static [&'static str], open: bool, kind: LinkKind) -> Trusted {
    Trusted { host, paths, open, kind, subdomains: false, wiki: false }
}

impl Trusted {
    const fn sub(mut self) -> Self {
        self.subdomains = true;
        self
    }
    const fn wiki(mut self) -> Self {
        self.wiki = true;
        self
    }
}

use LinkKind::{BookPage, Entry, PublisherPage, ReadOnline};

/// The allowlist. Untrusted hosts are never linked. Path prefixes keep links on content pages (entries, records,
/// item pages) and off the hosts' login, redirect and raw-download endpoints.
const TRUSTED_HOSTS: &[Trusted] = &[
    // Stanford Encyclopedia of Philosophy (entries live under /entries/; /archives/ holds dated editions).
    t("plato.stanford.edu", &["/entries/", "/archives/"], false, Entry),
    // Internet Encyclopedia of Philosophy.
    t("iep.utm.edu", &[], false, Entry),
    // Wikipedia, every language edition (and mobile hosts).
    t("wikipedia.org", &["/wiki/"], false, Entry).sub().wiki(),
    // Wikiquote (quote provenance pages).
    t("wikiquote.org", &["/wiki/"], false, Entry).sub().wiki(),
    // Wikidata entity pages (quote provenance); same operator and policy as Wikipedia.
    t("wikidata.org", &["/wiki/"], false, Entry).wiki(),
    // Wikisource: transcribed public-domain texts.
    t("wikisource.org", &["/wiki/"], true, ReadOnline).sub().wiki(),
    // Open Library work, edition and author pages, and our own catalog searches.
    t("openlibrary.org", &["/works/", "/books/", "/authors/", "/isbn/", "/subjects/", "/search"], false, BookPage),
    // Internet Archive: item pages on the main host only (never raw /download/ files or other subdomains).
    t("archive.org", &["/details/"], true, ReadOnline),
    // Project Gutenberg public-domain books (book pages, HTML/text editions).
    t("gutenberg.org", &["/ebooks/", "/files/", "/cache/epub/"], true, ReadOnline),
    // DOI resolver: forwards to the registered publisher page.
    t("doi.org", &["/10."], false, PublisherPage),
    t("dx.doi.org", &["/10."], false, PublisherPage),
    // PhilPapers index records and our own searches (never /go.pl, its outbound redirector).
    t("philpapers.org", &["/rec/", "/s/", "/archive/"], false, Entry),
    // PhilArchive: PhilPapers' open-access archive.
    t("philarchive.org", &["/rec/", "/archive/"], true, PublisherPage),
    // arXiv preprints (abstract pages, HTML and PDFs).
    t("arxiv.org", &["/abs/", "/pdf/", "/html/"], true, PublisherPage),
    // Europe PMC open biomedical literature.
    t("europepmc.org", &["/article/", "/abstract/"], true, PublisherPage),
    // PubMed Central (legacy path under www.ncbi.nlm.nih.gov/pmc/).
    t("ncbi.nlm.nih.gov", &["/pmc/"], true, PublisherPage),
    // PubMed Central (current host).
    t("pmc.ncbi.nlm.nih.gov", &["/articles/"], true, PublisherPage),
    // University of California open-access repository.
    t("escholarship.org", &["/uc/"], true, PublisherPage),
    // HAL French national open archive (and its institutional portals, e.g. shs.hal.science).
    t("hal.science", &[], true, PublisherPage).sub(),
    // Zenodo (CERN) research repository: record pages and their files (sandbox.zenodo.org is not matched).
    t("zenodo.org", &["/records/", "/record/"], true, PublisherPage),
    // OSF preprints (Center for Open Science).
    t("osf.io", &[], true, PublisherPage),
    // JSTOR stable pages.
    t("jstor.org", &["/stable/"], false, PublisherPage),
    // Project MUSE (Johns Hopkins).
    t("muse.jhu.edu", &[], false, PublisherPage),
    // Cambridge University Press / Cambridge Core.
    t("cambridge.org", &["/core/"], false, PublisherPage),
    // Oxford University Press journals.
    t("academic.oup.com", &[], false, PublisherPage),
    // Springer.
    t("link.springer.com", &[], false, PublisherPage),
    // Taylor & Francis.
    t("tandfonline.com", &["/doi/"], false, PublisherPage),
    // Wiley.
    t("onlinelibrary.wiley.com", &["/doi/"], false, PublisherPage),
    // University of Chicago Press journals.
    t("journals.uchicago.edu", &["/doi/"], false, PublisherPage),
    // Philosophy Documentation Center.
    t("pdcnet.org", &[], false, PublisherPage),
    // Frontiers: a fully open-access publisher.
    t("frontiersin.org", &["/articles/", "/journals/"], true, PublisherPage),
    // PLOS: a fully open-access publisher.
    t("journals.plos.org", &[], true, PublisherPage),
    // Directory of Open Access Journals article records.
    t("doaj.org", &["/article/", "/toc/"], false, PublisherPage),
];

/// Path endings that download or run something (checked on the last path segment, percent-decoded).
const BLOCKED_EXTENSIONS: &[&str] = &[
    ".exe", ".msi", ".msix", ".msixbundle", ".appx", ".appxbundle", ".msp", ".mst", ".bat", ".cmd", ".scr", ".pif",
    ".cpl", ".hta", ".lnk", ".url", ".website", ".reg", ".inf", ".scf", ".chm", ".application", ".appref-ms",
    ".gadget", ".diagcab", ".library-ms", ".search-ms", ".searchconnector-ms", ".settingcontent-ms", ".ps1",
    ".psm1", ".psd1", ".vbs", ".vbe", ".wsf", ".wsh", ".ws", ".js", ".jse", ".jar", ".jnlp", ".dll", ".sys",
    ".ocx", ".xll", ".xlam", ".iqy", ".slk", ".one", ".vhd", ".vhdx", ".apk", ".dmg", ".pkg", ".deb", ".rpm",
    ".sh", ".zip", ".rar", ".7z", ".gz", ".tgz", ".bz2", ".xz", ".tar", ".cab", ".iso", ".img", ".docm", ".dotm",
    ".xlsm", ".pptm",
];

/// Query keys used for (open) redirects; any URL carrying one is refused, whatever the host. Keys are compared
/// lowercased with `-`/`_` removed, exactly and (for [`REDIRECT_KEY_PARTS`]) as substrings.
const REDIRECT_KEYS: &[&str] = &[
    "u", "r", "to", "out", "link", "href", "dest", "goto", "next", "return", "continue", "go", "jump", "exit",
];
const REDIRECT_KEY_PARTS: &[&str] = &[
    "url", "uri", "redirect", "redir", "returnto", "target", "destination", "callback", "forward", "continue",
];

/// Path segments of login, outbound-redirect and tracking endpoints (lowercased, percent-decoded). Segments that
/// contain `redirect`/`redir`/`linkout` are refused too. Not applied to MediaWiki article titles.
const BLOCKED_SEGMENTS: &[&str] = &[
    "go", "go.pl", "goto", "out", "outlink", "outbound", "exit", "bounce", "jump", "click", "leave", "away", "login",
    "logout", "signin", "sign-in", "wp-login.php", "wp-admin", "linkout", "servlet",
];

/// Path segments of raw-file endpoints. Under one (or with a `download`-style query key) the last segment must name
/// a readable document, so extension-less or exotic downloads are never opened.
const DOWNLOAD_SEGMENTS: &[&str] =
    &["download", "downloads", "files", "file", "bitstream", "bitstreams", "attachment", "attachments", "raw"];
const DOWNLOAD_KEYS: &[&str] = &["download", "dl", "attachment", "raw"];
const READABLE_EXTENSIONS: &[&str] = &[".pdf", ".htm", ".html", ".txt", ".epub"];

/// Query keys allowed on MediaWiki article pages (permalinks and display options only; no `action=raw` etc.).
const WIKI_QUERY_KEYS: &[&str] = &["oldid", "curid", "uselang", "variant"];

/// What a URL is being checked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// A primary page: any trusted host, no PDFs.
    Primary,
    /// A free copy: open repositories only, PDFs allowed.
    FreeCopy,
    /// A catalog search we built: Open Library or PhilPapers only.
    Search,
}

fn trusted_for(host: &str) -> Option<&'static Trusted> {
    TRUSTED_HOSTS
        .iter()
        .filter(|t| {
            host == t.host
                || host.strip_prefix("www.") == Some(t.host)
                || (t.subdomains && host.strip_suffix(t.host).is_some_and(|rest| rest.ends_with('.')))
        })
        .max_by_key(|t| t.host.len())
}

/// Minimal percent-decoding (invalid escapes are kept as-is); bytes that are not UTF-8 become U+FFFD.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode2_lower(s: &str) -> String {
    percent_decode(&percent_decode(s)).to_ascii_lowercase()
}

fn has_blocked_extension(s: &str) -> bool {
    // Decode twice ("%252Eexe"). Any control character (NUL, tab...) counts as blocked: servers and file systems
    // truncate or strip them ("setup.exe%00.pdf"). Every piece before a `?`, `#`, `;` or `:` is checked too, for
    // servers that decode `%3F`/`%23` or drop `;params` and NTFS streams ("setup.exe%3F.pdf"), ignoring trailing
    // dots, spaces and slashes that some servers drop.
    let d = decode2_lower(s);
    if d.chars().any(char::is_control) {
        return true;
    }
    d.split(['?', '#', ';', ':']).any(|piece| {
        let piece = piece.trim_end_matches(['.', ' ', '/']);
        let last = piece.rsplit('/').next().unwrap_or("").trim_end_matches(['.', ' ']);
        BLOCKED_EXTENSIONS.iter().any(|e| piece.ends_with(e) || last.ends_with(e))
    })
}

/// Lowercased, percent-decoded path segments.
fn decoded_segments(u: &Url) -> Vec<String> {
    u.path_segments().map(|segs| segs.map(decode2_lower).collect()).unwrap_or_default()
}

/// Login, outbound-redirect and wiki special pages.
fn has_blocked_segment(segs: &[String], wiki: bool) -> bool {
    segs.iter().any(|s| {
        if wiki {
            s.starts_with("special:") || s.starts_with("mediawiki:")
        } else {
            BLOCKED_SEGMENTS.contains(&s.as_str()) || s.contains("redir") || s.contains("linkout")
        }
    })
}

/// A raw-file endpoint (`/files/`, `/download`, `?download=1`) whose last segment is not a readable document.
fn is_opaque_download(u: &Url, segs: &[String], download_key: bool) -> bool {
    if !download_key && !segs.iter().any(|s| DOWNLOAD_SEGMENTS.contains(&s.as_str())) {
        return false;
    }
    let last = segs.iter().rev().find(|s| !s.is_empty()).map(String::as_str).unwrap_or("");
    let last = last.split(';').next().unwrap_or("");
    !(READABLE_EXTENSIONS.iter().any(|e| last.ends_with(e)) || looks_like_pdf(u))
}

fn looks_like_pdf(u: &Url) -> bool {
    let Some(segs) = u.path_segments() else { return false };
    let segs: Vec<String> = segs.map(|s| percent_decode(s).to_ascii_lowercase()).collect();
    let last = segs.iter().rev().find(|s| !s.is_empty()).map(String::as_str).unwrap_or("");
    let last = last.split(';').next().unwrap_or("");
    last.ends_with(".pdf") || segs.iter().any(|s| matches!(s.as_str(), "pdf" | "epdf" | "pdfdirect" | "pdfft"))
}

fn valid_domain(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host.is_ascii()
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with("xn--")
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

/// The whole policy for one URL. Returns the normalized URL and its trusted-host entry.
fn check(raw: &str, purpose: Use) -> Option<(Url, &'static Trusted)> {
    let raw = raw.trim();
    if raw.is_empty()
        || raw.len() > MAX_URL_LEN
        || raw.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    // Only absolute http(s) URLs; javascript:, data:, file: and relative/scheme-relative inputs are refused here.
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return None;
    }
    let mut u = Url::parse(raw).ok()?;
    if !matches!(u.scheme(), "https" | "http") {
        return None;
    }
    if !u.username().is_empty() || u.password().is_some() || u.port().is_some() {
        return None;
    }
    let host = match u.host()? {
        Host::Domain(d) => d.to_owned(),
        Host::Ipv4(_) | Host::Ipv6(_) => return None,
    };
    if !valid_domain(&host) {
        return None;
    }
    let trusted = trusted_for(&host)?;
    if !trusted.paths.is_empty() && !trusted.paths.iter().any(|p| u.path().starts_with(p)) {
        return None;
    }
    match purpose {
        Use::Primary => {}
        Use::FreeCopy if trusted.open => {}
        Use::FreeCopy => return None,
        // Only the two search pages we build ourselves.
        Use::Search if trusted.host == "openlibrary.org" && u.path() == "/search" => {}
        Use::Search if trusted.host == "philpapers.org" && u.path().starts_with("/s/") => {}
        Use::Search => return None,
    }
    // Upgrade http only now that the host is known to be trusted.
    if u.scheme() == "http" {
        u.set_scheme("https").ok()?;
    }
    // Path: no executables or archives (any segment's tail, percent-decoded); no login/redirect/special pages; PDFs
    // only as a free copy.
    let segs = decoded_segments(&u);
    if has_blocked_extension(u.path()) || (purpose != Use::Search && has_blocked_segment(&segs, trusted.wiki)) {
        return None;
    }
    if looks_like_pdf(&u) && purpose != Use::FreeCopy {
        return None;
    }
    // Query: refuse redirect-style keys, URL-valued parameters and file names; wiki pages take only permalink keys;
    // drop utm_* tracking.
    let mut download_key = false;
    if u.query().is_some() {
        let pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        for (k, v) in &pairs {
            let k = k.to_ascii_lowercase();
            if k.starts_with("utm_") {
                continue;
            }
            let kn: String = k.chars().filter(|c| !matches!(c, '-' | '_')).collect();
            let vd = decode2_lower(v);
            let vd = vd.trim();
            if (trusted.wiki && !WIKI_QUERY_KEYS.contains(&k.as_str()))
                || REDIRECT_KEYS.contains(&kn.as_str())
                || REDIRECT_KEY_PARTS.iter().any(|p| kn.contains(p))
                || vd.contains("://")
                || ["//", "\\", "/\\", "javascript:", "vbscript:", "data:", "file:"].iter().any(|p| vd.starts_with(p))
                || has_blocked_extension(&k)
                || has_blocked_extension(v)
            {
                return None;
            }
            // `?download=1`, and `?action=download` (OSF).
            download_key |= DOWNLOAD_KEYS.contains(&kn.as_str()) || DOWNLOAD_KEYS.contains(&vd);
        }
        if pairs.iter().any(|(k, _)| k.to_ascii_lowercase().starts_with("utm_")) {
            let kept: Vec<_> = pairs.into_iter().filter(|(k, _)| !k.to_ascii_lowercase().starts_with("utm_")).collect();
            if kept.is_empty() {
                u.set_query(None);
            } else {
                u.query_pairs_mut().clear().extend_pairs(kept);
            }
        }
    }
    if is_opaque_download(&u, &segs, download_key) {
        return None;
    }
    (u.as_str().len() <= MAX_URL_LEN).then_some((u, trusted))
}

fn display_host(u: &Url) -> String {
    let h = u.host_str().unwrap_or_default();
    h.strip_prefix("www.").unwrap_or(h).to_owned()
}

fn safe(raw: &str, purpose: Use, kind: impl FnOnce(&Trusted) -> LinkKind) -> Option<SafeLink> {
    let (u, trusted) = check(raw, purpose)?;
    Some(SafeLink { host: display_host(&u), kind: kind(trusted), url: u.into() })
}

/// `https://doi.org/<doi>` for a plausible DOI (`10.<registrant>/<suffix>`, optionally prefixed `doi:` or a doi.org
/// URL), else `None`.
fn doi_url(doi: &str) -> Option<String> {
    let d = doi.trim();
    let lower = d.to_ascii_lowercase();
    let d = ["https://doi.org/", "http://doi.org/", "https://dx.doi.org/", "http://dx.doi.org/", "doi:"]
        .iter()
        .find_map(|p| lower.starts_with(p).then(|| &d[p.len()..]))
        .unwrap_or(d)
        .trim();
    let ok = d.starts_with("10.")
        && d.len() <= 300
        && d.contains('/')
        && !d.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '?' | '#' | '\\' | '"' | '<' | '>'));
    ok.then(|| format!("https://doi.org/{d}"))
}

/// The links a source row may show. Deterministic; never more than one primary and one free copy.
///
/// Primary: papers prefer their DOI, everything else prefers its own page (encyclopedia entry, Open Library page,
/// Gutenberg book) and falls back to the DOI. OpenAlex entity URLs and untrusted landing pages are never used.
/// Free copy: `oa_url` on an open repository, unless it is the primary link itself.
#[must_use]
pub fn resolve_links(r: &Resource) -> SourceLinks {
    let page = || safe(&r.url, Use::Primary, |t| t.kind);
    let doi = || r.doi.as_deref().and_then(doi_url).and_then(|u| safe(&u, Use::Primary, |_| LinkKind::PublisherPage));
    let primary = match r.kind {
        ResourceKind::Paper => doi().or_else(page),
        _ => page().or_else(doi),
    };
    let free_copy = r
        .oa_url
        .as_deref()
        .and_then(|u| safe(u, Use::FreeCopy, |t| if t.kind == ReadOnline { ReadOnline } else { LinkKind::FreeCopy }))
        .filter(|f| primary.as_ref().is_none_or(|p| p.url != f.url));
    SourceLinks { primary, free_copy }
}

/// A catalog search built from the source's title (never from a source-provided URL): Open Library for books,
/// PhilPapers otherwise. For rows without a primary link ("Find in library").
#[must_use]
pub fn library_search(r: &Resource) -> Option<SafeLink> {
    let clean = |s: &str| -> String {
        let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect()
    };
    let title = clean(&r.title);
    if title.is_empty() {
        return None;
    }
    let mut u = if matches!(r.kind, ResourceKind::Book | ResourceKind::PrimaryText) {
        let mut q = title;
        if let Some(a) = r.authors.first().map(|a| clean(a)).filter(|a| !a.is_empty()) {
            q.push(' ');
            q.push_str(&a.chars().take(60).collect::<String>());
        }
        let mut u = Url::parse("https://openlibrary.org/search").ok()?;
        u.query_pairs_mut().append_pair("q", &q);
        u
    } else {
        let mut u = Url::parse("https://philpapers.org/s/").ok()?;
        u.path_segments_mut().ok()?.pop_if_empty().push(&title);
        u
    };
    u.set_fragment(None);
    safe(u.as_str(), Use::Search, |_| LinkKind::LibrarySearch)
}

/// Re-checks a link right before it is opened (defense in depth): the URL must still pass the policy for its kind and
/// normalize to itself. Returns the URL to open.
#[must_use]
pub fn recheck(link: &SafeLink) -> Option<String> {
    let uses: &[Use] = match link.kind {
        LinkKind::Entry | LinkKind::BookPage | LinkKind::PublisherPage => &[Use::Primary],
        LinkKind::ReadOnline => &[Use::Primary, Use::FreeCopy],
        LinkKind::FreeCopy => &[Use::FreeCopy],
        LinkKind::LibrarySearch => &[Use::Search],
    };
    uses.iter().find_map(|p| {
        let (u, _) = check(&link.url, *p)?;
        (u.as_str() == link.url && display_host(&u) == link.host).then(|| link.url.clone())
    })
}

/// Whether a single URL passes the policy as a primary link (or, with `free_copy`, as a free copy). For tests and
/// callers that only hold a URL.
#[must_use]
pub fn is_safe_url(raw: &str, free_copy: bool) -> bool {
    check(raw, if free_copy { Use::FreeCopy } else { Use::Primary }).is_some()
}

/// An address the person took from a page they had open, kept with what they copied from it. No source handed it out, so
/// the policy above does not limit where it leads; but it is opened only after it was shown in full.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnAddress {
    pub url: String,
    /// Display domain, without a leading `www.`.
    pub host: String,
    /// It passes the policy for sources too.
    pub trusted: bool,
}

/// Marks that newsletters and advertisements put on an address. They say who sent the reader, not what is read.
const CAMPAIGN_KEYS: &[&str] = &["fbclid", "gclid", "dclid", "msclkid", "igshid", "mc_cid", "mc_eid", "_hsenc", "_hsmi"];

/// `raw` as an address to keep: `http` or `https`, without campaign marks and without the browser's own pointer to the
/// words that were found (`#:~:text=`). `None` for a file, a page of the browser itself, or an address with a password
/// in it.
#[must_use]
pub fn own_address(raw: &str) -> Option<OwnAddress> {
    let raw = raw.trim();
    if raw.len() > MAX_URL_LEN || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let mut u = Url::parse(raw).ok()?;
    if !matches!(u.scheme(), "https" | "http") || !u.username().is_empty() || u.password().is_some() {
        return None;
    }
    u.host_str().filter(|h| !h.is_empty())?;
    let campaign = |k: &str| k.starts_with("utm_") || CAMPAIGN_KEYS.contains(&k);
    // Only then: writing a query anew may spell it differently.
    if u.query_pairs().any(|(k, _)| campaign(&k.to_ascii_lowercase())) {
        let kept: Vec<(String, String)> = u
            .query_pairs()
            .filter(|(k, _)| !campaign(&k.to_ascii_lowercase()))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if kept.is_empty() {
            u.set_query(None);
        } else {
            u.query_pairs_mut().clear().extend_pairs(kept);
        }
    }
    if let Some(at) = u.fragment().and_then(|f| f.find(":~:")) {
        let rest = u.fragment().map(|f| f[..at].to_owned()).filter(|f| !f.is_empty());
        u.set_fragment(rest.as_deref());
    }
    let trusted = is_safe_url(u.as_str(), false) || is_safe_url(u.as_str(), true);
    Some(OwnAddress { host: display_host(&u), trusted, url: u.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ResourceId;

    #[test]
    fn an_address_of_ones_own_may_lead_anywhere_but_is_a_web_page() {
        let kept = |raw: &str| own_address(raw).map(|a| (a.url, a.host, a.trusted));
        assert_eq!(
            kept("https://www.example.org/essay?page=2&utm_source=news&fbclid=x#:~:text=the%20self"),
            Some(("https://www.example.org/essay?page=2".into(), "example.org".into(), false))
        );
        assert_eq!(
            kept("https://plato.stanford.edu/entries/identity-personal/#PsyVie"),
            Some((
                "https://plato.stanford.edu/entries/identity-personal/#PsyVie".into(),
                "plato.stanford.edu".into(),
                true
            ))
        );
        for no in ["file:///C:/Users/me/paper.pdf", "edge://newtab/", "javascript:alert(1)", "https://me:secret@example.org/", "paper"] {
            assert_eq!(own_address(no), None, "{no}");
        }
    }

    fn res(kind: ResourceKind, url: &str, doi: Option<&str>, oa: Option<&str>) -> Resource {
        Resource {
            id: ResourceId::new(),
            kind,
            title: "Procrastination".into(),
            authors: vec!["Piers Steel".into()],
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

    fn norm(raw: &str, free: bool) -> Option<String> {
        check(raw, if free { Use::FreeCopy } else { Use::Primary }).map(|(u, _)| u.to_string())
    }

    /// Real URL shapes from docs/research/api-samples and the parsers, plus adversarial ones.
    #[test]
    fn url_policy_table() {
        let cases: &[(&str, bool, Option<&str>)] = &[
            // (url, as free copy, expected normalized URL or None = refused)
            ("https://plato.stanford.edu/entries/procrastination/", false, Some("https://plato.stanford.edu/entries/procrastination/")),
            ("https://iep.utm.edu/weakness-of-will/", false, Some("https://iep.utm.edu/weakness-of-will/")),
            ("https://en.wikipedia.org/wiki/Procrastination", false, Some("https://en.wikipedia.org/wiki/Procrastination")),
            ("https://de.m.wikipedia.org/wiki/Prokrastination", false, Some("https://de.m.wikipedia.org/wiki/Prokrastination")),
            ("https://en.wikiquote.org/wiki/Seneca_the_Younger", false, Some("https://en.wikiquote.org/wiki/Seneca_the_Younger")),
            ("https://www.wikidata.org/wiki/Q2054", false, Some("https://www.wikidata.org/wiki/Q2054")),
            ("https://www.wikidata.org/w/api.php?action=wbgetentities", false, None),
            ("https://openlibrary.org/works/OL28774087W", false, Some("https://openlibrary.org/works/OL28774087W")),
            ("https://archive.org/details/procrastinationw0000burk", true, Some("https://archive.org/details/procrastinationw0000burk")),
            ("https://www.gutenberg.org/ebooks/2680", false, Some("https://www.gutenberg.org/ebooks/2680")),
            ("https://doi.org/10.3389/fpsyg.2014.00611", false, Some("https://doi.org/10.3389/fpsyg.2014.00611")),
            ("http://doi.org/10.1002/per.2410060305", false, Some("https://doi.org/10.1002/per.2410060305")),
            ("https://doi.org/about", false, None),
            ("https://arxiv.org/abs/2605.11483v1", false, Some("https://arxiv.org/abs/2605.11483v1")),
            ("https://arxiv.org/pdf/2605.11483v1", true, Some("https://arxiv.org/pdf/2605.11483v1")),
            ("https://arxiv.org/pdf/2605.11483v1", false, None),
            ("https://europepmc.org/article/MED/123456", false, Some("https://europepmc.org/article/MED/123456")),
            ("https://pmc.ncbi.nlm.nih.gov/articles/PMC123/", true, Some("https://pmc.ncbi.nlm.nih.gov/articles/PMC123/")),
            ("https://www.ncbi.nlm.nih.gov/pmc/articles/PMC123/", true, Some("https://www.ncbi.nlm.nih.gov/pmc/articles/PMC123/")),
            ("https://www.ncbi.nlm.nih.gov/pubmed/123", false, None),
            ("https://doaj.org/article/abc123", false, Some("https://doaj.org/article/abc123")),
            // OpenAlex sample: frontiers + escholarship free copies (open repositories) are kept...
            ("https://www.frontiersin.org/articles/10.3389/fpsyg.2014.00611/pdf", true, Some("https://www.frontiersin.org/articles/10.3389/fpsyg.2014.00611/pdf")),
            ("https://www.escholarship.org/uc/item/5r26k54p.pdf;origin=repeccitec", true, Some("https://www.escholarship.org/uc/item/5r26k54p.pdf;origin=repeccitec")),
            ("https://www.escholarship.org/uc/item/5r26k54p.pdf;origin=repeccitec", false, None),
            // ...but arbitrary repository hosts and OpenAlex entity URLs are not.
            ("https://ageconsearch.umn.edu/record/294661/files/ipr014.pdf", true, None),
            ("http://ageconsearch.umn.edu/record/294661", false, None),
            ("https://openalex.org/W2111422462", false, None),
            ("https://api.openalex.org/works/W2111422462", false, None),
            // Publisher hosts are fine as pages, never as a "free copy".
            ("https://www.jstor.org/stable/2026756", false, Some("https://www.jstor.org/stable/2026756")),
            ("https://www.jstor.org/stable/2026756", true, None),
            // Tracking is stripped; other params kept.
            ("https://en.wikipedia.org/wiki/Akrasia?utm_source=x&utm_medium=y", false, Some("https://en.wikipedia.org/wiki/Akrasia")),
            ("https://openlibrary.org/search?q=seneca&utm_campaign=z", false, Some("https://openlibrary.org/search?q=seneca")),
            // Adversarial.
            ("http://evil.example/plato", false, None),
            ("https://plato.stanford.edu@evil.com/entries/x", false, None),
            ("https://user:pw@plato.stanford.edu/entries/x", false, None),
            ("https://plato-stanford.edu.evil.com/entries/x", false, None),
            ("https://plato.stanford.edu.evil.com/entries/x", false, None),
            ("https://stanford.edu.evil.io/", false, None),
            ("https://evilwikipedia.org/wiki/X", false, None),
            ("https://en.wikipedia.org.evil.io/wiki/X", false, None),
            ("https://xn--wikipeda-7ya.org/wiki/X", false, None),
            ("https://xn--80ak6aa92e.wikipedia.org/wiki/X", false, None),
            ("https://wikipedіa.org/wiki/X", false, None),
            ("https://93.184.216.34/entries/x", false, None),
            ("https://[::1]/x", false, None),
            ("https://0x7f.1/x", false, None),
            ("https://plato.stanford.edu:8443/entries/x", false, None),
            ("https://plato.stanford.edu:443/entries/x", false, Some("https://plato.stanford.edu/entries/x")),
            ("https://www.gutenberg.org/files/2680/2680.zip", true, None),
            ("https://zenodo.org/records/1/files/setup.exe", true, None),
            ("https://zenodo.org/records/1/files/setup%2Eexe", true, None),
            ("https://zenodo.org/records/1/files/paper.pdf.exe", true, None),
            ("https://osf.io/download/x.js", true, None),
            ("https://zenodo.org/records/1/files/data.tar.gz", true, None),
            ("javascript:alert(1)", false, None),
            ("JaVaScRiPt:alert(1)//https://plato.stanford.edu/", false, None),
            ("data:text/html,<script>1</script>", false, None),
            ("file:///C:/Windows/System32/calc.exe", false, None),
            ("//plato.stanford.edu/entries/x", false, None),
            ("https://en.wikipedia.org/w/index.php?url=https://evil.com", false, None),
            ("https://en.wikipedia.org/wiki/X?redirect=evil.com", false, None),
            ("https://en.wikipedia.org/wiki/Special:X?next=%2F%2Fevil.com", false, None),
            ("https://philpapers.org/go.pl?u=https%3A%2F%2Fevil.com", false, None),
            ("https://philpapers.org/rec/X?foo=https://evil.com", false, None),
            ("https://archive.org/download/item/item.pdf", true, None),
            ("https://archive.org/stream/item", true, None),
            ("https://archive.org/", false, None),
            ("https://plato.stanford.edu\\@evil.com/", false, None),
            ("https://plato.stanford.edu/entries/x\n.evil.com", false, None),
            ("https://plato.stanford.edu/ entries", false, None),
            ("", false, None),
        ];
        for (url, free, want) in cases {
            assert_eq!(norm(url, *free).as_deref(), *want, "{url} (free copy: {free})");
        }
        let long = format!("https://plato.stanford.edu/entries/{}", "a".repeat(MAX_URL_LEN));
        assert_eq!(norm(&long, false), None);
    }

    #[test]
    fn encyclopedia_links_to_its_entry() {
        let l = resolve_links(&res(ResourceKind::Encyclopedia, "https://plato.stanford.edu/entries/weakness-will/", None, None));
        let p = l.primary.unwrap();
        assert_eq!(p.url, "https://plato.stanford.edu/entries/weakness-will/");
        assert_eq!(p.host, "plato.stanford.edu");
        assert_eq!(p.kind, LinkKind::Entry);
        assert_eq!(l.free_copy, None);
    }

    #[test]
    fn book_links_to_open_library_and_public_scan() {
        let l = resolve_links(&res(
            ResourceKind::Book,
            "https://openlibrary.org/works/OL28774087W",
            None,
            Some("https://archive.org/details/procrastinationw0000burk"),
        ));
        assert_eq!(l.primary.as_ref().unwrap().kind, LinkKind::BookPage);
        let f = l.free_copy.unwrap();
        assert_eq!(f.kind, LinkKind::ReadOnline);
        assert_eq!(f.host, "archive.org");
    }

    #[test]
    fn gutenberg_text_is_read_online_once() {
        let u = "https://www.gutenberg.org/ebooks/2680";
        let l = resolve_links(&res(ResourceKind::PrimaryText, u, None, Some(u)));
        let p = l.primary.unwrap();
        assert_eq!((p.kind, p.host.as_str()), (LinkKind::ReadOnline, "gutenberg.org"));
        assert_eq!(l.free_copy, None, "the free copy would duplicate the primary");
    }

    #[test]
    fn paper_prefers_doi_and_keeps_open_repository_copy() {
        // OpenAlex sample W2111422462-like record: DOI + Frontiers PDF.
        let l = resolve_links(&res(
            ResourceKind::Paper,
            "https://doi.org/10.3389/fpsyg.2014.00611",
            Some("10.3389/fpsyg.2014.00611"),
            Some("https://www.frontiersin.org/articles/10.3389/fpsyg.2014.00611/pdf"),
        ));
        assert_eq!(l.primary.as_ref().unwrap().url, "https://doi.org/10.3389/fpsyg.2014.00611");
        assert_eq!(l.primary.as_ref().unwrap().kind, LinkKind::PublisherPage);
        assert_eq!(l.free_copy.unwrap().kind, LinkKind::FreeCopy);
    }

    #[test]
    fn paper_without_doi_on_untrusted_hosts_gets_no_link() {
        // OpenAlex sample: AgEcon record with no DOI in `url`, an OpenAlex entity URL and a PDF on an unlisted host.
        let r = res(
            ResourceKind::Paper,
            "https://openalex.org/W1524486083",
            None,
            Some("https://ageconsearch.umn.edu/record/294661/files/ipr014.pdf"),
        );
        assert_eq!(resolve_links(&r), SourceLinks::default());
        let s = library_search(&r).unwrap();
        assert_eq!(s.kind, LinkKind::LibrarySearch);
        assert_eq!(s.url, "https://philpapers.org/s/Procrastination");
        // A DOI field rescues it.
        let r = res(ResourceKind::Paper, "https://openalex.org/W1", Some("doi:10.22004/ag.econ.294661"), None);
        assert_eq!(resolve_links(&r).primary.unwrap().url, "https://doi.org/10.22004/ag.econ.294661");
    }

    #[test]
    fn bad_dois_are_ignored() {
        for d in ["11.1/x", "10.1", "10.1/a b", "10.1/x?url=https://evil.com", "javascript:10.1/x"] {
            let r = res(ResourceKind::Paper, "", Some(d), None);
            assert_eq!(resolve_links(&r).primary, None, "{d}");
        }
    }

    #[test]
    fn library_search_is_encoded_and_ours() {
        let mut r = res(ResourceKind::Book, "https://evil.example/x", None, None);
        r.title = "Being & Time?#/../x".into();
        r.authors = vec!["Heidegger".into()];
        let s = library_search(&r).unwrap();
        assert_eq!(s.url, "https://openlibrary.org/search?q=Being+%26+Time%3F%23%2F..%2Fx+Heidegger");
        assert_eq!(recheck(&s).as_deref(), Some(s.url.as_str()));
        r.kind = ResourceKind::Paper;
        let s = library_search(&r).unwrap();
        assert!(s.url.starts_with("https://philpapers.org/s/Being%20&%20Time%3F%23%2F..%2Fx"), "{}", s.url);
        assert_eq!(recheck(&s).as_deref(), Some(s.url.as_str()));
        r.title = "  \n ".into();
        assert_eq!(library_search(&r), None);
    }

    #[test]
    fn recheck_refuses_tampered_links() {
        let good = resolve_links(&res(ResourceKind::Encyclopedia, "https://iep.utm.edu/akrasia/", None, None)).primary.unwrap();
        assert_eq!(recheck(&good).as_deref(), Some("https://iep.utm.edu/akrasia/"));
        let bad = SafeLink { url: "https://evil.com/".into(), ..good.clone() };
        assert_eq!(recheck(&bad), None);
        let spoofed_host = SafeLink { host: "evil.com".into(), ..good.clone() };
        assert_eq!(recheck(&spoofed_host), None);
        let pdf_as_page = SafeLink { url: "https://arxiv.org/pdf/1".into(), host: "arxiv.org".into(), kind: LinkKind::PublisherPage };
        assert_eq!(recheck(&pdf_as_page), None);
        let unnormalized = SafeLink { url: "http://iep.utm.edu/akrasia/".into(), ..good };
        assert_eq!(recheck(&unnormalized), None);
    }
}
