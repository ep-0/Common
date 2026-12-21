//! The content hash.

use cb_docs::content_hash;

#[test]
fn content_hash_is_xxh3_of_the_bytes() {
    assert_eq!(content_hash(b""), xxhash_rust::xxh3::xxh3_64(b""));
    assert_ne!(content_hash(b"a\n"), content_hash(b"a\r\n"));
}
