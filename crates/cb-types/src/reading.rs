//! Readings kept for later, what a note begun from one or from another program says about its source, and an earlier note
//! to come back to.

use serde::{Deserialize, Serialize};

use crate::ids::{EntryId, Timestamp};
use crate::links::SourceLinks;
use crate::resource::Resource;

/// One reading on the list of what the person wants to get to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingItem {
    pub resource: Resource,
    /// The links that may be opened ([`crate::links::resolve_links`]); they are made anew whenever the list is read.
    #[serde(default)]
    pub links: SourceLinks,
    /// The note it was found for, if it is still there.
    pub from: Option<ReadingFrom>,
    pub added_at: Timestamp,
    /// `None`: still to be read.
    pub read_at: Option<Timestamp>,
}

impl ReadingItem {
    /// `resource`, to be read from now on.
    #[must_use]
    pub fn to_read(resource: Resource, from: Option<ReadingFrom>) -> Self {
        let links = crate::links::resolve_links(&resource);
        ReadingItem { resource, links, from, added_at: Timestamp::now(), read_at: None }
    }
}

/// Whether the two are one work: found for two notes, or by two sources, it has another id each time.
#[must_use]
pub fn same_reading(a: &Resource, b: &Resource) -> bool {
    let doi = |r: &Resource| r.doi.as_deref().map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty());
    let title = |r: &Resource| (r.title.trim().to_lowercase(), r.year);
    a.id == b.id
        || match (doi(a), doi(b)) {
            (Some(a), Some(b)) => a == b,
            _ => if a.url.is_empty() && b.url.is_empty() { title(a) == title(b) } else { a.url == b.url },
        }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingFrom {
    pub note: EntryId,
    pub title: String,
}

/// The work a note is about, when it was begun from a reading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteSource {
    /// All of them, with "and" between: how many are named is up to the style of the citation.
    pub author: Option<String>,
    pub work: String,
    pub year: Option<i32>,
}

impl NoteSource {
    #[must_use]
    pub fn of(r: &Resource) -> Self {
        let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let authors: Vec<String> = r.authors.iter().map(|a| one_line(a)).filter(|a| !a.is_empty()).collect();
        let author = (!authors.is_empty()).then(|| authors.join(" and "));
        NoteSource { author, work: one_line(&r.title), year: r.year }
    }

    /// `Derek Parfit, Reasons and Persons, 1984`, as `cb_text::quotation::split_source` reads it. A title with a comma
    /// in it is set in italics, which keeps it in one piece.
    #[must_use]
    pub fn line(&self) -> String {
        let work = if self.work.contains(',') { format!("*{}*", self.work) } else { self.work.clone() };
        let parts = [self.author.clone(), Some(work), self.year.map(|y| y.to_string())];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

/// A passage that came into the capture box from another program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passage {
    /// The words in curly quotation marks.
    pub quote: String,
    /// The line below them: `\u{2014} The title, https://...`.
    pub source: Option<String>,
    /// The title of the page or the document.
    pub work: Option<String>,
    pub address: Option<String>,
}

impl Passage {
    /// What stands in the box.
    #[must_use]
    pub fn text(&self) -> String {
        match &self.source {
            Some(source) => format!("{}\n{source}", self.quote),
            None => self.quote.clone(),
        }
    }
}

/// A note from some time ago, to come back to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlierNote {
    pub id: EntryId,
    /// In the person's own words, also where the AI has reworded it.
    pub text: String,
    pub created_at: Timestamp,
}

impl EarlierNote {
    /// `From March 3`, with the year if it is not this one, on this PC's clock.
    #[must_use]
    pub fn when(&self, now: Timestamp) -> String {
        let zone = jiff::tz::TimeZone::system();
        let (at, now) = (self.created_at.to_zoned_datetime(zone.clone()), now.to_zoned_datetime(zone));
        let day = format!("From {} {}", at.strftime("%B"), at.day());
        if at.year() == now.year() { day } else { format!("{day}, {}", at.year()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_one_line_that_can_be_read_back() {
        let of = |author: Option<&str>, work: &str, year| {
            NoteSource { author: author.map(str::to_owned), work: work.into(), year }.line()
        };
        assert_eq!(of(Some("Derek Parfit"), "Reasons and Persons", Some(1984)), "Derek Parfit, Reasons and Persons, 1984");
        assert_eq!(of(None, "Identity, Persons and Time", None), "*Identity, Persons and Time*");
    }
}
