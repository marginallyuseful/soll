//! EnrichmentReducer that attaches ContentHash from FactsMap to graph nodes.
//!
//! The content hash is already computed during fact extraction
//! ([`filescope_facts::types::ContentHash`]). This reducer simply reads the
//! pre-computed hash from the facts map — no re-hashing is performed.
//!
//! Note: The current FileNode does not have a content_hash field. This reducer
//! is a placeholder that validates the pipeline wiring. The actual hash
//! attachment will be added when FileNode is extended with a hash field.

use crate::reducer::traits::EnrichmentReducer;
use crate::reducer::types::ReducerContext;

/// EnrichmentReducer that attaches ContentHash from FactsMap to graph nodes.
///
/// Currently a no-op since FileNode does not yet have a content_hash field.
/// The hash is available in FactsMap for consumers that need it directly.
#[derive(Debug)]
pub struct ContentHashReducer;

impl ContentHashReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for ContentHashReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl EnrichmentReducer for ContentHashReducer {
    fn name(&self) -> &str {
        "ContentHash"
    }

    fn enrich(&self, _ctx: &mut ReducerContext<'_>) {
        // ContentHash is already available in FactsMap per file.
        // When FileNode gains a content_hash field, this reducer will
        // copy it from facts. For now, consumers access hashes via FactsMap directly.
    }
}
