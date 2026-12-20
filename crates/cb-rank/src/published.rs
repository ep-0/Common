//! Leaves out what people uploaded themselves. Anyone can put a paper on ResearchHub, Zenodo or SSRN, and the indexes
//! list it next to what was reviewed. Such a work stays only if an established source has it too (a journal, a
//! press, an encyclopedia, a library catalogue), or if it is a preprint in a place philosophers use that many cite.

use std::collections::HashMap;

use cb_types::{Resource, SourceId};

use crate::dedupe::{Candidate, dedupe, normalize_doi};

/// DOI prefixes of sites where anyone can upload.
const UPLOAD_DOIS: &[&str] = &[
    "10.55277", // ResearchHub
    "10.17605", "10.31219", "10.31234", "10.31235", "10.31222", "10.35542", // OSF, PsyArXiv, SocArXiv, MetaArXiv, EdArXiv
    "10.5281",  // Zenodo
    "10.6084",  // Figshare
    "10.20944", // Preprints.org
    "10.2139",  // SSRN
    "10.13140", // ResearchGate
    "10.22541", // Authorea
    "10.21203", // Research Square
    "10.36227", // TechRxiv
    "10.32388", // Qeios
    "10.33774", // Cambridge Open Engage
];

/// The sites themselves.
const UPLOAD_HOSTS: &[&str] = &[
    "researchhub.com", "osf.io", "psyarxiv.com", "zenodo.org", "figshare.com", "preprints.org", "ssrn.com", "vixra.org",
    "ai.vixra.org", "academia.edu", "independent.academia.edu", "researchgate.net", "authorea.com", "researchsquare.com",
    "techrxiv.org", "qeios.com", "scribd.com", "medium.com", "substack.com", "wordpress.com", "blogspot.com",
];

/// How the indexes name them as the place of publication.
const UPLOAD_VENUES: &[&str] = &[
    "researchhub", "open science framework", "osf preprints", "osf registries", "psyarxiv", "socarxiv", "zenodo", "figshare",
    "preprints.org", "ssrn", "social science research network", "vixra", "academia.edu", "researchgate", "authorea",
    "research square", "techrxiv", "qeios", "cambridge open engage",
];

const PREPRINT_DOI: &str = "10.48550";
const PREPRINT_HOSTS: &[&str] = &["arxiv.org", "philarchive.org", "philpapers.org"];
const PREPRINT_VENUES: &[&str] = &["arxiv", "philarchive", "philpapers"];
/// A preprint cited this often has been read by others. Philosophy is cited little.
const WELL_CITED: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Upload,
    Preprint,
    /// Neither: a thesis in a university's repository, a record that does not say.
    Unknown,
    Established,
}

/// Merges the hits ([`dedupe`]) and leaves out the uploads no established source has. One that is kept points to the
/// established record, not to the upload.
#[must_use]
pub fn published(hits: Vec<Resource>) -> Vec<Candidate> {
    let mut records: HashMap<(SourceId, String), (Standing, Resource)> = HashMap::new();
    for r in &hits {
        let standing = standing(r);
        for h in &r.hits {
            let record = records.entry((h.source, h.native_id.clone())).or_insert_with(|| (standing, r.clone()));
            if rank(standing) > rank(record.0) {
                *record = (standing, r.clone());
            }
        }
    }
    let mut out = dedupe(hits);
    out.retain_mut(|c| {
        let of_it: Vec<&(Standing, Resource)> =
            c.resource.hits.iter().filter_map(|h| records.get(&(h.source, h.native_id.clone()))).collect();
        let is = |s: Standing| of_it.iter().find(|(standing, _)| *standing == s);
        if let Some((_, best)) = is(Standing::Established) {
            // The merged record may have the address of the upload.
            if matches!(standing(&c.resource), Standing::Upload | Standing::Preprint) {
                c.resource.venue.clone_from(&best.venue);
                c.resource.doi.clone_from(&best.doi);
                c.resource.url.clone_from(&best.url);
            }
            return true;
        }
        if is(Standing::Preprint).is_some() {
            // arXiv itself gives no number; it is only asked when the person has turned it on.
            return match c.resource.citations {
                Some(n) => n >= WELL_CITED,
                None => c.resource.hits.iter().any(|h| h.source == SourceId::Arxiv),
            };
        }
        is(Standing::Upload).is_none()
    });
    out
}

fn rank(s: Standing) -> u8 {
    match s {
        Standing::Upload => 0,
        Standing::Preprint => 1,
        Standing::Unknown => 2,
        Standing::Established => 3,
    }
}

/// What one record says about where the work was published. Its DOI counts most: a journal's article may well be read
/// on Zenodo.
fn standing(r: &Resource) -> Standing {
    let reference = |s: SourceId| {
        matches!(
            s,
            SourceId::Sep
                | SourceId::Iep
                | SourceId::Wikipedia
                | SourceId::Wikiquote
                | SourceId::Wikidata
                | SourceId::OpenLibrary
                | SourceId::Gutenberg
                | SourceId::Doaj
        )
    };
    if r.hits.iter().any(|h| reference(h.source)) {
        return Standing::Established;
    }
    let venue = r.venue.as_deref().unwrap_or_default().trim().to_lowercase();
    let named = |list: &[&str]| list.iter().any(|v| venue.contains(v));
    let host = host(&r.url);
    let on = |list: &[&str]| list.iter().any(|h| host == *h || host.ends_with(&format!(".{h}")));
    let prefix = r
        .doi
        .as_deref()
        .and_then(normalize_doi)
        .or_else(|| normalize_doi(&r.url))
        .and_then(|d| d.split_once('/').map(|(p, _)| p.to_owned()));
    if let Some(p) = &prefix {
        if UPLOAD_DOIS.contains(&p.as_str()) {
            return Standing::Upload;
        }
        if p == PREPRINT_DOI {
            return Standing::Preprint;
        }
    }
    if named(UPLOAD_VENUES) {
        Standing::Upload
    } else if named(PREPRINT_VENUES) {
        Standing::Preprint
    } else if prefix.is_some() {
        Standing::Established
    } else if on(UPLOAD_HOSTS) {
        Standing::Upload
    } else if on(PREPRINT_HOSTS) {
        Standing::Preprint
    } else if venue.is_empty() || ["repositor", "dspace", "escholarship"].iter().any(|w| venue.contains(w)) {
        Standing::Unknown
    } else {
        Standing::Established
    }
}

/// `https://www.academia.edu/123/x` gives `academia.edu`.
fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default().to_lowercase();
    host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
}

#[cfg(test)]
mod tests {
    use cb_types::{ResourceId, ResourceKind, SourceHit};

    use super::*;

    fn paper(source: SourceId, title: &str, venue: &str, doi: Option<&str>, citations: Option<u32>) -> Resource {
        Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Paper,
            title: title.into(),
            authors: vec!["Ada Reyes".into()],
            year: Some(2020),
            venue: Some(venue.into()).filter(|v: &String| !v.is_empty()),
            doi: doi.map(str::to_owned),
            url: doi.map(|d| format!("https://doi.org/{d}")).unwrap_or_default(),
            oa_url: None,
            snippet: None,
            citations,
            hits: vec![SourceHit { source, native_id: format!("{title} {venue}"), rank: 1, query: "q".into() }],
        }
    }

    fn titles(hits: Vec<Resource>) -> Vec<String> {
        published(hits).into_iter().map(|c| c.resource.title).collect()
    }

    #[test]
    fn uploads_are_left_out_and_published_work_stays() {
        let open = SourceId::OpenAlex;
        let mut on_academia = paper(open, "A Theory of Everything", "", None, None);
        on_academia.url = "https://independent.academia.edu/x/123".into();
        let kept = titles(vec![
            paper(open, "Consciousness Solved", "ResearchHub", Some("10.55277/researchhub.abc"), Some(40)),
            paper(open, "Being and Data", "Zenodo (CERN)", None, None),
            paper(SourceId::Crossref, "Time Is a Spiral", "", Some("10.2139/ssrn.123"), None),
            on_academia,
            paper(open, "Survival and Identity", "Mind", Some("10.1093/mind/1"), None),
            paper(open, "A Thesis on Persistence", "", None, None),
        ]);
        assert_eq!(kept, ["Survival and Identity", "A Thesis on Persistence"]);
    }

    #[test]
    fn an_upload_that_was_published_too_points_to_the_published_one() {
        let found = published(vec![
            paper(SourceId::OpenAlex, "Persistence and Change", "SSRN Electronic Journal", Some("10.2139/ssrn.9"), Some(3)),
            paper(SourceId::Crossref, "Persistence and Change", "Noûs", Some("10.1111/nous.1"), None),
        ]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].resource.doi.as_deref(), Some("10.1111/nous.1"));
        assert_eq!(found[0].resource.venue.as_deref(), Some("Noûs"));
    }

    #[test]
    fn a_preprint_stays_when_it_is_well_cited() {
        let open = SourceId::OpenAlex;
        let kept = titles(vec![
            paper(open, "Much Read", "PhilArchive", None, Some(25)),
            paper(open, "Hardly Read", "arXiv (Cornell University)", Some("10.48550/arXiv.1"), Some(1)),
            paper(open, "Nobody Knows", "PhilPapers", None, None),
        ]);
        assert_eq!(kept, ["Much Read"]);
    }
}
