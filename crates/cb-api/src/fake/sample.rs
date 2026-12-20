//! `sample_script()`: 60 varied entries (quotations from public-domain authors, including misattributed and disputed
//! ones, excerpts, the user's own thoughts, questions, observations, references and insights, a few in French,
//! German and Latin), two dialogues, a small library and one question.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cb_types::{
    Analysis, AttributionStatus, AuthorBasis, Challenge, ContextReport, DialogueId, DialogueMode,
    DialogueView, DocId, Domain, EntryDetail, EntryId, EntryKind, EntryOrigin, EntryStatus,
    EntrySummary, GenMetrics, HeadlinePref, HostState, InsertKind, LibraryNodeView, LinkKind,
    ModelProvenance, NearDuplicate, OriginalText, Placement, Provenance, QuestionId,
    QuoteAttribution, QuoteParts, RefineStyle, Refinement, RefinementId, RefinementKind,
    RefinementStatus, RelatedEntry, Seed, Stage, StageState, StageView, StatedSource,
    SuggestionState, TagView, TextAuthor, Timestamp, Turn, TurnId, TurnRole, TurnStatus, UserQuestion,
};
use jiff::SignedDuration;

use super::FakeScript;
use super::dialogue::mode_state;
use super::enrich::{fake_resources, rephrase};
use super::text;

/// Root of the sample library (a space in the path on purpose).
pub(super) const SAMPLE_ROOT: &str = r"C:\Common Sample\Library";

/// The model the sample's enrichment and dialogues claim to have used.
const SAMPLE_MODEL: &str = "qwen3.5:9b";

struct Sample {
    kind: EntryKind,
    text: &'static str,
    author: Option<&'static str>,
    work: Option<&'static str>,
    locator: Option<&'static str>,
    tags: &'static [&'static str],
    attribution: Option<AttributionStatus>,
    language: &'static str,
}

const fn quote(
    text: &'static str,
    author: &'static str,
    work: Option<&'static str>,
    locator: Option<&'static str>,
    tags: &'static [&'static str],
) -> Sample {
    Sample {
        kind: EntryKind::Quote,
        text,
        author: Some(author),
        work,
        locator,
        tags,
        attribution: Some(AttributionStatus::Verified),
        language: "en",
    }
}

const fn own(kind: EntryKind, text: &'static str, tags: &'static [&'static str]) -> Sample {
    Sample {
        kind,
        text,
        author: None,
        work: None,
        locator: None,
        tags,
        attribution: None,
        language: "en",
    }
}

const fn with(mut s: Sample, attribution: AttributionStatus, language: &'static str) -> Sample {
    s.attribution = Some(attribution);
    s.language = language;
    s
}

const fn excerpt(
    text: &'static str,
    author: &'static str,
    work: &'static str,
    tags: &'static [&'static str],
) -> Sample {
    Sample {
        kind: EntryKind::Excerpt,
        text,
        author: Some(author),
        work: Some(work),
        locator: None,
        tags,
        attribution: Some(AttributionStatus::Verified),
        language: "en",
    }
}

const fn reference(
    text: &'static str,
    author: &'static str,
    work: &'static str,
    tags: &'static [&'static str],
) -> Sample {
    Sample {
        kind: EntryKind::Reference,
        text,
        author: Some(author),
        work: Some(work),
        locator: None,
        tags,
        attribution: None,
        language: "en",
    }
}

/// Index of the thought that entry 58 nearly duplicates.
const DUPLICATED: usize = 24;

const SAMPLES: [Sample; 60] = [
    // 0-19: quotations
    quote(
        "We suffer more often in imagination than in reality.",
        "Seneca",
        Some("Moral Letters to Lucilius"),
        Some("Letter 13"),
        &["stoicism", "fear"],
    ),
    quote(
        "It is not that we have a short time to live, but that we waste a lot of it.",
        "Seneca",
        Some("On the Shortness of Life"),
        Some("1"),
        &["stoicism", "time"],
    ),
    quote(
        "The universe is change; our life is what our thoughts make it.",
        "Marcus Aurelius",
        Some("Meditations"),
        Some("4.3"),
        &["stoicism", "change"],
    ),
    quote(
        "The soul becomes dyed with the colour of its thoughts.",
        "Marcus Aurelius",
        Some("Meditations"),
        Some("5.16"),
        &["stoicism", "thinking"],
    ),
    quote(
        "Men are disturbed not by things, but by the views which they take of things.",
        "Epictetus",
        Some("Enchiridion"),
        Some("5"),
        &["stoicism", "judgment"],
    ),
    quote(
        "All of humanity's problems stem from man's inability to sit quietly in a room alone.",
        "Blaise Pascal",
        Some("Pensées"),
        Some("139"),
        &["attention", "boredom"],
    ),
    quote(
        "I went to the woods because I wished to live deliberately.",
        "Henry David Thoreau",
        Some("Walden"),
        None,
        &["simplicity", "attention"],
    ),
    quote(
        "Trust thyself: every heart vibrates to that iron string.",
        "Ralph Waldo Emerson",
        Some("Self-Reliance"),
        None,
        &["self-reliance"],
    ),
    quote(
        "Reading maketh a full man; conference a ready man; and writing an exact man.",
        "Francis Bacon",
        Some("Of Studies"),
        None,
        &["reading", "writing"],
    ),
    quote(
        "The chief glory of every people arises from its authors.",
        "Samuel Johnson",
        Some("Preface to A Dictionary of the English Language"),
        None,
        &["writing", "language"],
    ),
    with(
        quote(
            "If you have a garden in your library, everything will be complete.",
            "Cicero",
            Some("Letters to Friends"),
            Some("9.4"),
            &["reading", "books"],
        ),
        AttributionStatus::AttributedOnly,
        "en",
    ),
    quote(
        "Everyone complains of his memory, and nobody complains of his judgment.",
        "La Rochefoucauld",
        Some("Maxims"),
        Some("89"),
        &["memory", "judgment"],
    ),
    quote(
        "You cannot step twice into the same river.",
        "Heraclitus",
        None,
        Some("Fragment 91"),
        &["change", "river"],
    ),
    with(
        quote(
            "Be the change you wish to see in the world.",
            "Mahatma Gandhi",
            None,
            None,
            &["change", "quotation"],
        ),
        AttributionStatus::Misattributed,
        "en",
    ),
    with(
        quote(
            "Insanity is doing the same thing over and over and expecting different results.",
            "Albert Einstein",
            None,
            None,
            &["quotation"],
        ),
        AttributionStatus::Misattributed,
        "en",
    ),
    with(
        quote(
            "Nothing is so firmly believed as what we least know.",
            "Michel de Montaigne",
            Some("Essays"),
            Some("I.32"),
            &["belief", "knowledge"],
        ),
        AttributionStatus::Disputed,
        "en",
    ),
    with(
        quote(
            "Je pense, donc je suis.",
            "René Descartes",
            Some("Discours de la méthode"),
            Some("IV"),
            &["philosophie"],
        ),
        AttributionStatus::Verified,
        "fr",
    ),
    with(
        quote(
            "Ich weiß, dass ich nichts weiß.",
            "Sokrates",
            None,
            None,
            &["wissen"],
        ),
        AttributionStatus::AttributedOnly,
        "de",
    ),
    with(
        quote(
            "Festina lente.",
            "Augustus",
            None,
            None,
            &["latin", "patience"],
        ),
        AttributionStatus::AttributedOnly,
        "la",
    ),
    with(
        quote(
            "Nulla dies sine linea.",
            "Pliny the Elder",
            Some("Naturalis Historia"),
            Some("35.84"),
            &["latin", "writing"],
        ),
        AttributionStatus::Conflict,
        "la",
    ),
    // 20-22: excerpts
    excerpt(
        "Our life is frittered away by detail. An honest man has hardly need to count more than his ten fingers, or in extreme cases he may add his ten toes, and lump the rest. Simplicity, simplicity, simplicity!",
        "Henry David Thoreau",
        "Walden",
        &["simplicity", "attention"],
    ),
    excerpt(
        "Nowhere is the man who is everywhere. When a person spends all his time in foreign travel, he ends by having many acquaintances, but no friends.",
        "Seneca",
        "Moral Letters to Lucilius",
        &["stoicism", "attention"],
    ),
    excerpt(
        "Books are the best of things, well used; abused, among the worst.",
        "Ralph Waldo Emerson",
        "The American Scholar",
        &["reading", "books"],
    ),
    // 23-39: the user's own thoughts
    own(
        EntryKind::Thought,
        "A commonplace book is a conversation with my past self; the margins are where I argue back.",
        &["commonplace", "writing"],
    ),
    own(
        EntryKind::Thought,
        "I keep quotations not because they are true but because they are useful to think against.",
        &["reading", "thinking"],
    ),
    own(
        EntryKind::Thought,
        "Writing a sentence slowly is a way of finding out what I believe.",
        &["writing"],
    ),
    own(
        EntryKind::Thought,
        "Attention is the scarcest thing I own, and I spend it without a budget.",
        &["attention"],
    ),
    own(
        EntryKind::Thought,
        "boredom might really be the mind clearing its desk before new work",
        &["boredom", "attention"],
    ),
    own(
        EntryKind::Thought,
        "Most of my good ideas arrive while walking; most of my bad ones arrive while scrolling.",
        &["walking", "attention"],
    ),
    own(
        EntryKind::Thought,
        "Rereading old notes shows me which ideas lasted and which were just moods.",
        &["memory", "notes"],
    ),
    own(
        EntryKind::Thought,
        "An essay should end one step further than where it planned to stop.",
        &["essays", "writing"],
    ),
    own(
        EntryKind::Thought,
        "collecting is easy, connecting is the actual work",
        &["notes", "thinking"],
    ),
    own(
        EntryKind::Thought,
        "The best notes are written for a stranger who happens to be me in a year.",
        &["notes"],
    ),
    own(
        EntryKind::Thought,
        "i don't trust an argument i can't summarize in two sentences",
        &["thinking", "argument"],
    ),
    own(
        EntryKind::Thought,
        "Every draft has one paragraph that is secretly the real beginning.",
        &["writing", "drafts"],
    ),
    own(
        EntryKind::Thought,
        "Reading without notes is like walking without footprints: pleasant, but I can't retrace the route.",
        &["reading", "notes"],
    ),
    own(
        EntryKind::Thought,
        "Deadlines sharpen a sentence more than any style guide.",
        &["writing"],
    ),
    own(
        EntryKind::Thought,
        "A quotation is borrowed authority; I should still check the loan.",
        &["quotation", "sources"],
    ),
    own(
        EntryKind::Thought,
        "When I can't name the objection, I haven't understood the claim.",
        &["thinking", "argument"],
    ),
    with(
        own(
            EntryKind::Thought,
            "Écrire, c'est penser deux fois.",
            &["écriture"],
        ),
        AttributionStatus::NotFound,
        "fr",
    ),
    // 40-45: questions
    own(
        EntryKind::Question,
        "What makes a note worth keeping after a year?",
        &["notes"],
    ),
    own(
        EntryKind::Question,
        "Is attention a resource, or a relationship?",
        &["attention"],
    ),
    own(
        EntryKind::Question,
        "Why do quotations get misattributed to famous people?",
        &["quotation"],
    ),
    own(
        EntryKind::Question,
        "Can boredom be practised?",
        &["boredom"],
    ),
    own(
        EntryKind::Question,
        "What would a commonplace book look like if it were designed for disagreement?",
        &["commonplace"],
    ),
    own(
        EntryKind::Question,
        "Does handwriting change what I remember?",
        &[],
    ),
    // 46-50: observations
    own(
        EntryKind::Observation,
        "The library was nearly silent at eight; by ten, every table had a laptop and no one was reading.",
        &["reading", "attention"],
    ),
    own(
        EntryKind::Observation,
        "Children at the museum spent longer on the bench by the window than on the paintings.",
        &["attention"],
    ),
    own(
        EntryKind::Observation,
        "My notes from March use the word focus fourteen times and never define it.",
        &["notes"],
    ),
    own(
        EntryKind::Observation,
        "The river behind the house is higher this week; the stepping stones are gone.",
        &["river", "change"],
    ),
    own(
        EntryKind::Observation,
        "In the café, the man with the paper newspaper finished it; the people with phones never did.",
        &[],
    ),
    // 51-54: references
    reference(
        "Locke on indexing a commonplace book by first letter and vowel.",
        "John Locke",
        "A New Method of Making Common-Place-Books",
        &["commonplace", "history"],
    ),
    reference(
        "Montaigne on the education of children: judgment over learning.",
        "Michel de Montaigne",
        "Essays",
        &["education"],
    ),
    reference(
        "Petrarch's letters on reading the ancients as living friends.",
        "Petrarch",
        "Letters on Familiar Matters",
        &["reading", "history"],
    ),
    reference(
        "Wikiquote's list of misattributed sayings is a useful corrective.",
        "Wikiquote",
        "Misattributed quotations",
        &["quotation", "sources"],
    ),
    // 55-57: insights
    own(
        EntryKind::Insight,
        "Notes become knowledge only when one note can disagree with another.",
        &["notes", "thinking"],
    ),
    own(
        EntryKind::Insight,
        "Attention is not spent like money; it is shaped like a habit.",
        &["attention"],
    ),
    own(
        EntryKind::Insight,
        "A misattributed quotation survives because it is more useful than the truth about it.",
        &["quotation"],
    ),
    // 58-59: a near-duplicate of entry 24, and a last thought
    own(
        EntryKind::Thought,
        "I keep quotations not because they are true, but because they're useful to think against.",
        &["reading"],
    ),
    own(
        EntryKind::Thought,
        "Keep the original; rewrite the copy.",
        &["writing", "notes"],
    ),
];

/// `now` minus `hours`.
fn ago(now: Timestamp, hours: i64) -> Timestamp {
    now.checked_sub(SignedDuration::from_hours(hours))
        .unwrap_or(now)
}

fn provenance(prompt_id: &str) -> ModelProvenance {
    ModelProvenance {
        model: SAMPLE_MODEL.to_owned(),
        digest: None,
        prompt_id: prompt_id.to_owned(),
        prompt_version: 1,
    }
}

fn status_of(i: usize) -> EntryStatus {
    match i {
        _ if i % 13 == 6 => EntryStatus::Failed,
        _ if i % 11 == 4 => EntryStatus::Partial,
        _ if i % 17 == 9 => EntryStatus::Waiting,
        _ if i >= 57 => EntryStatus::New,
        _ => EntryStatus::Ready,
    }
}

fn stages_of(status: EntryStatus, verbatim: bool, at: Timestamp) -> Vec<StageView> {
    let state_for = |stage: Stage| match (status, stage) {
        (EntryStatus::New, _) => StageState::Pending,
        (EntryStatus::Waiting, Stage::Analyze | Stage::Refine) => {
            StageState::Waiting(cb_types::WaitReason::ModelUnavailable)
        }
        (EntryStatus::Failed, _) | (EntryStatus::Partial, Stage::Retrieve) => StageState::Failed {
            error: "OpenAlex didn't answer in time".to_owned(),
            retryable: true,
        },
        (_, Stage::Provenance) if !verbatim => StageState::Skipped("Not a quotation".to_owned()),
        (_, Stage::Annotate) => StageState::Skipped("Annotation is off".to_owned()),
        _ => StageState::Done,
    };
    [
        Stage::Analyze,
        Stage::Refine,
        Stage::Provenance,
        Stage::Retrieve,
        Stage::Annotate,
    ]
    .into_iter()
    .map(|stage| StageView {
        stage,
        state: state_for(stage),
        updated_at: at,
    })
    .collect()
}

fn sample_entry(i: usize, s: &Sample, now: Timestamp, docs: &[(DocId, &str)]) -> EntryDetail {
    let id = EntryId::new();
    let hours = i64::try_from(60 - i).unwrap_or(0) * 19 + i64::try_from(i % 7).unwrap_or(0);
    let created_at = ago(now, hours);
    let updated_at = ago(now, hours - i64::try_from(i % 5).unwrap_or(0));
    let status = status_of(i);
    let verbatim = s.kind.is_verbatim();
    let enriched = matches!(status, EntryStatus::Ready | EntryStatus::Partial);
    let title = text::title_from(s.text);
    let mut tags: Vec<TagView> = s
        .tags
        .iter()
        .map(|t| TagView {
            name: (*t).to_owned(),
            provenance: Provenance::User,
        })
        .collect();
    if enriched && i.is_multiple_of(3) && !s.tags.is_empty() {
        tags.push(TagView {
            name: if verbatim {
                "philosophy".to_owned()
            } else {
                "reflection".to_owned()
            },
            provenance: Provenance::Model,
        });
    }
    let mut refinements = Vec::new();
    if enriched {
        let (kind, refined) = if verbatim {
            let who = s.author.unwrap_or("The writer");
            (
                RefinementKind::Gloss,
                format!("{who} suggests, in plain terms: {}", s.text),
            )
        } else {
            (
                RefinementKind::Rephrase(RefineStyle::Clarify),
                rephrase(s.text, RefineStyle::Clarify),
            )
        };
        refinements.push(Refinement {
            id: RefinementId::new(),
            entry: id,
            original_version: 1,
            kind,
            text: refined,
            provenance: Some(provenance(if verbatim { "gloss" } else { "rephrase" })),
            faith: None,
            status: if i % 9 == 5 {
                RefinementStatus::Flagged
            } else {
                RefinementStatus::Ok
            },
            created_at: updated_at,
        });
    }
    let showing = refinements
        .first()
        .filter(|r| !verbatim && r.status == RefinementStatus::Ok && r.text != s.text)
        .map(|r| r.text.clone());
    let resources = if enriched && (verbatim || i % 3 == 1) {
        let seeds: Vec<String> = s.tags.iter().map(|t| (*t).to_owned()).collect();
        let mut found = fake_resources(&seeds, text::mix(i as u64), verbatim);
        if let Some(first) = found.first_mut().filter(|_| i.is_multiple_of(2)) {
            first.state = SuggestionState::Saved;
        }
        if let Some(last) = found.last_mut().filter(|_| i.is_multiple_of(5)) {
            last.state = SuggestionState::Dismissed;
        }
        found
    } else {
        Vec::new()
    };
    let placements: Vec<Placement> = docs
        .iter()
        .enumerate()
        .filter(|(d, _)| i % 6 == 1 + d % 2 || (i % 10 == 3 && *d == 0))
        .map(|(_, (doc, title))| Placement {
            doc: *doc,
            doc_title: (*title).to_owned(),
            kind: if verbatim {
                InsertKind::Quote
            } else {
                InsertKind::NoteText
            },
        })
        .collect();
    let attribution = if enriched && verbatim {
        s.attribution.map(|status| QuoteAttribution {
            claimed_author: s.author.map(str::to_owned),
            found_author: match status {
                AttributionStatus::Misattributed | AttributionStatus::NotFound => None,
                _ => s.author.map(str::to_owned),
            },
            author_basis: Some(AuthorBasis::WikiquoteVerified),
            work: s.work.map(str::to_owned),
            status,
            similarity: if status == AttributionStatus::Verified {
                0.97
            } else {
                0.6
            },
            evidence_url: s
                .author
                .map(|a| format!("https://en.wikiquote.org/wiki/{}", a.replace(' ', "_"))),
            citation_text: s.work.map(|w| match s.locator {
                Some(l) => format!("{w}, {l}"),
                None => w.to_owned(),
            }),
            wikidata_qid: None,
            checked_at: updated_at,
        })
    } else {
        None
    };
    let analysis = enriched.then(|| Analysis {
        original_version: 1,
        language: s.language.to_owned(),
        kind: s.kind,
        title: title.clone(),
        quote: verbatim.then(|| QuoteParts {
            text: s.text.to_owned(),
            span: Some((0, s.text.len())),
            author: s.author.map(str::to_owned),
            work: s.work.map(str::to_owned),
            locator: s.locator.map(str::to_owned),
            author_basis: Some(AuthorBasis::InText),
            author_hint: None,
        }),
        entities: Vec::new(),
        tags: Vec::new(),
        domains: vec![if verbatim {
            Domain::Philosophy
        } else {
            Domain::Personal
        }],
        keyword_queries: vec![title.clone()],
        semantic_query: title.clone(),
        degraded: false,
        provenance: provenance("analyze"),
    });
    let summary = EntrySummary {
        id,
        kind: s.kind,
        title,
        display_text: showing.clone().unwrap_or_else(|| s.text.to_owned()),
        showing_refinement: showing.is_some(),
        tags,
        created_at,
        updated_at,
        status,
        pinned: i % 15 == 2,
        archived: i % 23 == 7,
        private: i % 29 == 5,
        placed_in_docs: u32::try_from(placements.len()).unwrap_or(0),
        saved_resources: u32::try_from(
            resources
                .iter()
                .filter(|r| r.state == SuggestionState::Saved)
                .count(),
        )
        .unwrap_or(0),
        resources: u32::try_from(
            resources
                .iter()
                .filter(|r| r.state != SuggestionState::Dismissed)
                .count(),
        )
        .unwrap_or(0),
        attribution: attribution.as_ref().map(|a| a.status),
        flagged: refinements
            .iter()
            .any(|r| r.status == RefinementStatus::Flagged),
        starred: i % 7 == 3,
        insight_kind: (s.kind == EntryKind::Insight).then_some(cb_types::InsightKind::Claim),
        author: s.author.map(str::to_owned),
        last_seen_at: (!i.is_multiple_of(4))
            .then(|| ago(now, hours / (1 + i64::try_from(i % 3).unwrap_or(0)))),
        cite_key: String::new(),
        in_inbox: i >= 54 || i % 19 == 12,
    };
    EntryDetail {
        summary,
        originals: vec![OriginalText {
            version: 1,
            text: s.text.to_owned(),
            author: TextAuthor::User,
            created_at,
        }],
        refinements,
        analysis,
        resources,
        attribution,
        related: Vec::new(),
        stages: stages_of(status, verbatim, updated_at),
        origin: if i.is_multiple_of(8) {
            EntryOrigin::GlobalHotkey
        } else {
            EntryOrigin::QuickCapture
        },
        user_source: (s.kind == EntryKind::Reference)
            .then(|| format!("{} (library copy)", s.work.unwrap_or("Notes"))),
        source: StatedSource::default(),
        placements,
        headline: HeadlinePref::Auto,
        near_duplicates: Vec::new(),
        sent_to_internet: Vec::new(),
    }
}

/// Links between entries that share a tag (every fifth entry links to the previous one with a common tag), and the
/// near-duplicate pair.
fn link(entries: &mut [EntryDetail]) {
    let ids: Vec<(EntryId, String, String, Vec<String>)> = entries
        .iter()
        .map(|e| {
            let s = &e.summary;
            (
                s.id,
                s.title.clone(),
                s.display_text.clone(),
                s.tags.iter().map(|t| t.name.clone()).collect(),
            )
        })
        .collect();
    for (i, e) in entries.iter_mut().enumerate() {
        if !i.is_multiple_of(5) {
            continue;
        }
        let mine = &ids[i].3;
        if let Some((id, title, body, _)) = ids[..i]
            .iter()
            .rev()
            .find(|(_, _, _, tags)| tags.iter().any(|t| mine.contains(t)))
        {
            e.related.push(RelatedEntry {
                id: *id,
                title: title.clone(),
                excerpt: body.chars().take(120).collect(),
                score: 0.71,
                kind: LinkKind::Semantic,
            });
        }
    }
    if let (Some(original), Some(dup)) = (ids.get(DUPLICATED).map(|x| x.0), entries.get_mut(58)) {
        dup.near_duplicates.push(NearDuplicate {
            other: original,
            score: 0.96,
            exact_text: false,
        });
    }
}

fn turn(n: u32, role: TurnRole, content: &str, mode: DialogueMode, at: Timestamp) -> Turn {
    let assistant = role == TurnRole::Assistant;
    Turn {
        id: TurnId::new(),
        n,
        role,
        content: content.to_owned(),
        sent_content: if assistant {
            String::new()
        } else {
            content.to_owned()
        },
        thinking: None,
        mode,
        move_id: None,
        status: TurnStatus::Complete,
        model: assistant.then(|| SAMPLE_MODEL.to_owned()),
        metrics: assistant.then(|| GenMetrics {
            prompt_tokens: 900 + 60 * n,
            cached_tokens: 700,
            output_tokens: text::word_count(content) * 4 / 3,
            load_ms: 0,
            total_ms: 1_400,
            tokens_per_s: 33.5,
        }),
        problem: None,
        created_at: at,
    }
}

fn sample_dialogue(
    mode: DialogueMode,
    title: &str,
    seed: Seed,
    seed_text: &str,
    lines: &[(TurnRole, &str)],
    started: Timestamp,
) -> DialogueView {
    let turns: Vec<Turn> = lines
        .iter()
        .zip(1_u32..)
        .map(|((role, content), n)| {
            turn(
                n,
                *role,
                content,
                mode,
                started
                    .checked_add(SignedDuration::from_mins(i64::from(n) * 2))
                    .unwrap_or(started),
            )
        })
        .collect();
    let mut state = mode_state(mode, Challenge::Firm, true);
    state.turn =
        u32::try_from(turns.iter().filter(|t| t.role == TurnRole::User).count()).unwrap_or(0);
    DialogueView {
        id: DialogueId::new(),
        mode,
        title: title.to_owned(),
        seed,
        seed_text: seed_text.to_owned(),
        turns,
        state,
        context: ContextReport {
            num_ctx: 16_384,
            system: 900,
            seed: 40,
            record: 0,
            history: 380,
            reserved: 2_048,
            folded_turns: 0,
        },
        writing: None,
        lesson: None,
    }
}

fn dir(path: PathBuf, children: Vec<LibraryNodeView>, cloud_only: bool) -> LibraryNodeView {
    LibraryNodeView {
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path,
        is_dir: true,
        words: None,
        cloud_only,
        children,
    }
}

fn file(path: PathBuf, words: u32, cloud_only: bool) -> LibraryNodeView {
    LibraryNodeView {
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path,
        is_dir: false,
        words: Some(words),
        cloud_only,
        children: Vec::new(),
    }
}

fn library(root: &Path) -> Vec<LibraryNodeView> {
    let essays = root.join("Essays");
    let drafts = root.join("Drafts");
    let archive = root.join("Archive");
    vec![
        dir(
            essays.clone(),
            vec![
                file(essays.join("On Attention.md"), 1_200, false),
                file(essays.join("The Uses of Boredom.md"), 850, false),
            ],
            false,
        ),
        dir(
            drafts.clone(),
            vec![
                file(drafts.join("Notes toward a talk.md"), 300, false),
                file(drafts.join("old notes (1252).txt"), 120, false),
            ],
            false,
        ),
        dir(
            archive.clone(),
            vec![file(archive.join("2025 journal.md"), 5_000, true)],
            true,
        ),
        file(root.join("Reading log.md"), 400, false),
    ]
}

pub(super) fn script() -> FakeScript {
    let now = Timestamp::now();
    let docs = [
        (DocId::new(), "On Attention"),
        (DocId::new(), "The Uses of Boredom"),
    ];
    let mut entries: Vec<EntryDetail> = SAMPLES
        .iter()
        .enumerate()
        .map(|(i, s)| sample_entry(i, s, now, &docs))
        .collect();
    link(&mut entries);
    let epictetus = entries
        .get(4)
        .map(|e| (e.summary.id, e.summary.display_text.clone()));
    let (seed, preview) = match epictetus {
        Some((id, text)) => (Seed::Entry(id), text),
        None => (Seed::None, String::new()),
    };
    let dialogues = vec![
        sample_dialogue(
            DialogueMode::Socratic,
            "Judgments, not events",
            seed,
            &preview,
            &[
                (
                    TurnRole::User,
                    "I think Epictetus is right that our judgments, not events, disturb us.",
                ),
                (
                    TurnRole::Assistant,
                    "What do you mean by \"judgments\" here? Is grief over a death a judgment, or an event?",
                ),
                (
                    TurnRole::User,
                    "Grief is natural, but the story I tell about it is a judgment.",
                ),
                (
                    TurnRole::Assistant,
                    "Then can a judgment be mistaken the way a measurement is mistaken? What would show you that yours was?",
                ),
            ],
            ago(now, 30),
        ),
        sample_dialogue(
            DialogueMode::Steelman,
            "Do note apps stop thinking?",
            Seed::Text("Note-taking apps make people collect instead of think.".to_owned()),
            "Note-taking apps make people collect instead of think.",
            &[
                (
                    TurnRole::Assistant,
                    "The strongest version of this view says that capture is cheap and feels like progress, so it crowds out the slower work of connecting ideas.",
                ),
                (
                    TurnRole::User,
                    "But some people only think once they have written something down.",
                ),
                (
                    TurnRole::Assistant,
                    "Granted. The steelman would answer that writing something down is not the same as keeping it; the risk is in the archive, not the act.",
                ),
            ],
            ago(now, 6),
        ),
    ];
    FakeScript {
        entries,
        dialogues,
        tokens_per_s: 40.0,
        fail_rate: 0.0,
        host: HostState::External {
            version: "0.40.14".to_owned(),
        },
        latency: Duration::from_millis(25),
        library: library(Path::new(SAMPLE_ROOT)),
        questions: vec![UserQuestion {
            id: QuestionId::new(),
            title: "Unload another app's model?".to_owned(),
            body: "Another program has a model loaded on the graphics card. Unloading it lets Common's rewrite run \
                   at full speed; that program will reload it when it next needs it."
                .to_owned(),
            choices: vec![
                ("allow".to_owned(), "Unload and continue".to_owned()),
                ("deny".to_owned(), "Not now".to_owned()),
            ],
            default_choice: "deny".to_owned(),
            offer_remember: true,
        }],
        fail_captures: 0,
        on_battery: false,
        no_models: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_has_the_promised_shape() {
        let s = script();
        assert_eq!(s.entries.len(), 60);
        assert_eq!(s.dialogues.len(), 2);
        assert_eq!(s.questions.len(), 1);
        assert!(!s.library.is_empty());
        let kinds: std::collections::HashSet<EntryKind> =
            s.entries.iter().map(|e| e.summary.kind).collect();
        assert_eq!(kinds.len(), EntryKind::ALL.len(), "every kind appears");
        let statuses: std::collections::HashSet<EntryStatus> =
            s.entries.iter().map(|e| e.summary.status).collect();
        assert!(statuses.len() >= 4);
        assert!(
            s.entries
                .iter()
                .any(|e| e.summary.attribution == Some(AttributionStatus::Misattributed))
        );
        assert!(
            s.entries
                .iter()
                .any(|e| e.summary.attribution == Some(AttributionStatus::Disputed))
        );
        assert!(
            s.entries.iter().any(|e| e.summary.in_inbox)
                && s.entries.iter().any(|e| !e.summary.in_inbox)
        );
        assert!(s.entries.iter().any(|e| e.summary.archived));
        assert!(s.entries.iter().any(|e| e.summary.last_seen_at.is_none()));
        assert!(s.entries.iter().any(|e| e.summary.placed_in_docs > 0));
        assert!(s.entries.iter().any(|e| e.summary.tags.is_empty()));
        assert!(s.entries.iter().any(|e| e.summary.showing_refinement));
        assert!(s.entries.iter().any(|e| !e.near_duplicates.is_empty()));
        assert!(s.entries.iter().any(|e| !e.related.is_empty()));
        for e in &s.entries {
            assert_eq!(
                e.originals[0].text,
                e.analysis
                    .as_ref()
                    .and_then(|a| a.quote.as_ref())
                    .map_or(e.originals[0].text.clone(), |q| q.text.clone())
            );
        }
        assert!(s.dialogues.iter().all(|d| !d.turns.is_empty()));
    }
}
