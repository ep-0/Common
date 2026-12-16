//! The flat in-memory vector table and brute-force top-k search.

use std::cmp::Ordering;

use cb_store::VecOwner;

/// Every loaded vector of one (model, dims) key, row-major: row `i` is `data[i * dims..(i + 1) * dims]` and belongs to
/// `owners[i]`. Invariant: `data.len() == owners.len() * dims`. Rows are L2-normalized.
#[derive(Clone, Debug, Default)]
pub struct VectorTable {
    pub owners: Vec<VecOwner>,
    pub data: Vec<f32>,
    pub dims: usize,
}

impl VectorTable {
    /// Row `i` as a slice. A row the data does not cover (a broken invariant) reads as empty, never panics.
    pub(crate) fn row(&self, i: usize) -> &[f32] {
        let Some(start) = i.checked_mul(self.dims) else {
            return &[];
        };
        let end = start.saturating_add(self.dims);
        self.data.get(start..end).unwrap_or(&[])
    }

    /// Number of rows.
    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        self.owners.len()
    }
}

/// Dot product of two equally long vectors. Vectors are L2-normalized, so this is the cosine similarity.
/// Extra elements of the longer slice are ignored.
#[must_use]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Best-first order of `(row, score)` pairs: higher score first (by `f32::total_cmp`), then the lower row index.
/// A strict total order (row indices are unique), so any correct selection algorithm yields the same result.
pub(crate) fn best_first(a: &(usize, f32), b: &(usize, f32)) -> Ordering {
    b.1.total_cmp(&a.1).then(a.0.cmp(&b.0))
}

/// The `k` rows of `t` most similar to `q` (by [`dot`]), best first, as `(row index, score)`. Rows for which
/// `exclude` returns true are skipped. Ties keep the lower row index first. Must equal the naive
/// "score every row, sort, take k" implementation (§12).
///
/// Scores are ordered with `f32::total_cmp` (a NaN from a corrupt vector sorts above every number). The scan is
/// O(rows x dims) plus an O(rows) selection and an O(k log k) sort of the winners.
#[must_use]
pub fn top_k(
    q: &[f32],
    t: &VectorTable,
    k: usize,
    exclude: &dyn Fn(&VecOwner) -> bool,
) -> Vec<(usize, f32)> {
    if k == 0 {
        return Vec::new();
    }
    let mut scored: Vec<(usize, f32)> = t
        .owners
        .iter()
        .enumerate()
        .filter(|(_, owner)| !exclude(owner))
        .map(|(i, _)| (i, dot(q, t.row(i))))
        .collect();
    if scored.len() > k {
        scored.select_nth_unstable_by(k - 1, best_first);
        scored.truncate(k);
    }
    scored.sort_unstable_by(best_first);
    scored
}

/// Every row scoring at least `min_score`, best first (same order as [`top_k`]).
pub(crate) fn above(
    q: &[f32],
    t: &VectorTable,
    min_score: f32,
    exclude: &dyn Fn(&VecOwner) -> bool,
) -> Vec<(usize, f32)> {
    let mut scored: Vec<(usize, f32)> = t
        .owners
        .iter()
        .enumerate()
        .filter(|(_, owner)| !exclude(owner))
        .map(|(i, _)| (i, dot(q, t.row(i))))
        .filter(|(_, s)| *s >= min_score)
        .collect();
    scored.sort_unstable_by(best_first);
    scored
}

#[cfg(test)]
mod tests {
    use cb_types::EntryId;

    use super::*;

    /// xorshift64*: deterministic noise without a dependency.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        /// A value in [-1, 1], quantized to a few levels when `coarse` (so ties are common).
        fn value(&mut self, coarse: bool) -> f32 {
            if coarse {
                (self.below(5) as f32 - 2.0) / 2.0
            } else {
                (self.below(2_000_001) as f32 - 1_000_000.0) / 1_000_000.0
            }
        }
    }

    fn table(rng: &mut Rng, rows: usize, dims: usize, coarse: bool) -> VectorTable {
        let owners = (0..rows)
            .map(|i| VecOwner::Original {
                entry: EntryId::new(),
                version: u32::try_from(i % 3).unwrap() + 1,
            })
            .collect();
        let data = (0..rows * dims).map(|_| rng.value(coarse)).collect();
        VectorTable { owners, data, dims }
    }

    /// The reference: score every row, stable-sort by score descending (so ties keep the lower index), take k.
    fn naive(
        q: &[f32],
        t: &VectorTable,
        k: usize,
        exclude: &dyn Fn(&VecOwner) -> bool,
    ) -> Vec<(usize, f32)> {
        let mut all: Vec<(usize, f32)> = (0..t.owners.len())
            .filter(|i| !exclude(&t.owners[*i]))
            .map(|i| {
                let row = &t.data[i * t.dims..(i + 1) * t.dims];
                (i, q.iter().zip(row).map(|(a, b)| a * b).sum::<f32>())
            })
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.truncate(k);
        all
    }

    #[test]
    fn top_k_equals_the_naive_implementation() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for case in 0..400 {
            let coarse = case % 2 == 0;
            let rows = usize::try_from(rng.below(60)).unwrap();
            let dims = usize::try_from(rng.below(8)).unwrap() + 1;
            let t = table(&mut rng, rows, dims, coarse);
            let q: Vec<f32> = (0..dims).map(|_| rng.value(coarse)).collect();
            let k = usize::try_from(rng.below(70)).unwrap();
            let modulus = rng.below(4) + 2;
            let exclude = |o: &VecOwner| match o {
                VecOwner::Original { version, .. } => u64::from(*version) % modulus == 0,
                _ => false,
            };
            assert_eq!(
                top_k(&q, &t, k, &exclude),
                naive(&q, &t, k, &exclude),
                "case {case}: rows {rows}, dims {dims}, k {k}"
            );
            let none = |_: &VecOwner| false;
            assert_eq!(top_k(&q, &t, k, &none), naive(&q, &t, k, &none));
        }
    }

    #[test]
    fn ties_keep_the_lower_row_first() {
        let t = VectorTable {
            owners: (0..4).map(|_| VecOwner::Tag("t".into())).collect(),
            data: vec![1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0],
            dims: 2,
        };
        let got = top_k(&[1.0, 0.0], &t, 3, &|_| false);
        assert_eq!(got, vec![(0, 1.0), (2, 1.0), (3, 1.0)]);
    }

    #[test]
    fn edge_cases_never_panic() {
        let t = VectorTable {
            owners: vec![VecOwner::Tag("a".into()), VecOwner::Tag("b".into())],
            data: vec![0.6, 0.8],
            dims: 2,
        };
        assert!(top_k(&[1.0, 0.0], &t, 0, &|_| false).is_empty());
        // Row 1 is missing from `data`: it reads as empty (score 0) instead of panicking.
        assert_eq!(
            top_k(&[1.0, 0.0], &t, 10, &|_| false),
            vec![(0, 0.6), (1, 0.0)]
        );
        let zero = VectorTable {
            owners: vec![VecOwner::Tag("a".into())],
            data: Vec::new(),
            dims: 0,
        };
        assert_eq!(top_k(&[1.0], &zero, 1, &|_| false), vec![(0, 0.0)]);
        assert!(top_k(&[1.0], &VectorTable::default(), 5, &|_| false).is_empty());
    }

    #[test]
    fn above_filters_and_orders() {
        let t = VectorTable {
            owners: (0..4).map(|_| VecOwner::Tag("t".into())).collect(),
            data: vec![0.5, 0.9, 0.95, 0.2],
            dims: 1,
        };
        let got = above(&[1.0], &t, 0.5, &|_| false);
        assert_eq!(got, vec![(2, 0.95), (1, 0.9), (0, 0.5)]);
        assert!(above(&[1.0], &t, f32::NAN, &|_| false).is_empty());
    }
}
