//! Is a search hit about the note's subject at all?
//!
//! [`score`](crate::score) only orders candidates: the best of a poor set still comes first. Search indexes always
//! answer with something, so a hit has to share its subject with the note before it is shown as reading.
//!
//! Words are all there is to go by here, and two kinds mislead. Some name no subject of their own ("the *problem* of
//! evil", "the *nature* of time"), so they are left out of a topic. Others are everyday words ("time", "being"): a
//! topic of one word needs something else from the note beside it, or a title that is just that word.

use std::collections::HashSet;

use cb_text::tokens::{content_words, words};
use cb_types::{ResourceKind, SourceId};

use crate::Candidate;
use crate::dedupe::{ARTICLES, NAME_SUFFIXES};
use crate::features::{LANGS, fold_words, guess_lang_of, words_of};

/// Parts of a long topic that are enough ("modality possible worlds counterpart theory actualism").
const ENOUGH: usize = 3;

/// Left out of a topic wherever they stand, unless an "of" comes right before ("laws of nature" keeps its nature).
/// Folded; English, French, German, Italian, Spanish and Portuguese. A plural `s` is ignored.
const EMPTY_WORDS: &[&str] = &[
    "problem", "theory", "concept", "question", "argument", "notion", "debate", "introduction", "approach", "view",
    "probleme", "theorie", "begriff", "frage", "argumento", "problema", "teoria", "concetto", "concepto", "conceito",
    "cuestion", "questione", "debat",
];

/// Left out only in front of an "of": "the nature of time", but "human nature".
const LEADING_WORDS: &[&str] = &[
    "nature", "meaning", "idea", "philosophy", "history", "definition", "possibility", "sense", "essence", "natur",
    "sinn", "wesen", "bedeutung", "philosophie", "idee", "sens", "natura", "senso", "filosofia", "naturaleza",
    "sentido", "natureza", "principle", "principe", "prinzip", "principio",
];

/// Names of the field a subject belongs to. They tell a search engine where to look but need not turn up in the
/// answer ("existence ontology"). Left out wherever they stand.
const FIELDS: &[&str] = &[
    "metaphysics", "metaphysical", "ontology", "epistemology", "philosophy", "philosophical", "metaphysik",
    "ontologie", "philosophie", "metaphysique", "metafisica", "ontologia", "filosofia",
];

/// Words any text may use, whatever it is about. Outside the encyclopedias of philosophy they count in a title only.
const EVERYDAY: &[&str] = &[
    "time", "life", "world", "thing", "people", "change", "work", "case", "value", "order", "place", "part", "state",
    "nature", "human", "good", "reason",
];

/// Say that an encyclopedia page is about a thinker or writer, for a note that only gives a surname. Beginnings of
/// folded words: "philosopher", "philosophe", "Philosoph".
const THINKERS: &[&str] = &[
    "philosoph", "filosof", "theolog", "teolog", "kirchenlehrer", "metaphysic", "logician", "mystic", "mystik",
    "thinker", "writer", "essayist", "poet", "novelist", "playwright", "ecrivain", "schriftsteller", "dichter",
    "escritor", "scrittore", "mathematic", "physicist", "physicien", "physiker", "psycholog", "psychoanaly",
    "sociolog", "soziolog", "historian", "historien",
];

/// "The daughter of the philosopher Henri Bergson" is not the philosopher.
const KIN: &[&str] = &[
    "daughter", "son", "wife", "husband", "sister", "brother", "father", "mother", "fille", "fils", "epouse", "soeur",
    "frere", "tochter", "sohn", "frau", "schwester", "bruder",
];

/// How Wikipedia's lists of meanings begin ("Grounding or grounded may refer to:").
const MEANINGS: &[&str] = &[
    "may refer to", "can refer to", "may also refer to", "refers to:", "steht f\u{fc}r:", "bezeichnet:", "peut d\u{e9}signer",
    "pu\u{f2} riferirsi", "puede referirse a", "pode referir-se a", "kan verwijzen naar",
];

/// What Wikipedia says a film or a record is: "is a 2012 American romantic drama *film* directed by". They share their
/// titles with every subject there is ("To the Wonder", "Persistence of Time", "Free-Will").
const SHOWS: &[&str] = &[
    "film", "movie", "album", "ep", "song", "single", "soundtrack", "band", "duo", "label", "sitcom", "miniseries",
    "telenovela", "manga", "anime", "novel", "street", "spielfilm", "fernsehserie", "lied", "roman", "chanson",
    "pelicula", "cancion", "novela", "calle",
];

/// These are one of them only after another word: "video game", but "language game".
const SHOW_PAIRS: &[(&str, &[&str])] = &[
    ("series", &["television", "tv", "web", "anime", "manga", "drama", "comedy", "animated", "film", "game"]),
    ("game", &["video", "board", "card", "playing", "computer", "arcade", "puzzle", "adventure", "action"]),
    ("drama", &["television", "tv", "comedy"]),
];

const OF: &[&str] = &["of", "de", "du", "des", "der", "del", "della", "dello", "di", "do", "da", "von"];

/// Two words that are one subject although the second is a stopword ("free will"), or too common by itself.
const PAIRS: &[(&str, &str)] = &[
    ("free", "will"),
    ("good", "will"),
    ("general", "will"),
    ("human", "being"),
    ("human", "beings"),
    ("well", "being"),
    ("necessary", "being"),
    ("perfect", "being"),
    ("supreme", "being"),
    ("other", "mind"),
    ("other", "minds"),
    ("same", "thing"),
    ("possible", "world"),
    ("possible", "worlds"),
];

/// Stopwords that are subjects in philosophy. Alone they only count in a title: every abstract is full of them.
const SUBJECT_STOPWORDS: &[&str] = &[
    "being", "will", "nothing", "something", "one", "many", "self", "now", "other", "same", "why",
];

/// In a title that names a person, these say it is a study of the thought and not a novel about the thinker.
const STUDY_WORDS: &[&str] = &[
    "philosophy", "philosophical", "philosopher", "metaphysics", "metaphysical", "ontology", "ethics", "ethical",
    "logic", "epistemology", "aesthetics", "theology", "companion", "critique", "commentary", "theory", "thought",
    "philosophie", "metaphysik", "ethik", "logik", "filosofia", "metafisica", "etica", "metaphysique", "ethique",
];

/// What else a subject may be called in brackets: "Wonder (emotion)".
const SUBJECT_KINDS: &[&str] = &["religion", "concept", "emotion", "feeling", "virtue", "psychology", "mind"];

/// Medieval thinkers are called by the first word of "Anselm of Canterbury", but not when it is one of these.
const FIRST_NAMES: &[&str] = &["william", "john", "thomas", "peter", "henry", "robert", "nicholas", "james", "hugh"];

const SAINT: &[&str] = &["saint", "st", "san", "sankt", "santo", "sant", "sancti"];

/// Why a hit counts as reading about a note. The better reason first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// It shares the note's subject.
    Subject,
    /// It is by or about someone the note names, and says nothing of the subject.
    Person,
}

/// The subjects of one note, ready to compare with many candidates.
#[derive(Clone, Debug, Default)]
pub struct Topics {
    topics: Vec<Topic>,
    people: Vec<Person>,
    /// Titles of the works the note names, without a leading article.
    works: Vec<Vec<String>>,
}

#[derive(Clone, Debug)]
struct Topic {
    /// What has to be found, without repeats.
    parts: Vec<Part>,
    /// Every word in order, without a leading article.
    phrase: Vec<String>,
    /// Something the note mentions, not what it was searched by. One word of it proves less.
    named: bool,
}

/// One word of a topic, or two that belong together.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    words: Vec<String>,
    /// Counts only in the title.
    title_only: bool,
    /// One of [`EVERYDAY`].
    everyday: bool,
    /// Written with a capital, so it may be someone's name ("Heidegger on boredom") and can match an author. "Strong
    /// emergence" has nothing to do with Jeremy Strong.
    name: bool,
}

#[derive(Clone, Debug)]
struct Person {
    /// "kant", or "augustine" for "Augustine of Hippo".
    surname: String,
    /// The other words of the name.
    given: Vec<String>,
    /// Known by a single name: "given" is the place they came from.
    one_name: bool,
}

/// The texts of a candidate, cut into folded words.
struct Hit<'a> {
    c: &'a Candidate,
    /// The whole title.
    title: Vec<String>,
    /// The title without a leading article, a subtitle and a qualifier in brackets.
    main: Vec<String>,
    /// The words in brackets: "magazine" in "Time (magazine)".
    qualifier: Vec<String>,
    /// Title and snippet.
    text: Vec<String>,
    authors: Vec<String>,
    /// From an encyclopedia of philosophy: its titles are often a single word of the topic.
    philosophy: bool,
    /// A paper nobody cites and that says nothing about itself: test uploads look like this.
    bare: bool,
    /// A list of meanings and not an article.
    meanings: bool,
    /// A novel or a story, going by Open Library's subjects. "Time travel" is in the title of many.
    fiction: bool,
    /// Wikipedia's page on a film, a record, a band, a television series and the like.
    show: bool,
}

impl Topics {
    /// What a note was searched by, and the people in it.
    pub fn new<S: AsRef<str>, P: AsRef<str>>(
        queries: impl IntoIterator<Item = S>,
        people: impl IntoIterator<Item = P>,
    ) -> Self {
        Self::of_note("", queries, [""; 0], people)
    }

    /// `lang` is the language of the note (BCP 47), `queries` what it was searched by, `named` the works and concepts
    /// it names, `people` the names in it.
    pub fn of_note<S: AsRef<str>, N: AsRef<str>, P: AsRef<str>>(
        lang: &str,
        queries: impl IntoIterator<Item = S>,
        named: impl IntoIterator<Item = N>,
        people: impl IntoIterator<Item = P>,
    ) -> Self {
        let queries = queries.into_iter().filter_map(|t| Topic::new(t.as_ref(), lang, false));
        let named = named.into_iter().filter_map(|t| Topic::new(t.as_ref(), lang, true));
        let people: Vec<Person> = people.into_iter().filter_map(|p| Person::new(p.as_ref())).collect();
        let topics = queries.chain(named).filter_map(|t| t.without_first_names(&people)).collect();
        Self { topics, people, works: Vec::new() }
    }

    /// Adds the titles of the works the note names. Only then is a page about a film or a record reading about it.
    #[must_use]
    pub fn with_works<S: AsRef<str>>(mut self, works: impl IntoIterator<Item = S>) -> Self {
        self.works.extend(works.into_iter().filter_map(|w| Topic::new(w.as_ref(), "", true)).map(|t| t.phrase));
        self
    }

    /// Whether a candidate is about one of the topics, or by or about one of the people. Without any topic nothing is
    /// known, and nothing is dropped.
    ///
    /// - The whole topic in the title is enough ("The Problem of Evil").
    /// - A topic of several parts needs two thirds of them, at most three, in title, snippet or authors.
    /// - A topic of one part ("boredom") needs a title that names nothing else ("A Philosophy of Boredom"), or that has
    ///   it while something else from the note turns up too.
    /// - An entry of the philosophy encyclopedias needs one part in its title, and another in its text. What their
    ///   search shows of an entry are the sentences that hold the words asked for, so without the title only the whole
    ///   topic or three parts of it count.
    /// - Names: a first name is no part of a topic, so "Sylvie Weil" is not about "Simone Weil on attention".
    /// - Books by one of the people count whatever their title ("Kritik der reinen Vernunft").
    #[must_use]
    pub fn covers(&self, c: &Candidate) -> bool {
        self.fit(c).is_some()
    }

    /// Why [`Topics::covers`] keeps a candidate; `None` when it does not.
    #[must_use]
    pub fn fit(&self, c: &Candidate) -> Option<Fit> {
        if self.topics.is_empty() && self.people.is_empty() {
            return Some(Fit::Subject);
        }
        let hit = Hit::new(c);
        if hit.show {
            return self.works.contains(&hit.main).then_some(Fit::Subject);
        }
        if hit.meanings || (hit.bare && hit.title.len() < 2) {
            return None;
        }
        if self.topics.iter().any(|t| self.topic_covers(t, &hit)) {
            return Some(Fit::Subject);
        }
        self.people.iter().filter_map(|p| self.person_fit(p, &hit)).min()
    }

    fn topic_covers(&self, t: &Topic, hit: &Hit<'_>) -> bool {
        let everyday = t.phrase.len() < 2 || (t.parts.len() == 1 && t.parts[0].title_only);
        let in_title = !everyday && contains_phrase(&hit.title, &t.phrase);
        if hit.fiction {
            // Only the novel the note names.
            return t.named && hit.main == t.phrase;
        }
        if in_title {
            return true;
        }
        match t.parts.as_slice() {
            [] => hit.is_called(&t.phrase),
            [only] => {
                hit.is_called(&only.words)
                    || (hit.titled(only)
                        && (only.words.len() > 1
                            || (hit.philosophy && !t.named)
                            || hit.is_study_of(only)
                            || self.something_else(only, hit).unwrap_or(!hit.bare)))
            }
            parts => {
                let found = parts.iter().filter(|p| hit.has(p)).count();
                let enough = found >= (2 * parts.len()).div_ceil(3).min(ENOUGH);
                if !hit.philosophy {
                    return enough;
                }
                if parts.iter().any(|p| hit.titled(p)) {
                    return enough || found >= 2 || hit.c.resource.snippet.is_none() || hit.is_only_about(parts);
                }
                enough && (found >= ENOUGH || contains_phrase(&hit.text, &t.phrase))
            }
        }
    }

    /// Whether anything else the note is about turns up in the hit; `None` when the note has nothing else.
    fn something_else(&self, than: &Part, hit: &Hit<'_>) -> Option<bool> {
        let mut any = false;
        for p in self.topics.iter().flat_map(|t| &t.parts) {
            if p.words.iter().any(|w| than.words.iter().any(|o| same_word(w, o))) {
                continue;
            }
            any = true;
            if hit.has(p) {
                return Some(true);
            }
        }
        for person in &self.people {
            any = true;
            if has(&hit.text, &person.surname) || has(&hit.authors, &person.surname) {
                return Some(true);
            }
        }
        any.then_some(false)
    }

    fn person_fit(&self, p: &Person, hit: &Hit<'_>) -> Option<Fit> {
        let name: Vec<&String> = p.given.iter().chain([&p.surname]).collect();
        let on_topic = || {
            self.topics
                .iter()
                .flat_map(|t| &t.parts)
                .any(|part| !part.words.iter().any(|w| name.iter().any(|n| same_word(n, w))) && hit.has(part))
        };
        let r = &hit.c.resource;
        if r.authors.iter().any(|a| p.is(&words_of(a))) {
            if on_topic() {
                return Some(Fit::Subject);
            }
            // Many people publish under one surname, so a paper has to be on the subject as well.
            return (r.kind != ResourceKind::Paper).then_some(Fit::Person);
        }
        if hit.fiction || !has(&hit.title, &p.surname) {
            return None;
        }
        if r.kind == ResourceKind::Encyclopedia && !hit.philosophy && hit.is_page_on_someone(p) {
            // Wikipedia has a page on everyone called Lewis.
            return hit.is_page_on(p).then_some(Fit::Person);
        }
        if on_topic() {
            return Some(Fit::Subject);
        }
        let only_the_name = hit.main.iter().all(|w| name.iter().any(|n| same_word(n, w)));
        (hit.philosophy || only_the_name || hit.title.iter().any(|w| STUDY_WORDS.contains(&w.as_str())))
            .then_some(Fit::Person)
    }
}

impl Topic {
    fn new(text: &str, note_lang: &str, named: bool) -> Option<Self> {
        // One word is not evidence of a language: the name "Simone Weil" holds the German "weil".
        let lang = guess_lang_of(text, 2);
        // A short query may hold a single small word ("Wesen der Zeit"); the note says in which language.
        let note_lang = note_lang.split('-').next().unwrap_or_default().to_lowercase();
        let small = |raw: &str| {
            raw.starts_with(char::is_lowercase)
                && LANGS.contains(&note_lang.as_str())
                && content_words(raw, &note_lang).is_empty()
        };
        let mut phrase = Vec::new();
        let mut content = Vec::new();
        let mut capital = Vec::new();
        for raw in words(text) {
            if let Some(w) = fold_words(raw) {
                content.push(!content_words(raw, lang).is_empty() && !small(raw));
                capital.push(raw.starts_with(char::is_uppercase));
                phrase.push(w);
            }
        }
        if phrase.len() > 1 && ARTICLES.contains(&phrase[0].as_str()) {
            phrase.remove(0);
            content.remove(0);
            capital.remove(0);
        }
        if phrase.is_empty() {
            return None;
        }
        let mut parts = Self::parts(&phrase, &content, true);
        if parts.is_empty() {
            // "The concept of a question" has nothing but such words; then they are the subject.
            parts = Self::parts(&phrase, &content, false);
        }
        for p in &mut parts {
            p.name = p.words.len() == 1 && phrase.iter().zip(&capital).any(|(w, capital)| *capital && *w == p.words[0]);
        }
        Some(Self { parts, phrase, named })
    }

    /// The topic without the first names of `people`: "Hannah Arendt on natality" asks for Arendt and natality.
    /// `None` when nothing but the name is left; whether a hit is by or about someone is [`Topics::person_fit`]'s to say.
    fn without_first_names(mut self, people: &[Person]) -> Option<Self> {
        for p in people.iter().filter(|p| !p.given.is_empty()) {
            let is = |part: &Part, name: &String| part.words.len() == 1 && part.words[0] == *name;
            if self.parts.iter().any(|part| is(part, &p.surname)) {
                self.parts.retain(|part| !p.given.iter().any(|g| is(part, g)));
                if self.parts.len() == 1 {
                    return None;
                }
            }
        }
        Some(self)
    }

    fn parts(phrase: &[String], content: &[bool], skip_empty: bool) -> Vec<Part> {
        let part = |words: Vec<String>, title_only, everyday| Part { words, title_only, everyday, name: false };
        let is = |i: usize, list: &[&str]| phrase.get(i).is_some_and(|w| list.contains(&w.as_str()));
        // "of nature", "of a question".
        let after_of =
            |i: usize| (i > 0 && is(i - 1, OF)) || (i > 1 && is(i - 1, ARTICLES) && is(i - 2, OF));
        let mut parts: Vec<Part> = Vec::new();
        let mut i = 0;
        while i < phrase.len() {
            let w = phrase[i].as_str();
            if let Some(next) = phrase.get(i + 1)
                && PAIRS.contains(&(w, next.as_str()))
            {
                parts.push(part(vec![w.to_owned(), next.clone()], false, false));
                i += 2;
                continue;
            }
            let is_in = |list: &[&str]| in_list(w, list);
            let empty = skip_empty
                && (is_in(FIELDS)
                    || (!after_of(i) && (is_in(EMPTY_WORDS) || (is_in(LEADING_WORDS) && is(i + 1, OF))))
                    // "identity over time" is about identity.
                    || (w == "time" && i > 0 && is(i - 1, &["over", "through", "across"])));
            let everyday = is_in(EVERYDAY);
            if content[i] && !empty {
                parts.push(part(vec![w.to_owned()], SUBJECT_STOPWORDS.contains(&w), everyday));
            } else if !content[i] && SUBJECT_STOPWORDS.contains(&w) {
                parts.push(part(vec![w.to_owned()], true, everyday));
            }
            i += 1;
        }
        let mut seen: HashSet<Vec<String>> = HashSet::new();
        parts.retain(|p| seen.insert(p.words.clone()));
        parts
    }
}

impl Person {
    fn new(name: &str) -> Option<Self> {
        let mut all = words_of(name);
        while all.len() > 1 && all.last().is_some_and(|w| NAME_SUFFIXES.contains(&w.as_str())) {
            all.pop();
        }
        // "Augustine of Hippo" is called Augustine; "Simone de Beauvoir" is called Beauvoir.
        let last = all.len().checked_sub(1)?;
        let (at, one_name) = match all.iter().position(|w| w == "of") {
            Some(i) if i > 0 && !FIRST_NAMES.contains(&all[i - 1].as_str()) => (i - 1, true),
            _ => (last, false),
        };
        let surname = all.remove(at);
        all.retain(|w| !OF.contains(&w.as_str()));
        Some(Self { surname, given: all, one_name })
    }

    /// Whether `author` can be this person: the surname, and no first names that contradict each other.
    fn is(&self, author: &[String]) -> bool {
        if !author.contains(&self.surname) {
            return false;
        }
        let mut others = author.iter().filter(|w| **w != self.surname && !OF.contains(&w.as_str()));
        if self.one_name {
            // "Saint Augustine", but not "Augustine Birrell".
            return others.all(|w| SAINT.contains(&w.as_str()) || self.given.contains(w));
        }
        let others: Vec<&String> = others.collect();
        if others.is_empty() {
            return true;
        }
        if self.given.is_empty() {
            // Immanuel Kant, Saint Augustine of Hippo and Seneca the Younger, but not Frank Herbert for a Frank.
            let ends = |w: &String| NAME_SUFFIXES.contains(&w.as_str()) || SAINT.contains(&w.as_str());
            let by_place = |w: &String| OF.contains(&w.as_str()) || ARTICLES.contains(&w.as_str());
            return author.iter().enumerate().any(|(i, w)| {
                let rest = &author[i + 1..];
                *w == self.surname && (rest.iter().all(ends) || rest.first().is_some_and(by_place))
            });
        }
        let initial = |w: &str| w.chars().next();
        self.given.iter().any(|g| others.iter().any(|o| initial(g) == initial(o)))
    }
}

impl<'a> Hit<'a> {
    fn new(c: &'a Candidate) -> Self {
        let r = &c.resource;
        let title = words_of(&r.title);
        let (head, qualifier) = match r.title.split_once('(') {
            Some((head, rest)) if !head.trim().is_empty() => (head, words_of(rest.split(')').next().unwrap_or(rest))),
            _ => (r.title.as_str(), Vec::new()),
        };
        let head = head.split([':', ';', '\u{2014}']).find(|h| !h.trim().is_empty()).unwrap_or(head);
        let mut main = words_of(head);
        if main.len() > 1 && ARTICLES.contains(&main[0].as_str()) {
            main.remove(0);
        }
        let snippet = r.snippet.as_deref().unwrap_or_default();
        let subjects = match snippet.strip_prefix("Subjects:") {
            Some(list) if r.kind == ResourceKind::Book => words_of(list),
            _ => Vec::new(),
        };
        let lower = snippet.to_lowercase();
        let abstract_words = r.snippet.as_deref().map_or(0, |s| words(s).len());
        Self {
            c,
            meanings: qualifier.iter().any(|q| q.starts_with("disambig") || q.starts_with("begriffskl"))
                || (r.kind == ResourceKind::Encyclopedia && MEANINGS.iter().any(|m| lower.contains(m))),
            fiction: subjects.iter().any(|w| ["fiction", "novel", "novels"].contains(&w.as_str()))
                && !subjects.iter().any(|w| w == "criticism" || w.starts_with("philosoph")),
            show: r.kind == ResourceKind::Encyclopedia && (ends_in_show(&qualifier) || is_show(snippet)),
            text: title.iter().cloned().chain(words_of(snippet)).collect(),
            authors: r.authors.iter().flat_map(|a| words_of(a)).collect(),
            title,
            main,
            qualifier,
            philosophy: c.ranks.iter().any(|(s, _, _)| matches!(s, SourceId::Sep | SourceId::Iep)),
            bare: r.kind == ResourceKind::Paper && r.citations.unwrap_or(0) < 5 && abstract_words < 8,
        }
    }

    /// The title is this and nothing else. "Grounding (metaphysics)" is called grounding; "Time (magazine)" is not
    /// what a note on time means.
    fn is_called(&self, words: &[String]) -> bool {
        let same = |(a, b): (&String, &String)| if words.len() == 1 { same_name(a, b) } else { same_word(a, b) };
        self.main.len() == words.len()
            && self.main.iter().zip(words).all(same)
            && (self.qualifier.is_empty()
                || self.qualifier.iter().any(|q| STUDY_WORDS.contains(&q.as_str()) || SUBJECT_KINDS.contains(&q.as_str())))
    }

    /// The title names nothing but parts of the topic and the field: "Nominalism in Metaphysics".
    fn is_only_about(&self, parts: &[Part]) -> bool {
        const JOINING: &[&str] = &["in", "and", "on", "to", "for"];
        self.main.iter().all(|w| {
            [JOINING, OF, ARTICLES, STUDY_WORDS, EMPTY_WORDS, LEADING_WORDS].iter().any(|list| in_list(w, list))
                || parts.iter().flat_map(|p| &p.words).any(|p| same_name(p, w))
        })
    }

    /// "A Philosophy of Boredom", "Theories of Vagueness".
    fn is_study_of(&self, p: &Part) -> bool {
        !self.bare
            && self.qualifier.is_empty()
            && self.is_only_about(std::slice::from_ref(p))
            && (!p.everyday || self.title.iter().any(|w| FIELDS.contains(&w.as_str())))
    }

    /// The title looks like a name that ends, or begins, with the person's: "Matthew Lewis (actor)", "Augustine of
    /// Hippo".
    fn is_page_on_someone(&self, p: &Person) -> bool {
        let first = self.main.first() == Some(&p.surname)
            && self.main.get(1).is_none_or(|w| OF.contains(&w.as_str()));
        first || (self.main.len() <= 5 && self.main.last() == Some(&p.surname))
    }

    /// The page is about this very person, as far as title and snippet tell.
    fn is_page_on(&self, p: &Person) -> bool {
        let thinker = |w: &String| THINKERS.iter().any(|t| w.starts_with(t));
        if !self.qualifier.is_empty() && !self.qualifier.iter().any(thinker) {
            return false;
        }
        let short = |a: &str, b: &str| (a.chars().count() == 1 || b.chars().count() == 1) && a.chars().next() == b.chars().next();
        let others: Vec<&String> =
            self.main.iter().filter(|w| **w != p.surname && !OF.contains(&w.as_str())).collect();
        if !p.given.is_empty() && !others.is_empty() {
            return p.given.iter().any(|g| others.iter().any(|o| *o == g || short(o, g)));
        }
        // Only the surname to go by.
        self.c.resource.snippet.is_none()
            || self.qualifier.iter().any(thinker)
            || self.text.iter().take_while(|w| !KIN.contains(&w.as_str())).any(thinker)
    }

    fn titled(&self, p: &Part) -> bool {
        match p.words.as_slice() {
            // Other small words may come between the two: "Freedom of the Will".
            [first, second] => self.title.iter().enumerate().any(|(i, w)| {
                same_word(w, first)
                    && self.title[i + 1..]
                        .iter()
                        .find(|w| !OF.contains(&w.as_str()) && !ARTICLES.contains(&w.as_str()))
                        .is_some_and(|w| same_word(w, second))
            }),
            words => words.iter().all(|w| has(&self.title, w)),
        }
    }

    fn has(&self, p: &Part) -> bool {
        self.titled(p)
            || (!p.title_only && (self.philosophy || !p.everyday) && contains_phrase(&self.text, &p.words))
            || (p.name && has(&self.authors, &p.words[0]))
    }
}

/// Whether the last of `words` is a film, a record or the like: "American rock band".
fn ends_in_show(words: &[String]) -> bool {
    let Some((last, before)) = words.split_last() else { return false };
    SHOWS.contains(&last.as_str())
        || SHOW_PAIRS
            .iter()
            .any(|(w, after)| w == last && before.last().is_some_and(|b| after.contains(&b.as_str())))
}

/// Whether an article begins by saying that its subject is one: "To the Wonder is a 2012 American experimental
/// romantic drama film written and directed by Terrence Malick".
fn is_show(snippet: &str) -> bool {
    /// What follows the thing itself.
    const THEN: &[&str] = &[
        "by", "from", "in", "that", "which", "who", "with", "about", "on", "for", "set", "written", "directed",
        "produced", "created", "developed", "published", "released", "recorded", "performed", "founded", "formed",
        "based", "starring", "featuring", "and", "or", "owned", "distributed",
    ];
    // The other languages put their adjectives behind it: "est un film am\u{e9}ricain r\u{e9}alis\u{e9} par".
    const IS: &[(&str, bool)] = &[
        ("is", true), ("was", true), ("are", true), ("were", true), ("ist", false), ("war", false), ("est", false),
        ("es", false), ("fue", false), ("\u{e8}", false), ("\u{e9}", false),
    ];
    let mut rest = snippet.split_whitespace();
    let Some(english) = rest.by_ref().take(60).find_map(|w| IS.iter().find(|(is, _)| *is == w)).map(|(_, e)| *e) else {
        return false;
    };
    let mut what: Vec<String> = Vec::new();
    for w in rest.take(16) {
        let folded = words_of(w);
        if folded.iter().any(|w| THEN.contains(&w.as_str()) || OF.contains(&w.as_str())) {
            break;
        }
        what.extend(folded);
        if w.ends_with([',', '.', ';', ':']) && !w.ends_with("U.S.") {
            break;
        }
    }
    // Sartre's "Nausea is a philosophical novel" is reading for a philosopher.
    !what.iter().any(|w| w.starts_with("philosoph") || w.starts_with("filosof"))
        && if english { ends_in_show(&what) } else { (1..=what.len()).any(|n| ends_in_show(&what[..n])) }
}

/// Whether `list` has the word or what it is the plural of.
fn in_list(w: &str, list: &[&str]) -> bool {
    list.contains(&w)
        || w.strip_suffix('s').is_some_and(|one| list.contains(&one))
        || w.strip_suffix("ies").is_some_and(|stem| list.contains(&format!("{stem}y").as_str()))
}

fn has(text: &[String], word: &str) -> bool {
    text.iter().any(|w| same_word(w, word))
}

fn contains_phrase(text: &[String], phrase: &[String]) -> bool {
    !phrase.is_empty()
        && text
            .windows(phrase.len())
            .any(|w| w.iter().zip(phrase).all(|(a, b)| same_word(a, b)))
}

/// The same thing named: equal, a plural, or "conscious" and "consciousness". For titles of one word, where
/// [`same_word`] would take "Griefer" for grief.
fn same_name(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.strip_prefix(short).is_some_and(|end| matches!(end, "" | "s" | "ness"))
}

/// Equal up to an ending: "mind" and "minds", "determinism" and "deterministic", "conscious" and "consciousness".
/// The shorter word may lose its last letter and the longer one have four more, so "mere" is not "mereology".
fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (la, lb) = (a.chars().count(), b.chars().count());
    let (short, long) = (la.min(lb), la.max(lb));
    if long - short > 4 {
        return false;
    }
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    if short < 4 {
        // Short words only take a plural: "art" and "arts", not "art" and "artery".
        return short == 3 && common == 3 && long == 4 && (a.ends_with('s') || b.ends_with('s'));
    }
    common >= 4 && common + 1 >= short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_endings() {
        for (a, b) in [
            ("mind", "minds"),
            ("determinism", "deterministic"),
            ("conscious", "consciousness"),
            ("nothing", "nothingness"),
            ("causal", "causation"),
            ("boredom", "bored"),
            ("art", "arts"),
            ("time", "time"),
        ] {
            assert!(same_word(a, b) && same_word(b, a), "{a} / {b}");
        }
        for (a, b) in [
            ("mere", "mereology"),
            ("contract", "contrast"),
            ("art", "artery"),
            ("mind", "mining"),
            ("self", "shelf"),
            ("form", "formaldehyde"),
            ("is", "its"),
        ] {
            assert!(!same_word(a, b) && !same_word(b, a), "{a} / {b}");
        }
    }

    #[test]
    fn films_and_the_like() {
        for yes in [
            "To the Wonder is a 2012 American experimental romantic drama film written and directed by Terrence Malick.",
            "Persistence of Time is the fifth studio album by American thrash metal band Anthrax.",
            "Free-Will is an independent record label, based in Tokyo.",
            "The Good Place is an American fantasy-comedy television series created by Michael Schur.",
            "Being are an English rock band.",
            "Braid is a puzzle-platform video game.",
            "Le temps est un film am\u{e9}ricain r\u{e9}alis\u{e9} par quelqu'un.",
            "La calle de Serrano es una calle de Madrid.",
        ] {
            assert!(is_show(yes), "{yes}");
        }
        for no in [
            "",
            "Free will is the capacity to choose between different possible courses of action.",
            "The prisoner's dilemma is a game theory thought experiment involving two rational agents.",
            "A language-game is a philosophical concept developed by Ludwig Wittgenstein.",
            "The Loeb Classical Library is a series of books.",
            "Nausea is a philosophical novel by the existentialist philosopher Jean-Paul Sartre.",
            "Auteur theory is a view in film criticism.",
            "The A series and the B series are two descriptions of the order among events.",
            "Boredom was first named in English in a novel by Dickens.",
        ] {
            assert!(!is_show(no), "{no}");
        }
    }

    fn parts(topic: &str) -> Vec<String> {
        Topic::new(topic, "en", false).map(|t| t.parts.iter().map(|p| p.words.join(" ")).collect()).unwrap_or_default()
    }

    #[test]
    fn what_a_topic_is_about() {
        assert_eq!(parts("the mind-body problem"), ["mind", "body"]);
        assert_eq!(parts("problem of universals"), ["universals"]);
        assert_eq!(parts("nature of time"), ["time"]);
        assert_eq!(parts("laws of nature"), ["laws", "nature"]);
        assert_eq!(parts("human nature"), ["human", "nature"]);
        assert_eq!(parts("free will and determinism"), ["free will", "determinism"]);
        assert_eq!(parts("psychological continuity theory"), ["psychological", "continuity"]);
        assert_eq!(parts("being"), ["being"]);
        assert_eq!(parts("l'éternel retour"), ["eternel", "retour"]);
        assert_eq!(parts("the concept of a question"), ["question"]);
        assert_eq!(parts("personal identity over time"), ["personal", "identity"]);
        assert_eq!(parts("existence ontology"), ["existence"]);
        assert_eq!(parts("ontological argument"), ["ontological"]);
        assert_eq!(parts("philosophy of time"), ["time"]);
        assert_eq!(parts("metaphysics"), ["metaphysics"]);
        assert_eq!(parts("problem"), ["problem"]);
        assert!(Topic::new(" ?! ", "en", false).is_none());
    }

    #[test]
    fn small_words_of_other_languages() {
        let parts = |topic, lang| -> Vec<String> {
            Topic::new(topic, lang, false).unwrap().parts.iter().map(|p| p.words.join(" ")).collect()
        };
        assert_eq!(parts("Wesen der Zeit", "de"), ["zeit"]);
        assert_eq!(parts("mémoire et durée", "fr-FR"), ["memoire", "duree"]);
        assert_eq!(parts("Simone Weil", "de"), ["simone", "weil"]);
        assert_eq!(parts("ethics of war", "en"), ["ethics", "war"]);
    }

    #[test]
    fn titles_of_one_word() {
        assert!(same_name("grief", "grief") && same_name("universals", "universal"));
        assert!(same_name("conscious", "consciousness"));
        assert!(!same_name("grief", "griefer") && !same_name("beauty", "beautician") && !same_name("run", "runnings"));
    }

    #[test]
    fn names() {
        let p = Person::new("Augustine of Hippo").unwrap();
        assert_eq!(p.surname, "augustine");
        assert!(p.is(&words_of("Saint Augustine")) && p.is(&words_of("Augustine, of Hippo")) && !p.is(&words_of("Augustine Birrell")));
        let p = Person::new("William of Ockham").unwrap();
        assert!(p.is(&words_of("William of Ockham")) && p.is(&words_of("Ockham")) && !p.is(&words_of("William James")));
        let p = Person::new("Baruch Spinoza").unwrap();
        assert!(p.is(&words_of("Benedictus de Spinoza")) && p.is(&words_of("Spinoza")) && !p.is(&words_of("Karl Spinoza")));
        let p = Person::new("Kant").unwrap();
        assert!(p.is(&words_of("Immanuel Kant")) && !p.is(&words_of("Georg Kantor")));
        assert!(Person::new("...").is_none());
    }
}
