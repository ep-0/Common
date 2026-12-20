//! Resource builders shared by the integration tests.

#![allow(dead_code)]

use cb_types::{
    RankedResource, Resource, ResourceId, ResourceKind, ScoreFeatures, SourceHit, SourceId,
    SuggestionState,
};

/// A resource from one source's result list (`rank` is 1-based).
pub fn res(source: SourceId, kind: ResourceKind, title: &str) -> Resource {
    Resource {
        id: ResourceId::new(),
        kind,
        title: title.to_owned(),
        authors: Vec::new(),
        year: None,
        venue: None,
        doi: None,
        url: String::new(),
        oa_url: None,
        snippet: None,
        citations: None,
        hits: vec![SourceHit {
            source,
            native_id: format!("{source:?}:{title}"),
            rank: 1,
            query: "q".to_owned(),
        }],
    }
}

pub trait ResourceExt: Sized {
    fn authors(self, a: &[&str]) -> Self;
    fn year(self, y: i32) -> Self;
    fn doi(self, d: &str) -> Self;
    fn url(self, u: &str) -> Self;
    fn oa(self, u: &str) -> Self;
    fn snippet(self, s: &str) -> Self;
    fn citations(self, c: u32) -> Self;
    fn venue(self, v: &str) -> Self;
    fn hit(self, query: &str, rank: u32) -> Self;
    fn native(self, id: &str) -> Self;
}

impl ResourceExt for Resource {
    fn authors(mut self, a: &[&str]) -> Self {
        self.authors = a.iter().map(|s| (*s).to_owned()).collect();
        self
    }
    fn year(mut self, y: i32) -> Self {
        self.year = Some(y);
        self
    }
    fn doi(mut self, d: &str) -> Self {
        self.doi = Some(d.to_owned());
        self
    }
    fn url(mut self, u: &str) -> Self {
        self.url = u.to_owned();
        self
    }
    fn oa(mut self, u: &str) -> Self {
        self.oa_url = Some(u.to_owned());
        self
    }
    fn snippet(mut self, s: &str) -> Self {
        self.snippet = Some(s.to_owned());
        self
    }
    fn citations(mut self, c: u32) -> Self {
        self.citations = Some(c);
        self
    }
    fn venue(mut self, v: &str) -> Self {
        self.venue = Some(v.to_owned());
        self
    }
    /// Sets the (single) hit's query and rank.
    fn hit(mut self, query: &str, rank: u32) -> Self {
        for h in &mut self.hits {
            h.query = query.to_owned();
            h.rank = rank;
        }
        self
    }
    fn native(mut self, id: &str) -> Self {
        for h in &mut self.hits {
            h.native_id = id.to_owned();
        }
        self
    }
}

/// A ranked resource with only a score (features zeroed), for MMR tests.
pub fn ranked(source: SourceId, title: &str, score: f32) -> RankedResource {
    let resource = res(source, ResourceKind::Paper, title);
    RankedResource {
        links: cb_types::links::resolve_links(&resource),
        resource,
        score,
        features: ScoreFeatures {
            semantic: None,
            lexical: 0.0,
            rrf: 0.0,
            llm: None,
            authority: 0.0,
            impact: 0.0,
            access: 0.0,
        },
        relation: None,
        why: None,
        state: SuggestionState::Suggested,
    }
}

pub fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}
