//! The hash that tells one content from another.

/// The xxh3-64 hash of `bytes`: equal contents have the same one.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(bytes)
}
