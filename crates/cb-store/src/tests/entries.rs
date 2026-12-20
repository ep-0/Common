//! Entries repository: every method, headline rules, metadata precedence, links, merge, purge, insights, cite keys.

use cb_types::{
    Analysis, AttributionStatus, AuthorBasis, CiteTargetView, DeleteMode, Domain, EntryId,
    EntryKind, EntryPatch, EntryQuery, EntryStatus, HeadlinePref, InsightCapture, InsightKind,
    JobOwner, Lane, LinkKind, LlmAuditRecord, ModelProvenance, Provenance, QuoteAttribution,
    RankedResource, RefineStyle, Refinement, RefinementId, RefinementKind, RefinementStatus,
    Resource, ResourceId, ResourceKind, RunId, ScoreFeatures, SourceHit, SourceId, StatedSource,
    SuggestionState, TaskKind, TextAuthor, Visibility,
};

use super::{add, capture, count, read, store};
use crate::db::{IdBlob, now};

fn prov() -> ModelProvenance {
    ModelProvenance {
        model: "qwen3.5:9b".into(),
        digest: Some("sha256:abc".into()),
        prompt_id: "analyze".into(),
        prompt_version: 3,
    }
}

pub(crate) fn analysis(version: u32, kind: EntryKind, title: &str, tags: &[&str]) -> Analysis {
    Analysis {
        original_version: version,
        language: "en".into(),
        kind,
        title: title.into(),
        quote: None,
        entities: vec![],
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        domains: vec![Domain::Philosophy],
        keyword_queries: vec!["stoic".into()],
        semantic_query: "stoicism".into(),
        degraded: false,
        provenance: prov(),
    }
}

pub(crate) fn refinement(
    entry: EntryId,
    version: u32,
    kind: RefinementKind,
    status: RefinementStatus,
    text: &str,
) -> Refinement {
    Refinement {
        id: RefinementId::new(),
        entry,
        original_version: version,
        kind,
        text: text.into(),
        provenance: Some(prov()),
        faith: None,
        status,
        created_at: now(),
    }
}

pub(crate) fn resource(title: &str, authors: &[&str], year: Option<i32>, url: &str) -> Resource {
    Resource {
        id: ResourceId::new(),
        kind: ResourceKind::Paper,
        title: title.into(),
        authors: authors.iter().map(|a| (*a).to_owned()).collect(),
        year,
        venue: None,
        doi: None,
        url: url.into(),
        oa_url: None,
        snippet: Some("a snippet".into()),
        citations: Some(3),
        hits: vec![SourceHit {
            source: SourceId::OpenAlex,
            native_id: url.into(),
            rank: 1,
            query: "q".into(),
        }],
    }
}

pub(crate) fn ranked(r: Resource, state: SuggestionState) -> RankedResource {
    RankedResource {
        links: cb_types::links::resolve_links(&r),
        resource: r,
        score: 0.7,
        features: ScoreFeatures {
            semantic: Some(0.5),
            lexical: 0.1,
            rrf: 0.02,
            llm: None,
            authority: 0.9,
            impact: 0.1,
            access: 1.0,
        },
        relation: Some(cb_types::Relation::Context),
        why: Some("because".into()),
        state,
    }
}

#[tokio::test]
async fn create_stores_v1_verbatim_with_tags_and_stated_fields() {
    let (s, _dir) = store();
    let mut c = capture("  \"The unexamined life\" — exactly as typed  ");
    c.author = Some(" Socrates ".into());
    c.work = Some("Apology".into());
    c.locator = Some("38a".into());
    c.user_source = Some("  Plato, Apology 38a ".into());
    c.tags = vec!["#ethics".into(), "Ethics".into(), " ".into(), "life".into()];
    c.private = true;
    c.kind_hint = Some((EntryKind::Quote, Provenance::User));
    let e = s
        .entries()
        .create(
            c.clone(),
            EntryKind::Thought,
            " The unexamined life ".into(),
        )
        .await
        .expect("create");
    assert_eq!(e.id, c.id);
    assert_eq!(e.kind, EntryKind::Quote, "the user's kind hint wins");
    assert_eq!(e.title, "The unexamined life");
    assert_eq!(e.display_text, c.text, "v1 is the text exactly as captured");
    assert!(!e.showing_refinement);
    assert!(e.private);
    assert!(e.in_inbox);
    assert_eq!(e.status, EntryStatus::New);
    assert_eq!(e.author.as_deref(), Some("Socrates"));
    assert_eq!(e.cite_key, "socrates-apology-38");
    let tags: Vec<(&str, Provenance)> = e
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.provenance))
        .collect();
    assert_eq!(
        tags,
        vec![("ethics", Provenance::User), ("life", Provenance::User)]
    );
    let o = s.entries().originals(e.id).await.expect("originals");
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].text, c.text);
    assert_eq!(o[0].author, TextAuthor::User);
    let d = s
        .entries()
        .detail(e.id)
        .await
        .expect("detail")
        .expect("exists");
    assert_eq!(d.user_source.as_deref(), Some("Plato, Apology 38a"));
    assert_eq!(d.origin, cb_types::EntryOrigin::QuickCapture);
    assert_eq!(d.headline, HeadlinePref::Auto);
    assert!(
        s.entries()
            .summary(EntryId::new())
            .await
            .expect("summary")
            .is_none()
    );
    assert!(
        s.entries()
            .detail(EntryId::new())
            .await
            .expect("detail")
            .is_none()
    );
    // Heuristic kind when there is no hint.
    let h = s
        .entries()
        .create(capture("plain"), EntryKind::Question, "plain".into())
        .await
        .expect("create");
    assert_eq!(h.kind, EntryKind::Question);
}

#[tokio::test]
async fn originals_are_appended_and_headline_follows_the_rules() {
    let (s, _dir) = store();
    let e = add(&s, "a rough first draft of a thought").await;
    let en = s.entries();
    // An ok rephrase chosen by enrichment becomes the headline (Auto).
    let r1 = refinement(
        e.id,
        1,
        RefinementKind::Rephrase(RefineStyle::Clarify),
        RefinementStatus::Ok,
        "A clear thought.",
    );
    en.insert_refinement(r1.clone()).await.expect("refinement");
    en.insert_refinement(r1.clone())
        .await
        .expect("inserting the same refinement again is a no-op");
    en.set_display_refinement(e.id, Some(r1.id))
        .await
        .expect("display");
    let sm = en.summary(e.id).await.expect("s").expect("e");
    assert!(sm.showing_refinement);
    assert_eq!(sm.display_text, "A clear thought.");
    assert!(sm.in_inbox, "enrichment is not a user action");
    // Original preference.
    en.set_headline(e.id, HeadlinePref::Original)
        .await
        .expect("original");
    let sm = en.summary(e.id).await.expect("s").expect("e");
    assert!(!sm.showing_refinement);
    assert!(!sm.in_inbox, "choosing a headline is a user action");
    // A pinned refinement wins over later enrichment choices.
    let r2 = refinement(
        e.id,
        1,
        RefinementKind::Rephrase(RefineStyle::Concise),
        RefinementStatus::Flagged,
        "Short.",
    );
    en.insert_refinement(r2.clone()).await.expect("r2");
    en.set_headline(e.id, HeadlinePref::Refinement(r2.id))
        .await
        .expect("pin");
    en.set_display_refinement(e.id, Some(r1.id))
        .await
        .expect("ignored while pinned");
    let sm = en.summary(e.id).await.expect("s").expect("e");
    assert_eq!(
        sm.display_text, "Short.",
        "a pinned refinement shows even when flagged"
    );
    assert!(
        sm.flagged,
        "the newest refinement of the current version is flagged"
    );
    let d = en.detail(e.id).await.expect("d").expect("e");
    assert_eq!(d.headline, HeadlinePref::Refinement(r2.id));
    assert_eq!(d.refinements.len(), 2);
    assert_eq!(d.refinements[0], r1, "refinements read back exactly");
    // Back to Auto: a flagged display refinement does not lead.
    en.set_headline(e.id, HeadlinePref::Auto)
        .await
        .expect("auto");
    let sm = en.summary(e.id).await.expect("s").expect("e");
    assert!(
        !sm.showing_refinement,
        "auto shows a refinement only when its status is ok"
    );
    // A new original version: the auto headline falls back to the original until a new refinement is chosen.
    en.set_display_refinement(e.id, Some(r1.id))
        .await
        .expect("display r1");
    let v = en
        .add_original(e.id, "the second version".into(), TextAuthor::User)
        .await
        .expect("v2");
    assert_eq!(v, 2);
    let sm = en.summary(e.id).await.expect("s").expect("e");
    assert_eq!(sm.display_text, "the second version");
    assert!(!sm.showing_refinement);
    assert!(!sm.flagged, "flags belong to the version they refine");
    let o = en.originals(e.id).await.expect("originals");
    assert_eq!(o.iter().map(|o| o.version).collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(o[0].text, "a rough first draft of a thought");
    // Unknown refinements and entries.
    assert_eq!(
        en.set_display_refinement(e.id, Some(RefinementId::new()))
            .await,
        Err(crate::StoreError::NotFound)
    );
    assert_eq!(
        en.set_headline(e.id, HeadlinePref::Refinement(RefinementId::new()))
            .await,
        Err(crate::StoreError::NotFound)
    );
    assert_eq!(
        en.add_original(EntryId::new(), "x".into(), TextAuthor::User)
            .await,
        Err(crate::StoreError::NotFound)
    );
    // A verbatim kind never leads with a rephrase under Auto.
    let q = s
        .entries()
        .create(capture("\"Quoted words\""), EntryKind::Quote, "q".into())
        .await
        .expect("quote");
    let g = refinement(
        q.id,
        1,
        RefinementKind::Gloss,
        RefinementStatus::Ok,
        "A gloss.",
    );
    en.insert_refinement(g.clone()).await.expect("gloss");
    en.set_display_refinement(q.id, Some(g.id))
        .await
        .expect("display");
    assert!(
        !en.summary(q.id)
            .await
            .expect("s")
            .expect("q")
            .showing_refinement
    );
}

#[tokio::test]
async fn analyses_and_model_metadata_respect_user_and_heuristic_choices() {
    let (s, _dir) = store();
    let en = s.entries();
    let e = add(&s, "virtue is the only good").await;
    en.put_analysis(
        e.id,
        analysis(1, EntryKind::Observation, "Virtue alone", &["ethics"]),
    )
    .await
    .expect("a1");
    let mut newer = analysis(1, EntryKind::Observation, "Virtue alone (v4)", &["ethics"]);
    newer.provenance.prompt_version = 4;
    en.put_analysis(e.id, newer.clone()).await.expect("a2");
    assert_eq!(en.latest_analysis(e.id).await.expect("latest"), Some(newer));

    let sm = en
        .apply_model_metadata(
            e.id,
            &analysis(
                1,
                EntryKind::Observation,
                "Virtue alone",
                &["Ethics", "stoicism"],
            ),
        )
        .await
        .expect("apply");
    assert_eq!(
        sm.kind,
        EntryKind::Observation,
        "a heuristic non-verbatim kind takes the model's kind"
    );
    assert_eq!(sm.title, "Virtue alone");
    let tags: Vec<(&str, Provenance)> = sm
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.provenance))
        .collect();
    assert_eq!(
        tags,
        vec![
            ("ethics", Provenance::Model),
            ("stoicism", Provenance::Model)
        ]
    );
    assert!(sm.in_inbox);

    // The user removes a model tag (blocked) and sets the title and kind.
    let p = EntryPatch {
        title: Some("My title".into()),
        kind: Some(EntryKind::Thought),
        tags_remove: vec!["#stoicism".into()],
        tags_add: vec!["mine".into()],
        ..Default::default()
    };
    let sm = en.patch(e.id, p).await.expect("patch");
    assert_eq!(
        en.blocked_tags(e.id).await.expect("blocked"),
        vec!["stoicism".to_owned()]
    );
    assert!(!sm.in_inbox);
    // Re-analysis never re-adds a blocked tag nor overrides user fields.
    let sm = en
        .apply_model_metadata(
            e.id,
            &analysis(
                1,
                EntryKind::Quote,
                "Model title",
                &["stoicism", "virtue", "mine"],
            ),
        )
        .await
        .expect("re-apply");
    assert_eq!(sm.title, "My title");
    assert_eq!(sm.kind, EntryKind::Thought);
    let mut names: Vec<(&str, Provenance)> = sm
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.provenance))
        .collect();
    names.sort_by_key(|(n, _)| *n);
    assert_eq!(
        names,
        vec![("mine", Provenance::User), ("virtue", Provenance::Model)]
    );
    // Adding a blocked tag by hand lifts the block.
    en.patch(
        e.id,
        EntryPatch {
            tags_add: vec!["Stoicism".into()],
            ..Default::default()
        },
    )
    .await
    .expect("add");
    assert!(en.blocked_tags(e.id).await.expect("blocked").is_empty());
    // A stale analysis (of an older version) changes nothing.
    en.add_original(e.id, "virtue, revised".into(), TextAuthor::User)
        .await
        .expect("v2");
    let before = en.summary(e.id).await.expect("s").expect("e");
    let after = en
        .apply_model_metadata(e.id, &analysis(1, EntryKind::Question, "Stale", &["stale"]))
        .await
        .expect("stale");
    assert_eq!(before.tags, after.tags);
    assert_eq!(
        en.latest_analysis(e.id).await.expect("latest"),
        None,
        "no analysis of v2 yet"
    );
    // A heuristic verbatim kind survives the model.
    let q = s
        .entries()
        .create(capture("\"to be\" - someone"), EntryKind::Quote, "q".into())
        .await
        .expect("q");
    let sm = en
        .apply_model_metadata(q.id, &analysis(1, EntryKind::Thought, "To be", &[]))
        .await
        .expect("apply");
    assert_eq!(sm.kind, EntryKind::Quote);
}

#[tokio::test]
async fn an_edited_note_shows_the_words_of_the_person_and_keeps_what_they_set() {
    let (s, _dir) = store();
    let en = s.entries();
    let mut c = capture("Fear is mostly imagined, says Seneca");
    c.tags = vec!["fear".into()];
    let e = en.create(c, EntryKind::Thought, "Fear is mostly".into()).await.expect("create");
    let r = refinement(
        e.id,
        1,
        RefinementKind::Rephrase(RefineStyle::Clarify),
        RefinementStatus::Ok,
        "Fear is, for the most part, imagined.",
    );
    en.insert_refinement(r.clone()).await.expect("r");
    // Even a rewording they had chosen gives way to what they write, and to the original of a quotation.
    en.set_headline(e.id, HeadlinePref::Refinement(r.id)).await.expect("pin");
    for (kind, reworded) in [(EntryKind::Quote, false), (EntryKind::Thought, true)] {
        let sm = en.patch(e.id, EntryPatch { kind: Some(kind), ..Default::default() }).await.expect("kind");
        assert_eq!(sm.showing_refinement, reworded, "{kind:?}");
        assert_eq!(sm.display_text == r.text, reworded, "{kind:?}");
    }
    en.add_original(e.id, "Fear is in the mind.".into(), TextAuthor::User).await.expect("edit");
    let d = en.detail(e.id).await.expect("d").expect("e");
    assert_eq!((d.summary.display_text.as_str(), d.headline), ("Fear is in the mind.", HeadlinePref::Original));
    assert_eq!(d.originals.len(), 2, "the text before is kept");
    en.set_display_refinement(e.id, Some(r.id)).await.expect("a late rewording");
    assert_eq!(en.summary(e.id).await.expect("s").expect("e").display_text, "Fear is in the mind.");
    // A title nobody gave follows the text; one they gave does not.
    en.follow_text(e.id, "Fear is in the mind.".into(), None).await.expect("follow");
    assert_eq!(en.summary(e.id).await.expect("s").expect("e").title, "Fear is in the mind.");
    let source = StatedSource {
        author: Some(" Samuel Alexander ".into()),
        work: Some("Space, Time and Deity".into()),
        place: Some(" ".into()),
    };
    let patch = EntryPatch {
        title: Some("Fear".into()),
        tags_remove: vec!["fear".into()],
        tags_add: vec!["mind".into()],
        source: Some(source.clone()),
        ..Default::default()
    };
    en.patch(e.id, patch).await.expect("patch");
    en.follow_text(e.id, "Another".into(), None).await.expect("follow");
    let sm = en
        .apply_model_metadata(e.id, &analysis(2, EntryKind::Thought, "On fear", &["fear", "mind", "stoicism"]))
        .await
        .expect("analysis");
    assert_eq!((sm.title.as_str(), sm.author.as_deref()), ("Fear", Some("Samuel Alexander")));
    let tags: Vec<_> = sm.tags.iter().map(|t| (t.name.as_str(), t.provenance)).collect();
    assert_eq!(tags, [("mind", Provenance::User), ("stoicism", Provenance::Model)], "a tag they took off stays off");
    // Read off the text before and after an edit, while the source they gave was on its way.
    let read = |work: &str| StatedSource { author: Some("Alexander".into()), work: Some(work.into()), place: None };
    en.follow_text(e.id, "Another".into(), Some((read("Space"), read("Time")))).await.expect("follow");
    let d = en.detail(e.id).await.expect("d").expect("e");
    assert_eq!(d.source, source.tidy());
    assert_eq!(d.user_source.as_deref(), Some("Samuel Alexander, Space, Time and Deity"));
}

#[tokio::test]
async fn patch_flags_sources_and_status() {
    let (s, _dir) = store();
    let en = s.entries();
    let e = add(&s, "flags").await;
    let sm = en
        .patch(
            e.id,
            EntryPatch {
                pinned: Some(true),
                starred: Some(true),
                private: Some(true),
                user_source: Some(Some("  Letters 1.1 ".into())),
                title: Some("   ".into()),
                ..Default::default()
            },
        )
        .await
        .expect("patch");
    assert!(sm.pinned && sm.starred && sm.private);
    assert_eq!(sm.title, "flags", "a blank title is ignored");
    assert!(sm.updated_at > e.updated_at);
    let d = en.detail(e.id).await.expect("d").expect("e");
    assert_eq!(d.user_source.as_deref(), Some("Letters 1.1"));
    en.patch(
        e.id,
        EntryPatch {
            user_source: Some(None),
            ..Default::default()
        },
    )
    .await
    .expect("clear");
    assert_eq!(
        en.detail(e.id).await.expect("d").expect("e").user_source,
        None
    );
    en.set_status(e.id, EntryStatus::Partial)
        .await
        .expect("status");
    assert_eq!(
        en.summary(e.id).await.expect("s").expect("e").status,
        EntryStatus::Partial
    );
    assert_eq!(
        en.set_status(EntryId::new(), EntryStatus::Ready).await,
        Err(crate::StoreError::NotFound)
    );
    assert_eq!(
        en.patch(EntryId::new(), EntryPatch::default()).await,
        Err(crate::StoreError::NotFound)
    );
    en.touch_seen(e.id).await.expect("seen");
    assert!(
        en.summary(e.id)
            .await
            .expect("s")
            .expect("e")
            .last_seen_at
            .is_some()
    );
    // Kind changes clear insight_kind unless the kind can carry one.
    let i = en
        .create_insight(InsightCapture {
            dialogue: cb_types::DialogueId::new(),
            turns: vec![],
            kind: InsightKind::Claim,
            original: "a claim".into(),
            author: TextAuthor::User,
            distilled: None,
            tags: vec![],
            seed: None,
            private: false,
        })
        .await
        .expect("insight");
    assert_eq!(i.insight_kind, Some(InsightKind::Claim));
    let sm = en
        .patch(
            i.id,
            EntryPatch {
                kind: Some(EntryKind::Thought),
                ..Default::default()
            },
        )
        .await
        .expect("kind");
    assert_eq!(sm.insight_kind, None);
}

#[tokio::test]
async fn attribution_sets_the_author_and_its_sort_key() {
    let (s, _dir) = store();
    let mut c = capture("\"Luck is what happens\" - Seneca");
    c.author = Some("Seneca".into());
    let e = s
        .entries()
        .create(c, EntryKind::Quote, "Luck".into())
        .await
        .expect("create");
    let a = QuoteAttribution {
        claimed_author: Some("Seneca".into()),
        found_author: Some("Lucius Annaeus Seneca".into()),
        author_basis: Some(AuthorBasis::WikiquoteVerified),
        work: None,
        status: AttributionStatus::Misattributed,
        similarity: 0.9,
        evidence_url: None,
        citation_text: None,
        wikidata_qid: Some("Q2054".into()),
        checked_at: now(),
    };
    s.entries()
        .put_attribution(e.id, a.clone())
        .await
        .expect("attr");
    s.entries()
        .put_attribution(e.id, a.clone())
        .await
        .expect("replace");
    let sm = s.entries().summary(e.id).await.expect("s").expect("e");
    assert_eq!(sm.author.as_deref(), Some("Lucius Annaeus Seneca"));
    assert_eq!(sm.attribution, Some(AttributionStatus::Misattributed));
    assert_eq!(
        s.entries()
            .detail(e.id)
            .await
            .expect("d")
            .expect("e")
            .attribution,
        Some(a)
    );
    let fold: Option<String> = read(&s, move |c| {
        c.query_row(
            "SELECT author_fold FROM entries WHERE id = ?1",
            [e.id.blob()],
            |r| r.get(0),
        )
    })
    .await;
    assert_eq!(fold.as_deref(), Some("lucius annaeus seneca"));
    let page = s
        .entries()
        .query(EntryQuery {
            attribution: Some(AttributionStatus::Misattributed),
            author: Some("ANNAEUS".into()),
            ..Default::default()
        })
        .await
        .expect("query");
    assert_eq!(page.total, 1);
}

#[tokio::test]
async fn put_links_upserts_and_replaces_computed_kinds() {
    let (s, _dir) = store();
    let en = s.entries();
    let a = add(&s, "a").await;
    let b = add(&s, "b").await;
    let c = add(&s, "c").await;
    en.put_links(
        a.id,
        vec![
            (b.id, LinkKind::Semantic, 0.9),
            (c.id, LinkKind::Semantic, 0.5),
            (c.id, LinkKind::Manual, 1.0),
        ],
    )
    .await
    .expect("links");
    en.put_links(
        a.id,
        vec![
            (b.id, LinkKind::Semantic, f32::NAN),
            (a.id, LinkKind::Manual, 1.0),
            (EntryId::new(), LinkKind::Manual, 1.0),
        ],
    )
    .await
    .expect("replace semantic");
    let links = en.links(a.id).await.expect("links");
    let got: Vec<(EntryId, LinkKind, f32)> =
        links.iter().map(|r| (r.id, r.kind, r.score)).collect();
    assert_eq!(
        got,
        vec![
            (c.id, LinkKind::Manual, 1.0),
            (b.id, LinkKind::Semantic, 0.0)
        ],
        "semantic set replaced; manual kept"
    );
    assert_eq!(links[0].excerpt, "c");
    // Backlinks and the trash filter.
    assert_eq!(en.links(c.id).await.expect("back").len(), 1);
    en.delete(c.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    assert_eq!(
        en.links(a.id).await.expect("links").len(),
        1,
        "links to trashed entries are hidden"
    );
    assert_eq!(
        en.put_links(EntryId::new(), vec![]).await,
        Err(crate::StoreError::NotFound)
    );
}

/// "Delete for good" takes only what the person put in the trash, whatever it is asked to take.
#[tokio::test]
async fn only_deleted_notes_can_be_purged() {
    let (s, _dir) = store();
    let en = s.entries();
    let (kept, gone, merged) = (add(&s, "kept").await, add(&s, "gone").await, add(&s, "merged").await);
    en.delete(gone.id, DeleteMode::SoftDelete).await.expect("trash");
    en.merge(kept.id, merged.id).await.expect("merge");
    let trash = en.trashed().await.expect("trash");
    assert_eq!(trash.iter().map(|t| t.0).collect::<Vec<_>>(), vec![gone.id]);
    let asked = vec![kept.id, merged.id, gone.id, EntryId::new()];
    assert_eq!(en.purge(asked).await.expect("purge"), vec![gone.id]);
    assert!(en.summary(kept.id).await.expect("summary").is_some());
    assert!(en.trashed().await.expect("trash").is_empty());
}

#[tokio::test]
async fn delete_modes_and_purge() {
    let (s, _dir) = store();
    let en = s.entries();
    let a = add(&s, "archive me").await;
    let t = add(&s, "trash me").await;
    en.delete(a.id, DeleteMode::Archive).await.expect("archive");
    en.delete(t.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    let live = en.query(EntryQuery::default()).await.expect("q");
    assert_eq!(live.total, 0);
    let archived = en
        .query(EntryQuery {
            archived: Visibility::Only,
            ..Default::default()
        })
        .await
        .expect("q");
    assert_eq!(
        archived.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![a.id]
    );
    assert!(!archived.items[0].in_inbox, "archiving is a user action");
    let trash = en
        .query(EntryQuery {
            trashed: Visibility::Only,
            ..Default::default()
        })
        .await
        .expect("q");
    assert_eq!(
        trash.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![t.id]
    );
    assert_eq!(
        en.purge_deleted_older_than(30).await.expect("purge"),
        0,
        "trashed today"
    );
    en.delete(t.id, DeleteMode::Restore).await.expect("restore");
    assert_eq!(en.query(EntryQuery::default()).await.expect("q").total, 1);
    en.delete(t.id, DeleteMode::SoftDelete)
        .await
        .expect("trash again");
    let key = t.cite_key.clone();
    assert_eq!(en.purge_deleted_older_than(0).await.expect("purge"), 1);
    assert!(en.summary(t.id).await.expect("s").is_none());
    assert!(
        en.resolve_cite_key(key.clone())
            .await
            .expect("resolve")
            .is_none()
    );
    // The purged key stays reserved.
    let again = add(&s, "trash me").await;
    assert_ne!(again.cite_key.to_lowercase(), key.to_lowercase());
    assert_eq!(
        en.delete(EntryId::new(), DeleteMode::Archive).await,
        Err(crate::StoreError::NotFound)
    );
}

#[tokio::test]
async fn same_normalized_text_finds_live_duplicates() {
    let (s, _dir) = store();
    let e = add(&s, "The  Unexamined   life").await;
    let norm = cb_text::capture::normalize_for_dupe("the unexamined life");
    assert_eq!(
        s.entries()
            .same_normalized_text(norm.clone())
            .await
            .expect("dupe"),
        Some(e.id)
    );
    assert_eq!(
        s.entries()
            .same_normalized_text(cb_text::capture::normalize_for_dupe("something else"))
            .await
            .expect("none"),
        None
    );
    let twin = add(&s, "the unexamined life").await;
    let d = s.entries().detail(twin.id).await.expect("d").expect("e");
    assert!(
        d.near_duplicates
            .iter()
            .any(|n| n.other == e.id && n.exact_text)
    );
    s.entries()
        .delete(e.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    s.entries()
        .delete(twin.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    assert_eq!(
        s.entries().same_normalized_text(norm).await.expect("dupe"),
        None,
        "only live entries"
    );
}

#[tokio::test]
async fn merge_moves_everything_to_the_keeper() {
    let (s, _dir) = store();
    let en = s.entries();
    let keep = add(&s, "keeper text").await;
    let absorb = add(&s, "absorbed text").await;
    let other = add(&s, "other").await;
    en.patch(
        absorb.id,
        EntryPatch {
            tags_add: vec!["merged-tag".into()],
            ..Default::default()
        },
    )
    .await
    .expect("tag");
    en.put_links(absorb.id, vec![(other.id, LinkKind::Manual, 0.8)])
        .await
        .expect("link");
    let col = s
        .collections()
        .create("Folio".into(), cb_types::CollectionKind::Manual)
        .await
        .expect("col");
    s.collections().add(col, absorb.id).await.expect("add");
    let run = RunId::new();
    s.resources()
        .upsert_ranked(
            absorb.id,
            run,
            vec![ranked(
                resource("Paper", &["Doe, Jane"], Some(2020), "https://p"),
                SuggestionState::Saved,
            )],
        )
        .await
        .expect("resources");
    en.merge(keep.id, absorb.id).await.expect("merge");
    en.merge(keep.id, keep.id)
        .await
        .expect("self-merge is a no-op");

    let o = en.originals(keep.id).await.expect("originals");
    assert_eq!(
        o.iter().map(|o| o.text.as_str()).collect::<Vec<_>>(),
        vec!["keeper text", "absorbed text"]
    );
    let sm = en.summary(keep.id).await.expect("s").expect("keep");
    assert_eq!(
        sm.display_text, "keeper text",
        "the keeper's headline is unchanged"
    );
    assert!(
        sm.tags
            .iter()
            .any(|t| t.name == "merged-tag" && t.provenance == Provenance::User)
    );
    assert_eq!(sm.resources, 1);
    assert_eq!(sm.saved_resources, 1);
    assert!(!sm.in_inbox);
    assert!(
        en.links(keep.id)
            .await
            .expect("links")
            .iter()
            .any(|r| r.id == other.id)
    );
    assert_eq!(super::collections::member_ids(&s, col).await, vec![keep.id]);
    let gone = en
        .query(EntryQuery {
            trashed: Visibility::Only,
            ..Default::default()
        })
        .await
        .expect("trash");
    assert_eq!(
        gone.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![absorb.id]
    );
    // The absorbed key resolves to the keeper, case-insensitively.
    match en
        .resolve_cite_key(format!("@{}", absorb.cite_key.to_uppercase()))
        .await
        .expect("resolve")
    {
        Some(CiteTargetView::Entry(e)) => assert_eq!(e.id, keep.id),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        en.summary(keep.id).await.expect("s").expect("e").cite_key,
        keep.cite_key,
        "keeper keeps its key"
    );
    // Merging the keeper into a third entry re-points the alias too.
    en.merge(other.id, keep.id).await.expect("merge again");
    match en
        .resolve_cite_key(absorb.cite_key.clone())
        .await
        .expect("resolve")
    {
        Some(CiteTargetView::Entry(e)) => assert_eq!(e.id, other.id),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn create_insight_is_one_reviewed_transaction() {
    let (s, _dir) = store();
    let en = s.entries();
    let seed = add(&s, "the seed note").await;
    let dialogue = cb_types::DialogueId::new();
    let turn = cb_types::TurnId::new();
    // User words with a distilled statement.
    let u = en
        .create_insight(InsightCapture {
            dialogue,
            turns: vec![turn],
            kind: InsightKind::Distinction,
            original: "my own words about it".into(),
            author: TextAuthor::User,
            distilled: Some(("Distinguish A from B.".into(), prov())),
            tags: vec!["harvest".into()],
            seed: Some(seed.id),
            private: true,
        })
        .await
        .expect("user insight");
    assert_eq!(en.texts_kept_of(dialogue).await.expect("texts"), ["Distinguish A from B.", "my own words about it"]);
    assert!(en.texts_kept_of(cb_types::DialogueId::new()).await.expect("texts").is_empty());
    assert_eq!(u.kind, EntryKind::Insight);
    assert_eq!(u.insight_kind, Some(InsightKind::Distinction));
    assert!(!u.in_inbox, "created reviewed");
    assert!(u.private);
    assert_eq!(u.display_text, "my own words about it");
    assert_eq!(
        u.tags
            .iter()
            .map(|t| (t.name.as_str(), t.provenance))
            .collect::<Vec<_>>(),
        vec![("harvest", Provenance::User)]
    );
    assert!(!u.cite_key.is_empty());
    let d = en.detail(u.id).await.expect("d").expect("e");
    assert_eq!(
        d.origin,
        cb_types::EntryOrigin::Dialogue {
            dialogue,
            turns: vec![turn]
        }
    );
    assert_eq!(d.refinements.len(), 1);
    assert_eq!(d.refinements[0].kind, RefinementKind::Distilled);
    assert_eq!(d.refinements[0].status, RefinementStatus::Ok);
    assert_eq!(d.refinements[0].provenance, Some(prov()));
    assert!(
        d.related
            .iter()
            .any(|r| r.id == seed.id && r.kind == LinkKind::DerivedFrom)
    );
    // Model-authored question.
    let m = en
        .create_insight(InsightCapture {
            dialogue,
            turns: vec![],
            kind: InsightKind::Question,
            original: "What follows from this?".into(),
            author: TextAuthor::Model {
                model: "qwen3.5:9b".into(),
            },
            distilled: None,
            tags: vec![],
            seed: Some(EntryId::new()),
            private: false,
        })
        .await
        .expect("model insight");
    assert_eq!(m.kind, EntryKind::Question);
    assert_eq!(m.insight_kind, Some(InsightKind::Question));
    let o = en.originals(m.id).await.expect("originals");
    assert_eq!(
        o[0].author,
        TextAuthor::Model {
            model: "qwen3.5:9b".into()
        }
    );
    assert!(
        en.links(m.id).await.expect("links").is_empty(),
        "a missing seed adds no link"
    );
    assert_eq!(
        count(&s, "entries WHERE reviewed_at IS NULL").await,
        1,
        "only the seed is in the Inbox"
    );
}

#[tokio::test]
async fn llm_calls_are_counted_per_entry_version() {
    let (s, _dir) = store();
    let e = add(&s, "count my calls").await;
    let rec = |task: TaskKind, owner: Option<JobOwner>| LlmAuditRecord {
        at: now(),
        task,
        prompt_id: Some("p".into()),
        prompt_version: Some(1),
        model: "m".into(),
        lane: Lane::Gpu,
        attempt: 1,
        outcome: "ok".into(),
        issues: vec!["none".into()],
        raw: "{}".into(),
        metrics: None,
        owner,
    };
    let audit = s.audit();
    audit
        .record(rec(TaskKind::Analyze, Some(JobOwner::Entry(e.id))))
        .await
        .expect("1");
    audit
        .record(rec(TaskKind::Rephrase, Some(JobOwner::Entry(e.id))))
        .await
        .expect("2");
    audit
        .record(rec(TaskKind::Embed, Some(JobOwner::Entry(e.id))))
        .await
        .expect("embed");
    audit
        .record(rec(TaskKind::Analyze, Some(JobOwner::System)))
        .await
        .expect("system");
    audit
        .record(rec(TaskKind::Analyze, None))
        .await
        .expect("none");
    audit
        .record(rec(
            TaskKind::Analyze,
            Some(JobOwner::Entry(EntryId::new())),
        ))
        .await
        .expect("unknown entry");
    assert_eq!(
        s.entries().count_llm_calls(e.id, 1).await.expect("count"),
        2
    );
    s.entries()
        .add_original(e.id, "v2".into(), TextAuthor::User)
        .await
        .expect("v2");
    audit
        .record(rec(TaskKind::Gloss, Some(JobOwner::Entry(e.id))))
        .await
        .expect("3");
    assert_eq!(
        s.entries().count_llm_calls(e.id, 1).await.expect("count"),
        2
    );
    assert_eq!(
        s.entries().count_llm_calls(e.id, 2).await.expect("count"),
        1
    );
    // The audit table is a ring of 500.
    for _ in 0..510 {
        audit
            .record(rec(TaskKind::Verify, None))
            .await
            .expect("ring");
    }
    assert_eq!(count(&s, "llm_audit").await, 500);
    assert_eq!(
        s.entries().count_llm_calls(e.id, 1).await.expect("count"),
        2,
        "kept outside the ring"
    );
}

#[tokio::test]
async fn tag_vocabulary_ranks_by_use() {
    let (s, _dir) = store();
    for (text, tags) in [
        ("a", vec!["virtue", "death"]),
        ("b", vec!["virtue"]),
        ("c", vec!["virtue", "time"]),
        ("d", vec!["death"]),
    ] {
        let mut c = capture(text);
        c.tags = tags.into_iter().map(str::to_owned).collect();
        s.entries()
            .create(c, EntryKind::Thought, text.into())
            .await
            .expect("create");
    }
    assert_eq!(
        s.entries().tag_vocabulary(2).await.expect("vocab"),
        vec!["virtue".to_owned(), "death".to_owned()]
    );
    assert_eq!(s.entries().tag_vocabulary(0).await.expect("vocab").len(), 3);
}

#[tokio::test]
async fn resolve_cite_key_covers_entries_aliases_and_resources() {
    let (s, _dir) = store();
    let e = add(&s, "a citable note").await;
    match s
        .entries()
        .resolve_cite_key(format!("  @{}  ", e.cite_key.to_uppercase()))
        .await
        .expect("resolve")
    {
        Some(CiteTargetView::Entry(x)) => assert_eq!(x.id, e.id),
        other => panic!("unexpected {other:?}"),
    }
    let r = resource(
        "On the Shortness of Life",
        &["Seneca"],
        Some(49),
        "https://brevitate",
    );
    let rid = s
        .resources()
        .upsert_ranked(
            e.id,
            RunId::new(),
            vec![ranked(r, SuggestionState::Suggested)],
        )
        .await
        .expect("upsert")[0];
    let key = s.resources().cite_key(e.id, rid).await.expect("key");
    assert_eq!(key, "seneca-shortness-life-49");
    match s
        .entries()
        .resolve_cite_key(key.clone())
        .await
        .expect("resolve")
    {
        Some(CiteTargetView::Resource { resource, entry }) => {
            assert_eq!(resource.id, rid);
            assert_eq!(entry, e.id);
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(
        s.entries()
            .resolve_cite_key("nobody-knows".into())
            .await
            .expect("resolve")
            .is_none()
    );
    assert!(
        s.entries()
            .resolve_cite_key("  @ ".into())
            .await
            .expect("resolve")
            .is_none()
    );
}

/// Exercises the entry page assembly with every part present.
#[tokio::test]
async fn detail_assembles_every_part() {
    let (s, _dir) = store();
    let e = add(&s, "a full note").await;
    let en = s.entries();
    en.put_analysis(e.id, analysis(1, EntryKind::Thought, "Full", &[]))
        .await
        .expect("analysis");
    s.stages()
        .set(
            e.id,
            1,
            cb_types::Stage::Analyze,
            cb_types::StageState::Done,
            "k".into(),
        )
        .await
        .expect("stage");
    s.query_log()
        .append(
            Some(e.id),
            cb_types::QueryLogEntry {
                source: SourceId::Wikipedia,
                query: "full note".into(),
                trigger: cb_types::QueryTrigger::Enrichment,
                sent_at: now(),
                results: Some(3),
                from_cache: false,
            },
        )
        .await
        .expect("log");
    let d = en.detail(e.id).await.expect("d").expect("e");
    assert!(d.analysis.is_some());
    assert_eq!(d.stages.len(), 1);
    assert_eq!(d.sent_to_internet.len(), 1);
    assert!(d.placements.is_empty());
    assert_eq!(d.summary, en.summary(e.id).await.expect("s").expect("e"));
}

/// What related notes are found by: the words and tags of live notes, and the notes nobody looked for yet.
#[tokio::test]
async fn notes_are_found_by_a_word_and_by_a_tag() {
    use crate::Shared;
    let (s, _dir) = store();
    let (a, b, c) = (add(&s, "Identity through time").await, add(&s, "Two identities").await, add(&s, "Heaps").await);
    s.entries().apply_model_metadata(c.id, &analysis(1, EntryKind::Thought, "Heaps", &["personal identity"])).await.expect("tags");
    let ask = || vec![Shared::Word("identity".into()), Shared::Tag("personal identity".into()), Shared::Word("?".into())];
    let sorted = |mut v: Vec<EntryId>| {
        v.sort();
        v
    };
    let (notes, found) = s.search().having(ask()).await.expect("search");
    assert_eq!((notes, sorted(found[0].clone())), (3, sorted(vec![a.id, b.id, c.id])));
    assert_eq!((&found[1], &found[2]), (&vec![c.id], &vec![]));
    s.entries().delete(b.id, DeleteMode::SoftDelete).await.expect("trash");
    let (_, found) = s.search().having(ask()).await.expect("search");
    assert!(!found[0].contains(&b.id));
    assert_eq!(s.stages().to_link(false).await.expect("ids"), vec![c.id, a.id]);
}
