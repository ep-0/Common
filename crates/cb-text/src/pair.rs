//! Choosing two unrelated notes from the Common Book so putting them side by side can spark a new thought.

use std::collections::HashSet;

use cb_types::{EntryId, EntrySummary};

/// Maximum number of candidate notes considered in one draw, keeping the pair search instantaneous even for large books.
const POOL_LIMIT: usize = 80;

/// Pairs within this many points of the best distance score form the distant tier that `salt` draws from.
const DISTANT_TIER: i64 = 12;

/// Normalizes a pair of entry ids so `(a, b)` and `(b, a)` compare equal.
#[must_use]
pub fn canonical_pair(a: EntryId, b: EntryId) -> (EntryId, EntryId) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Picks two notes that sit far apart — disjoint tags, different kinds, different authors, different words,
/// and written at different times — returning their indices in `entries`.
///
/// Pairs already listed in `seen` (in either order) are skipped until none remain, at which point the full
/// set is eligible again. `salt` deterministically varies which pair in the distant tier is drawn so
/// repeated draws move calmly through the book. Archived notes are passed over when at least two unarchived
/// notes exist.
#[must_use]
pub fn pick_unrelated_pair(
    entries: &[EntrySummary],
    seen: &[(EntryId, EntryId)],
    salt: u64,
) -> Option<(usize, usize)> {
    if entries.len() < 2 {
        return None;
    }

    let mut active: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter_map(|(ix, e)| (!e.archived).then_some(ix))
        .collect();
    let pool_all = if active.len() >= 2 {
        active
    } else {
        active.clear();
        (0..entries.len()).collect()
    };

    let pool = sample_pool(&pool_all, entries, salt);
    if pool.len() < 2 {
        return None;
    }

    let seen_set: HashSet<(EntryId, EntryId)> =
        seen.iter().map(|&(a, b)| canonical_pair(a, b)).collect();

    let features: Vec<NoteFeatures> = pool.iter().map(|&ix| NoteFeatures::of(&entries[ix])).collect();

    pick_from_pool(&pool, &features, entries, &seen_set, salt, true)
        .or_else(|| pick_from_pool(&pool, &features, entries, &seen_set, salt, false))
}

fn sample_pool(indices: &[usize], entries: &[EntrySummary], salt: u64) -> Vec<usize> {
    if indices.len() <= POOL_LIMIT {
        return indices.to_vec();
    }
    let mut ranked: Vec<(u64, usize)> = indices
        .iter()
        .map(|&ix| (mix_u64(id_hash(entries[ix].id) ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)), ix))
        .collect();
    ranked.sort_unstable_by_key(|&(h, _)| h);
    ranked.truncate(POOL_LIMIT);
    ranked.into_iter().map(|(_, ix)| ix).collect()
}

fn pick_from_pool(
    pool: &[usize],
    features: &[NoteFeatures],
    entries: &[EntrySummary],
    seen: &HashSet<(EntryId, EntryId)>,
    salt: u64,
    skip_seen: bool,
) -> Option<(usize, usize)> {
    let mut scored: Vec<(i64, usize, usize)> = Vec::new();
    let mut best = i64::MIN;

    for i in 0..pool.len() {
        for j in (i + 1)..pool.len() {
            let (ix_a, ix_b) = (pool[i], pool[j]);
            if skip_seen && seen.contains(&canonical_pair(entries[ix_a].id, entries[ix_b].id)) {
                continue;
            }
            let score = distance_score(&entries[ix_a], &features[i], &entries[ix_b], &features[j]);
            if score > best {
                best = score;
            }
            scored.push((score, ix_a, ix_b));
        }
    }

    if scored.is_empty() {
        return None;
    }

    let cutoff = best.saturating_sub(DISTANT_TIER);
    scored
        .into_iter()
        .filter(|&(score, _, _)| score >= cutoff)
        .min_by_key(|&(_, a, b)| pair_key(entries[a].id, entries[b].id, salt))
        .map(|(_, a, b)| (a, b))
}

struct NoteFeatures {
    tags: HashSet<String>,
    words: HashSet<String>,
    author: Option<String>,
}

impl NoteFeatures {
    fn of(entry: &EntrySummary) -> Self {
        let tags = entry
            .tags
            .iter()
            .map(|t| t.name.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        let words = significant_words(&entry.display_text);
        let author = entry
            .author
            .as_deref()
            .map(|a| a.trim().to_ascii_lowercase())
            .filter(|a| !a.is_empty());
        Self { tags, words, author }
    }
}

fn distance_score(
    a: &EntrySummary,
    fa: &NoteFeatures,
    b: &EntrySummary,
    fb: &NoteFeatures,
) -> i64 {
    let mut score = 0i64;

    // Tags: disjoint tagged notes sit furthest apart; shared tags pull them together.
    let shared_tags = fa.tags.intersection(&fb.tags).count();
    if shared_tags > 0 {
        score -= 25 * (shared_tags as i64).min(4);
    } else if !fa.tags.is_empty() && !fb.tags.is_empty() {
        score += 40;
    } else if !fa.tags.is_empty() || !fb.tags.is_empty() {
        score += 20;
    } else {
        score += 15;
    }

    // Different note kinds (e.g. a quote beside a question or thought).
    if a.kind != b.kind {
        score += 18;
    }

    // Different authors when attributed.
    match (&fa.author, &fb.author) {
        (Some(aa), Some(ab)) if aa == ab => score -= 15,
        (Some(_), Some(_)) => score += 16,
        (Some(_), None) | (None, Some(_)) => score += 8,
        (None, None) => {}
    }

    // Time separation, capped at one year (0..=20).
    let days = (a.created_at.as_second() - b.created_at.as_second()).unsigned_abs() / 86_400;
    score += ((days.min(365) * 20) / 365) as i64;

    // Shared content words lower the score so two untagged notes on the same topic stay apart.
    let shared_words = fa.words.intersection(&fb.words).count();
    score -= 4 * (shared_words as i64).min(6);

    score
}

fn significant_words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .map(str::to_lowercase)
        .collect()
}

fn id_hash(id: EntryId) -> u64 {
    let n = id.as_uuid().as_u128();
    mix_u64((n as u64) ^ ((n >> 64) as u64))
}

fn pair_key(a: EntryId, b: EntryId, salt: u64) -> u64 {
    let (lo, hi) = canonical_pair(a, b);
    mix_u64(id_hash(lo) ^ id_hash(hi).rotate_left(17) ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

fn mix_u64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cb_types::{EntryKind, EntryStatus, Provenance, TagView, Timestamp};
    use uuid::Uuid;

    fn note(
        n: u128,
        kind: EntryKind,
        text: &str,
        tags: &[&str],
        author: Option<&str>,
        day_offset: i64,
    ) -> EntrySummary {
        let base: Timestamp = "2026-06-01T12:00:00Z".parse().unwrap();
        let created = Timestamp::from_second(base.as_second() + day_offset * 86_400).unwrap();
        EntrySummary {
            id: EntryId::from_uuid(Uuid::from_u128(n)),
            kind,
            title: text.into(),
            display_text: text.into(),
            showing_refinement: false,
            tags: tags
                .iter()
                .map(|t| TagView { name: (*t).into(), provenance: Provenance::User })
                .collect(),
            created_at: created,
            updated_at: created,
            status: EntryStatus::Ready,
            pinned: false,
            archived: false,
            private: false,
            placed_in_docs: 0,
            saved_resources: 0,
            resources: 0,
            attribution: None,
            flagged: false,
            starred: false,
            insight_kind: None,
            author: author.map(str::to_owned),
            last_seen_at: None,
            cite_key: format!("note-{n}"),
            in_inbox: false,
        }
    }

    #[test]
    fn fewer_than_two_notes_returns_none() {
        assert_eq!(pick_unrelated_pair(&[], &[], 0), None);
        let one = [note(1, EntryKind::Thought, "Alone.", &[], None, 0)];
        assert_eq!(pick_unrelated_pair(&one, &[], 0), None);
    }

    #[test]
    fn prefers_disjoint_tags_and_distinct_kinds() {
        let entries = [
            note(1, EntryKind::Thought, "Habits shape character.", &["ethics"], None, 0),
            note(2, EntryKind::Thought, "Character comes from habit.", &["ethics"], None, 1),
            note(3, EntryKind::Quote, "Maps leave out the terrain.", &["cartography"], Some("Korzybski"), 120),
        ];
        let (a, b) = pick_unrelated_pair(&entries, &[], 0).expect("a pair");
        assert!(a == 2 || b == 2, "should include the distant cartography quote: got ({a}, {b})");
    }

    #[test]
    fn skips_seen_pairs_until_all_are_seen() {
        let entries = [
            note(1, EntryKind::Thought, "First idea about rivers.", &["water"], None, 0),
            note(2, EntryKind::Quote, "Second idea about bridges.", &["stone"], Some("A"), 40),
            note(3, EntryKind::Question, "Third idea about clocks?", &["time"], None, 90),
        ];
        let mut seen = Vec::new();
        for step in 0..3u64 {
            let (a, b) = pick_unrelated_pair(&entries, &seen, step).expect("unseen pair");
            let key = canonical_pair(entries[a].id, entries[b].id);
            assert!(!seen.contains(&key), "repeated pair on step {step}");
            seen.push(key);
        }
        // Once all pairs have been seen, drawing again still yields a valid pair.
        assert!(pick_unrelated_pair(&entries, &seen, 4).is_some());
    }

    #[test]
    fn passes_over_archived_notes_when_active_ones_exist() {
        let mut archived = note(3, EntryKind::Quote, "Very distant archived quote.", &["astronomy"], Some("Kepler"), 300);
        archived.archived = true;
        let entries = [
            note(1, EntryKind::Thought, "One active note.", &["a"], None, 0),
            note(2, EntryKind::Thought, "Another active note.", &["a"], None, 1),
            archived,
        ];
        let (a, b) = pick_unrelated_pair(&entries, &[], 0).expect("active pair");
        assert_eq!((a.min(b), a.max(b)), (0, 1));
    }
}
