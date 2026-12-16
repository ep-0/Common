//! `Vectors`: embedding vectors keyed by owner, model and dimensions (DESIGN §4.4, §5.1, §8.8).
//!
//! Storage: `owner_kind` is `original`, `refinement`, `resource` or `tag`; `owner_id` is the 16-byte id (an original
//! adds its version as 4 big-endian bytes; a tag is its UTF-8 name); `vec` is little-endian f32; `text_hash` is the
//! caller's u64 stored bit for bit as an INTEGER.

use std::collections::HashSet;

use cb_types::{EntryId, RefinementId, ResourceId};
use rusqlite::{Connection, params};

use crate::db::{Db, IdBlob, now, ts};
use crate::{Store, StoreError};

/// Default `missing` batch when `limit` is 0.
const DEFAULT_MISSING: u32 = 256;

/// What an embedding belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum VecOwner {
    /// One original version of an entry.
    Original {
        /// The entry.
        entry: EntryId,
        /// Its original version.
        version: u32,
    },
    /// A refinement.
    Refinement(RefinementId),
    /// A scholarly resource.
    Resource(ResourceId),
    /// A tag, by name.
    Tag(String),
}

impl VecOwner {
    /// The owner's kind.
    #[must_use]
    pub fn kind(&self) -> VecOwnerKind {
        match self {
            Self::Original { .. } => VecOwnerKind::Original,
            Self::Refinement(_) => VecOwnerKind::Refinement,
            Self::Resource(_) => VecOwnerKind::Resource,
            Self::Tag(_) => VecOwnerKind::Tag,
        }
    }

    /// The `owner_id` column value.
    fn owner_id(&self) -> Vec<u8> {
        match self {
            Self::Original { entry, version } => {
                let mut b = entry.blob().to_vec();
                b.extend_from_slice(&version.to_be_bytes());
                b
            }
            Self::Refinement(r) => r.blob().to_vec(),
            Self::Resource(r) => r.blob().to_vec(),
            Self::Tag(name) => name.as_bytes().to_vec(),
        }
    }

    /// Decodes an `owner_id` of `kind`; `None` for a malformed value.
    fn from_owner_id(kind: VecOwnerKind, b: &[u8]) -> Option<Self> {
        let id16 = |s: &[u8]| -> Option<[u8; 16]> { s.get(..16)?.try_into().ok() };
        match kind {
            VecOwnerKind::Original => {
                let entry = EntryId::from_blob(id16(b)?);
                let v: [u8; 4] = b.get(16..20)?.try_into().ok()?;
                (b.len() == 20).then_some(Self::Original {
                    entry,
                    version: u32::from_be_bytes(v),
                })
            }
            VecOwnerKind::Refinement => (b.len() == 16)
                .then(|| id16(b).map(|i| Self::Refinement(RefinementId::from_blob(i))))?,
            VecOwnerKind::Resource => (b.len() == 16)
                .then(|| id16(b).map(|i| Self::Resource(ResourceId::from_blob(i))))?,
            VecOwnerKind::Tag => String::from_utf8(b.to_vec()).ok().map(Self::Tag),
        }
    }
}

/// The kind of a [`VecOwner`], used to load one kind's vectors at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VecOwnerKind {
    /// [`VecOwner::Original`].
    Original,
    /// [`VecOwner::Refinement`].
    Refinement,
    /// [`VecOwner::Resource`].
    Resource,
    /// [`VecOwner::Tag`].
    Tag,
}

impl VecOwnerKind {
    /// Every kind.
    pub const ALL: [Self; 4] = [Self::Original, Self::Refinement, Self::Resource, Self::Tag];

    /// The `owner_kind` column value.
    fn tag(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Refinement => "refinement",
            Self::Resource => "resource",
            Self::Tag => "tag",
        }
    }
}

/// Embedding repository; obtained from [`Store::vectors`].
#[derive(Clone, Copy, Debug)]
pub struct Vectors<'a> {
    pub(crate) store: &'a Store,
}

impl Vectors<'_> {
    /// Stores (replaces) the vector of `owner` for (model, dims); `text_hash` identifies the embedded text.
    ///
    /// A vector whose length is not `dims` is refused (`StoreError::Internal`).
    pub async fn put(
        &self,
        owner: VecOwner,
        model: String,
        dims: u32,
        v: Vec<f32>,
        text_hash: u64,
    ) -> Result<(), StoreError> {
        if usize::try_from(dims).ok() != Some(v.len()) {
            return Err(StoreError::Internal(format!(
                "an embedding of {} values does not have the expected {dims} dimensions",
                v.len()
            )));
        }
        let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        let hash = i64::from_le_bytes(text_hash.to_le_bytes());
        self.store
            .write("vectors.put", move |tx| {
                tx.prepare_cached(
                    "INSERT INTO embeddings(owner_kind, owner_id, model, dims, vec, text_hash, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(owner_kind, owner_id, model, dims) DO UPDATE SET vec = excluded.vec,
                       text_hash = excluded.text_hash, created_at = excluded.created_at",
                )
                .and_then(|mut s| {
                    s.execute(params![owner.kind().tag(), owner.owner_id(), model, dims, bytes, hash, ts(now())])
                })
                .db()?;
                Ok(())
            })
            .await
    }

    /// Every vector of one owner kind for (model, dims).
    ///
    /// Vectors of trashed entries (their originals and refinements) are left out.
    pub async fn load_all(
        &self,
        kind: VecOwnerKind,
        model: String,
        dims: u32,
    ) -> Result<Vec<(VecOwner, Vec<f32>)>, StoreError> {
        self.store
            .read(move |conn| {
                let live = match kind {
                    VecOwnerKind::Original => {
                        "AND EXISTS (SELECT 1 FROM entries e WHERE e.id = substr(em.owner_id, 1, 16) AND e.deleted_at IS NULL)"
                    }
                    VecOwnerKind::Refinement => {
                        "AND EXISTS (SELECT 1 FROM refinements r JOIN entries e ON e.id = r.entry_id
                           WHERE r.id = em.owner_id AND e.deleted_at IS NULL)"
                    }
                    VecOwnerKind::Resource | VecOwnerKind::Tag => "",
                };
                let sql = format!(
                    "SELECT em.owner_id, em.vec FROM embeddings em
                     WHERE em.owner_kind = ?1 AND em.model = ?2 AND em.dims = ?3 {live}"
                );
                let mut stmt = conn.prepare_cached(&sql).db()?;
                let rows = stmt
                    .query_map(params![kind.tag(), model, dims], |r| {
                        Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
                    })
                    .db()?;
                let want = usize::try_from(dims).unwrap_or(usize::MAX).saturating_mul(4);
                let mut out = Vec::new();
                for row in rows {
                    let (owner, bytes) = row.db()?;
                    let Some(owner) = VecOwner::from_owner_id(kind, &owner) else {
                        tracing::warn!("skipping an embedding with a malformed owner id");
                        continue;
                    };
                    if bytes.len() != want {
                        tracing::warn!("skipping an embedding with the wrong length");
                        continue;
                    }
                    let v: Vec<f32> = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| f32::from_le_bytes(*c))
                        .collect();
                    out.push((owner, v));
                }
                Ok(out)
            })
            .await
    }

    /// Up to `limit` owners of `kind` that have no vector for (model, dims), with the text to embed (backfill).
    ///
    /// Originals: the current version of every live entry. Refinements: every refinement of a live entry that was not
    /// rejected. Resources: title and snippet. Tags: every tag in use on a live entry. `limit` 0 means 256.
    pub async fn missing(
        &self,
        kind: VecOwnerKind,
        model: String,
        dims: u32,
        limit: u32,
    ) -> Result<Vec<(VecOwner, String)>, StoreError> {
        let limit =
            usize::try_from(if limit == 0 { DEFAULT_MISSING } else { limit }).unwrap_or(usize::MAX);
        self.store
            .read(move |conn| {
                let have = existing_owners(conn, kind, &model, dims)?;
                let candidates = candidates(conn, kind)?;
                Ok(candidates
                    .into_iter()
                    .filter(|(o, _)| !have.contains(&o.owner_id()))
                    .take(limit)
                    .collect())
            })
            .await
    }
}

fn existing_owners(
    conn: &Connection,
    kind: VecOwnerKind,
    model: &str,
    dims: u32,
) -> Result<HashSet<Vec<u8>>, StoreError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT owner_id FROM embeddings WHERE owner_kind = ?1 AND model = ?2 AND dims = ?3",
        )
        .db()?;
    let rows = stmt
        .query_map(params![kind.tag(), model, dims], |r| r.get::<_, Vec<u8>>(0))
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}

fn candidates(
    conn: &Connection,
    kind: VecOwnerKind,
) -> Result<Vec<(VecOwner, String)>, StoreError> {
    let sql = match kind {
        VecOwnerKind::Original => {
            "SELECT e.id, e.current_version, o.text FROM entries e
             JOIN entry_originals o ON o.entry_id = e.id AND o.version = e.current_version
             WHERE e.deleted_at IS NULL ORDER BY e.seq"
        }
        VecOwnerKind::Refinement => {
            "SELECT r.id, 0, r.text FROM refinements r JOIN entries e ON e.id = r.entry_id
             WHERE e.deleted_at IS NULL AND r.status <> 'rejected' ORDER BY e.seq, r.created_at"
        }
        VecOwnerKind::Resource => {
            "SELECT r.id, 0, r.title || CASE WHEN r.snippet IS NULL OR r.snippet = '' THEN '' ELSE char(10) || r.snippet END
             FROM resources r ORDER BY r.first_seen, r.id"
        }
        VecOwnerKind::Tag => {
            "SELECT t.name, 0, t.name FROM tags t WHERE EXISTS (SELECT 1 FROM entry_tags et JOIN entries e
               ON e.id = et.entry_id WHERE et.tag_id = t.id AND e.deleted_at IS NULL) ORDER BY t.id"
        }
    };
    let mut stmt = conn.prepare_cached(sql).db()?;
    let rows = stmt
        .query_map([], |r| {
            let owner = match kind {
                VecOwnerKind::Tag => VecOwner::Tag(r.get(0)?),
                VecOwnerKind::Original => VecOwner::Original {
                    entry: crate::db::get_id(r, 0)?,
                    version: crate::db::get_u32(r, 1)?,
                },
                VecOwnerKind::Refinement => VecOwner::Refinement(crate::db::get_id(r, 0)?),
                VecOwnerKind::Resource => VecOwner::Resource(crate::db::get_id(r, 0)?),
            };
            Ok((owner, r.get::<_, String>(2)?))
        })
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}
