//! `parse_query` / `render_query` (§12 `cb-text`, §13 `text`): every `sort:<key>[-asc|-desc]`, `in:<name>` ->
//! `CollectionRef::Name`, `has:links`, `is:trashed` / `is:archived` -> `Visibility::Only`, and round trips of
//! generated queries.

use cb_text::query::{FilterChip, parse_query, render_query};
use cb_types::{
    AttributionStatus, CollectionId, CollectionRef, EntryKind, EntryQuery, EntrySort, EntryStatus,
    PlacementFilter, SortDir, SourceId, Timestamp, Visibility,
};
use proptest::prelude::*;

fn now() -> Timestamp {
    "2026-12-16T15:30:00Z".parse().expect("valid timestamp")
}

fn ts(s: &str) -> Timestamp {
    s.parse().expect("valid timestamp")
}

fn parse(raw: &str) -> EntryQuery {
    parse_query(raw, now()).0
}

/// `render_query(q)` parses back to `q`.
fn assert_round_trip(q: &EntryQuery) {
    let rendered = render_query(q);
    let back = parse(&rendered);
    assert_eq!(&back, q, "rendered as {rendered:?}");
}

#[test]
fn every_sort_key_with_and_without_suffix() {
    let keys: &[(&str, EntrySort, SortDir)] = &[
        ("new", EntrySort::Created, SortDir::Desc),
        ("old", EntrySort::Created, SortDir::Asc),
        ("touched", EntrySort::Updated, SortDir::Desc),
        ("relevance", EntrySort::Relevance, SortDir::Desc),
        ("title", EntrySort::Title, SortDir::Asc),
        ("kind", EntrySort::Kind, SortDir::Asc),
        ("tags", EntrySort::Tags, SortDir::Asc),
        ("author", EntrySort::Author, SortDir::Asc),
        ("sources", EntrySort::Sources, SortDir::Desc),
        ("used", EntrySort::Used, SortDir::Desc),
        ("status", EntrySort::Status, SortDir::Asc),
        ("stale", EntrySort::Stale, SortDir::Asc),
    ];
    let mut covered = std::collections::HashSet::new();
    for &(key, sort, default) in keys {
        for (suffix, dir) in [
            ("", default),
            ("-asc", SortDir::Asc),
            ("-desc", SortDir::Desc),
        ] {
            for text in ["", "seneca "] {
                let raw = format!("{text}sort:{key}{suffix}");
                let (q, chips) = parse_query(&raw, now());
                assert_eq!((q.sort, q.dir), (sort, dir), "{raw}");
                assert_eq!(chips.len(), 1, "{raw}");
                assert!(chips[0].label.starts_with("Sort: "), "{raw}");
                assert_round_trip(&q);
                covered.insert((sort, dir));
            }
        }
        if key != "new" && key != "old" {
            assert_eq!(
                default,
                sort.default_dir(),
                "{key} uses EntrySort::default_dir"
            );
        }
    }
    for sort in EntrySort::ALL {
        for dir in [SortDir::Asc, SortDir::Desc] {
            assert!(
                covered.contains(&(sort, dir)),
                "{sort:?} {dir:?} has a sort: term"
            );
        }
    }
}

#[test]
fn default_sort_depends_on_free_text() {
    let q = parse("");
    assert_eq!((q.sort, q.dir), (EntrySort::Created, SortDir::Desc));
    assert_eq!(q, EntryQuery::default());
    let q = parse("seneca");
    assert_eq!((q.sort, q.dir), (EntrySort::Relevance, SortDir::Desc));
    // An explicit sort survives the round trip either way.
    let q = parse("seneca sort:new");
    assert_eq!((q.sort, q.dir), (EntrySort::Created, SortDir::Desc));
    assert_eq!(render_query(&q), "sort:new seneca");
    assert_round_trip(&q);
    let q = parse("sort:relevance");
    assert_eq!(render_query(&q), "sort:relevance");
    assert_round_trip(&q);
}

#[test]
fn design_example() {
    let (q, chips) = parse_query(
        "#stoicism kind:quote is:homeless by:seneca since:30d sort:stale",
        now(),
    );
    assert_eq!(q.tags_all, vec!["stoicism"]);
    assert_eq!(q.kinds, vec![EntryKind::Quote]);
    assert_eq!(q.placement, PlacementFilter::Homeless);
    assert_eq!(q.author.as_deref(), Some("seneca"));
    assert_eq!(
        q.created,
        Some((ts("2026-11-16T15:30:00Z"), Timestamp::MAX))
    );
    assert_eq!((q.sort, q.dir), (EntrySort::Stale, SortDir::Asc));
    assert_eq!(q.text, None);
    let labels: Vec<&str> = chips.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        vec![
            "#stoicism",
            "Kind: quote",
            "Homeless",
            "By: seneca",
            "Since 30d",
            "Sort: stale"
        ]
    );
    assert_round_trip(&q);
}

#[test]
fn folio_by_name_and_id() {
    let q = parse("in:Idleness");
    assert_eq!(
        q.collection,
        Some(CollectionRef::Name("Idleness".to_owned()))
    );
    assert_round_trip(&q);
    let q = parse(r#"in:"Idle Hours""#);
    assert_eq!(
        q.collection,
        Some(CollectionRef::Name("Idle Hours".to_owned()))
    );
    assert_eq!(render_query(&q), r#"in:"Idle Hours""#);
    assert_round_trip(&q);
    let id = "0190f5c2-7b1e-7c3a-9d2e-1f2a3b4c5d6e";
    let q = parse(&format!("collection:{id}"));
    assert_eq!(
        q.collection,
        Some(CollectionRef::Id(id.parse().expect("uuid")))
    );
    assert_round_trip(&q);
}

#[test]
fn visibility_and_has_terms() {
    let q = parse("is:trashed");
    assert_eq!(
        (q.trashed, q.archived),
        (Visibility::Only, Visibility::Exclude)
    );
    assert_round_trip(&q);
    let q = parse("is:archived");
    assert_eq!(
        (q.archived, q.trashed),
        (Visibility::Only, Visibility::Exclude)
    );
    assert_round_trip(&q);
    let q = parse("include:archived include:trashed");
    assert_eq!(
        (q.archived, q.trashed),
        (Visibility::Include, Visibility::Include)
    );
    assert_round_trip(&q);
    let q = parse("-is:archived");
    assert_eq!(q.archived, Visibility::Exclude);
    let q = parse("has:links");
    assert_eq!(q.has_links, Some(true));
    assert_round_trip(&q);
    let q = parse("-has:links has:sources");
    assert_eq!((q.has_links, q.has_sources), (Some(false), Some(true)));
    assert_round_trip(&q);
}

#[test]
fn is_terms() {
    let q = parse("is:inbox is:untagged is:flagged is:private is:starred is:housed");
    assert!(q.inbox && q.untagged && q.flagged_only);
    assert_eq!((q.private, q.starred), (Some(true), Some(true)));
    assert_eq!(q.placement, PlacementFilter::Placed);
    assert_round_trip(&q);
    let q = parse("-is:private -is:starred -is:homeless");
    assert_eq!((q.private, q.starred), (Some(false), Some(false)));
    assert_eq!(q.placement, PlacementFilter::Placed);
    assert_round_trip(&q);
    // `#private` mirrors the capture grammar; a quoted tag named "private" stays a tag.
    let q = parse("#private -#Private");
    assert_eq!(q.private, Some(false));
    assert!(q.tags_all.is_empty());
    let q = parse(r#"#"private""#);
    assert_eq!(q.tags_all, vec!["private"]);
    assert_eq!(q.private, None);
    assert_round_trip(&q);
}

#[test]
fn tags_kinds_sources_statuses() {
    let (q, chips) = parse_query(
        r#"#fear -#anger #"free will" kind:quote,thought KIND:Excerpts"#,
        now(),
    );
    assert_eq!(q.tags_all, vec!["fear", "free will"]);
    assert_eq!(q.tags_none, vec!["anger"]);
    assert_eq!(
        q.kinds,
        vec![EntryKind::Quote, EntryKind::Thought, EntryKind::Excerpt]
    );
    assert_eq!(chips.iter().filter(|c| c.negated).count(), 1);
    assert_round_trip(&q);
    for (raw, want) in [
        ("source:sep", SourceId::Sep),
        ("source:openalex", SourceId::OpenAlex),
        ("source:open_alex_semantic", SourceId::OpenAlexSemantic),
        ("source:Europe-PMC", SourceId::EuropePmc),
        ("source:semanticscholar", SourceId::SemanticScholar),
    ] {
        let q = parse(raw);
        assert_eq!(q.source, Some(want), "{raw}");
        assert_round_trip(&q);
    }
    for s in SourceId::ALL {
        let q = EntryQuery {
            source: Some(s),
            ..EntryQuery::default()
        };
        assert_round_trip(&q);
    }
    let q = parse("status:failed status:partial attribution:misattributed");
    assert_eq!(q.statuses, vec![EntryStatus::Failed, EntryStatus::Partial]);
    assert_eq!(q.attribution, Some(AttributionStatus::Misattributed));
    assert_round_trip(&q);
    for a in AttributionStatus::ALL {
        assert_round_trip(&EntryQuery {
            attribution: Some(a),
            ..EntryQuery::default()
        });
    }
    for s in EntryStatus::ALL {
        assert_round_trip(&EntryQuery {
            statuses: vec![s],
            ..EntryQuery::default()
        });
    }
    for k in EntryKind::ALL {
        assert_round_trip(&EntryQuery {
            kinds: vec![k],
            ..EntryQuery::default()
        });
    }
}

#[test]
fn dates() {
    let q = parse("before:2024");
    assert_eq!(
        q.created,
        Some((Timestamp::MIN, ts("2024-01-01T00:00:00Z")))
    );
    assert_eq!(render_query(&q), "before:2024-01-01");
    let q = parse("after:2024-03");
    assert_eq!(
        q.created,
        Some((ts("2024-04-01T00:00:00Z"), Timestamp::MAX))
    );
    assert_eq!(render_query(&q), "since:2024-04-01");
    let q = parse("after:2024-03 before:2024-05");
    assert_eq!(
        q.created,
        Some((ts("2024-04-01T00:00:00Z"), ts("2024-05-01T00:00:00Z")))
    );
    assert_round_trip(&q);
    let q = parse("since:2024-02-29 after:2024-01-15");
    assert_eq!(
        q.created,
        Some((ts("2024-02-29T00:00:00Z"), Timestamp::MAX))
    );
    for (raw, from) in [
        ("since:7d", "2026-12-09T15:30:00Z"),
        ("since:4w", "2026-11-18T15:30:00Z"),
        ("since:3m", "2026-09-16T15:30:00Z"),
        ("since:1y", "2025-12-16T15:30:00Z"),
    ] {
        let q = parse(raw);
        assert_eq!(q.created, Some((ts(from), Timestamp::MAX)), "{raw}");
        assert_round_trip(&q);
    }
    let q = parse("since:2024-05-01T08:30:00Z before:2024-06-01T00:00:00.5Z");
    assert_eq!(
        q.created,
        Some((ts("2024-05-01T08:30:00Z"), ts("2024-06-01T00:00:00.5Z")))
    );
    assert_round_trip(&q);
    // Invalid dates are free text.
    for raw in [
        "before:2023-02-29",
        "after:24",
        "since:abc",
        "since:9999999d",
        "before:2024-1-1x",
    ] {
        let q = parse(raw);
        assert_eq!(q.created, None, "{raw}");
        assert_eq!(q.text.as_deref(), Some(raw), "{raw}");
    }
}

#[test]
fn free_text_and_phrases() {
    let (q, chips) = parse_query(
        r#"  imagination   "suffer more"  kind:quote reality "#,
        now(),
    );
    assert_eq!(
        q.text.as_deref(),
        Some(r#"imagination "suffer more" reality"#)
    );
    assert_eq!(chips.len(), 1);
    assert_round_trip(&q);
    // Unknown keys and values, and unrepresentable negations, are free text.
    let q = parse("foo:bar kind:poem -is:inbox -kind:quote http://example.com");
    assert_eq!(
        q.text.as_deref(),
        Some("foo:bar kind:poem -is:inbox -kind:quote http://example.com")
    );
    assert_round_trip(&q);
    // An unterminated phrase runs to the end and still round-trips.
    let q = parse(r#"#x "half typed phrase"#);
    assert_eq!(q.text.as_deref(), Some(r#""half typed phrase"#));
    assert_round_trip(&q);
    // ...without taking trailing whitespace along (found by `parse_render_parse_is_stable`).
    let q = parse("“ ");
    assert_eq!(q.text.as_deref(), Some("“"));
    assert_round_trip(&q);
    let q = parse("by:\"Marcus  ");
    assert_eq!(q.author.as_deref(), Some("Marcus"));
}

#[test]
fn incomplete_terms_are_ignored() {
    let (q, chips) = parse_query("kind: # -# by: sort: kind:, status:,,", now());
    assert_eq!(q, EntryQuery::default());
    assert!(chips.is_empty());
}

#[test]
fn lists_being_typed_keep_their_chip() {
    // A trailing comma while the next item is typed does not turn the term into free text.
    let (q, chips) = parse_query("kind:quote,", now());
    assert_eq!(q.kinds, vec![EntryKind::Quote]);
    assert_eq!(q.text, None);
    assert_eq!(chips.len(), 1);
    let (q, chips) = parse_query("status:failed,,partial,", now());
    assert_eq!(q.statuses, vec![EntryStatus::Failed, EntryStatus::Partial]);
    assert_eq!(chips.len(), 1);
    assert_round_trip(&q);
    // An invalid item still makes the whole term free text.
    let (q, chips) = parse_query("kind:quote,poem", now());
    assert_eq!(q.text.as_deref(), Some("kind:quote,poem"));
    assert!(chips.is_empty());
}

#[test]
fn fully_open_created_range_round_trips() {
    let q = EntryQuery {
        created: Some((Timestamp::MIN, Timestamp::MAX)),
        ..EntryQuery::default()
    };
    assert_round_trip(&q);
    let q = parse(&format!("before:{}", Timestamp::MAX));
    assert_eq!(q.created, Some((Timestamp::MIN, Timestamp::MAX)));
    assert_round_trip(&q);
    let q = parse(&format!("since:{}", Timestamp::MIN));
    assert_eq!(q.created, Some((Timestamp::MIN, Timestamp::MAX)));
    assert_round_trip(&q);
}

#[test]
fn relative_since_renders_as_the_resolved_instant() {
    // Documented on `render_query`: smart collections must store the raw text to follow the clock.
    let q = parse("since:7d");
    assert_eq!(render_query(&q), "since:2026-12-09T15:30:00Z");
}

#[test]
fn chips_cover_their_terms() {
    let raw = "  -#anger  by:\"Marcus Aurelius\" words is:starred";
    let (_, chips) = parse_query(raw, now());
    let covered: Vec<(&str, bool)> = chips
        .iter()
        .map(|c| (&raw[c.span.clone()], c.negated))
        .collect();
    assert_eq!(
        covered,
        vec![
            ("-#anger", true),
            ("by:\"Marcus Aurelius\"", false),
            ("is:starred", false)
        ]
    );
    assert_eq!(
        chips[1],
        FilterChip {
            label: "By: Marcus Aurelius".to_owned(),
            span: 11..31,
            negated: false
        }
    );
}

#[test]
fn quoted_values_render_quoted() {
    let q = EntryQuery {
        author: Some("Marcus Aurelius".to_owned()),
        tags_all: vec!["free will".to_owned(), "c++".to_owned()],
        tags_none: vec!["say \"no\"".to_owned()],
        ..EntryQuery::default()
    };
    assert_eq!(
        render_query(&q),
        r#"#"free will" #c++ -#“say "no"” by:"Marcus Aurelius""#
    );
    assert_round_trip(&q);
}

// -------------------------------------------------------------------------------------------------------------------
// Properties
// -------------------------------------------------------------------------------------------------------------------

fn any_kind() -> impl Strategy<Value = EntryKind> {
    prop::sample::select(EntryKind::ALL.to_vec())
}

fn any_status() -> impl Strategy<Value = EntryStatus> {
    prop::sample::select(EntryStatus::ALL.to_vec())
}

fn any_visibility() -> impl Strategy<Value = Visibility> {
    prop::sample::select(vec![
        Visibility::Exclude,
        Visibility::Include,
        Visibility::Only,
    ])
}

fn any_timestamp() -> impl Strategy<Value = Timestamp> {
    prop_oneof![
        // Midnights (rendered as dates).
        (-3_000i64..60_000).prop_map(|d| Timestamp::from_second(d * 86_400).expect("in range")),
        // Arbitrary instants with nanoseconds.
        (-30_000_000_000i64..250_000_000_000, 0i32..1_000_000_000)
            .prop_map(|(s, ns)| Timestamp::new(s, ns).expect("in range")),
    ]
}

fn any_created() -> impl Strategy<Value = Option<(Timestamp, Timestamp)>> {
    prop_oneof![
        Just(None),
        (any_timestamp(), any_timestamp()).prop_map(|(a, b)| Some((a, b))),
        any_timestamp().prop_map(|a| Some((a, Timestamp::MAX))),
        any_timestamp().prop_map(|b| Some((Timestamp::MIN, b))),
        Just(Some((Timestamp::MIN, Timestamp::MAX))),
    ]
}

/// Free text as `parse_query` produces it: words and phrases that are not terms, joined by single spaces.
fn any_text() -> impl Strategy<Value = Option<String>> {
    let word = prop_oneof![
        "[a-zé]{1,8}".prop_map(|w| w),
        "[a-z]{1,5} [a-z]{1,5}".prop_map(|p| format!("\"{p}\"")),
    ];
    prop::option::of(prop::collection::vec(word, 1..4).prop_map(|ws| ws.join(" ")))
}

fn any_value() -> impl Strategy<Value = String> {
    "[A-Za-zÀ-ÿ0-9][A-Za-zÀ-ÿ0-9 .'_:#-]{0,14}"
}

prop_compose! {
    fn any_query()(
        text in any_text(),
        kinds in prop::collection::vec(any_kind(), 0..3),
        tags_all in prop::collection::vec(prop_oneof![any_value(), Just("private".to_owned())], 0..3),
        tags_none in prop::collection::vec(any_value(), 0..2),
        author in prop::option::of(any_value()),
        collection in prop::option::of(prop_oneof![
            any_value().prop_map(CollectionRef::Name),
            any::<u128>().prop_map(|u| CollectionRef::Id(CollectionId::from_uuid(uuid::Uuid::from_u128(u)))),
        ]),
        source in prop::option::of(prop::sample::select(SourceId::ALL.to_vec())),
        statuses in prop::collection::vec(any_status(), 0..3),
        placement in prop::sample::select(vec![PlacementFilter::Any, PlacementFilter::Homeless, PlacementFilter::Placed]),
        created in any_created(),
        attribution in prop::option::of(prop::sample::select(AttributionStatus::ALL.to_vec())),
        flags in any::<(bool, bool, bool)>(),
        options in any::<(Option<bool>, Option<bool>, Option<bool>, Option<bool>)>(),
        archived in any_visibility(),
        trashed in any_visibility(),
        sort in prop::sample::select(EntrySort::ALL.to_vec()),
        dir in prop::sample::select(vec![SortDir::Asc, SortDir::Desc]),
    ) -> EntryQuery {
        EntryQuery {
            text, kinds, tags_all, tags_none, author, collection, source, statuses, placement, created, attribution,
            flagged_only: flags.0, untagged: flags.1, inbox: flags.2,
            starred: options.0, private: options.1, has_sources: options.2, has_links: options.3,
            archived, trashed, pinned_first: false, sort, dir, offset: 0, limit: EntryQuery::DEFAULT_LIMIT,
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn rendered_queries_parse_back(q in any_query()) {
        let rendered = render_query(&q);
        prop_assert_eq!(parse(&rendered), q, "rendered as {:?}", rendered);
    }

    /// Whatever the user types, rendering the parse and parsing again changes nothing, and nothing panics.
    #[test]
    fn parse_render_parse_is_stable(
        raw in prop_oneof![r#"[a-z#:" \-“é0-9.,()]{0,40}"#, r"[a-z#: \-“”é0-9.,()]{0,40}"],
    ) {
        let (q, chips) = parse_query(&raw, now());
        for c in &chips {
            prop_assert!(c.span.start < c.span.end && c.span.end <= raw.len());
            prop_assert!(raw.is_char_boundary(c.span.start) && raw.is_char_boundary(c.span.end));
        }
        let rendered = render_query(&q);
        prop_assert_eq!(parse(&rendered), q, "rendered as {:?}", rendered);
    }

    #[test]
    fn terms_parse_with_any_keys(
        key in prop::sample::select(vec![
            "kind", "by", "in", "collection", "source", "is", "has", "include", "status", "attribution", "before",
            "after", "since", "sort",
        ]),
        value in r##"[a-zA-Z0-9\-:"#._]{0,20}"##,
        neg in any::<bool>(),
    ) {
        let raw = format!("{}{key}:{value}", if neg { "-" } else { "" });
        let (q, _) = parse_query(&raw, now());
        let rendered = render_query(&q);
        prop_assert_eq!(parse(&rendered), q, "rendered as {:?}", rendered);
    }
}
