//! The "Use my book" context source.

use cb_types::Seed;
use futures::future::BoxFuture;

/// Supplies the "Use my book" block (up to 3 related entries + kept resource titles, labelled as data). Implemented by cb-core.
///
/// The returned text is the body of the §8.9 `<book>` block, without the tags (`cb_prompts::dialogue::system_message`
/// and `GuideParts::book_change` add them): at most 600 tokens, every line taken from the store, nothing fabricated.
/// `None` when there is nothing relevant (or no embedder).
pub trait BookContext: Send + Sync {
    fn context_block(&self, seed: &Seed) -> BoxFuture<'static, Option<String>>;
}
