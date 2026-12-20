//! Edge annotation tracking which symbols flow through an import/export edge.
//!
//! [`SymbolFlow`] replaces the direct `Vec<SymbolId>` field on `FileEdge` with
//! a richer type that distinguishes named imports, wildcard imports (`import *`),
//! and file-level (side-effect) imports. It is stored as an edge annotation
//! under the [`SYMBOL_FLOW`] key.
//!
//! The affected-set BFS uses [`SymbolFlow::overlaps`] to determine whether a
//! propagated set of changed symbols intersects with the symbols imported by
//! a particular edge, enabling symbol-level filtering through barrel files.

use serde::{Deserialize, Serialize};

use crate::annotations::{AnnotationKey, TypeTag};
use crate::ids::SymbolId;

/// Typed annotation key under which [`SymbolFlow`] is stored on edge annotations.
pub const SYMBOL_FLOW: AnnotationKey<SymbolFlow> =
    AnnotationKey::new("symbols", TypeTag::SymbolFlow);

/// Describes which symbols flow through an import/export edge.
///
/// Three variants are distinguished:
///
/// - **Named** (`is_wildcard = false`, non-empty `names`): only these specific
///   symbols are imported. The affected-set BFS can intersect these with the
///   set of changed symbols for precise filtering.
///
/// - **Wildcard** (`is_wildcard = true`): represents `import * as ns from '...'`
///   or `export * from '...'`. All symbols from the source module flow through
///   this edge, so propagation is unconditional.
///
/// - **File-level** (`is_wildcard = false`, empty `names`): represents a
///   side-effect import (`import './polyfill'`) or a non-TS file import.
///   No symbols are tracked; the edge exists purely for the dependency
///   relationship.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolFlow {
    /// The specific symbol names that flow through this edge.
    /// Empty for wildcard and file-level edges.
    pub names: Vec<SymbolId>,
    /// Whether this edge represents a wildcard import/export (`import *` or `export *`).
    pub is_wildcard: bool,
}

impl crate::annotations::OrderedPayload for SymbolFlow {}

impl SymbolFlow {
    /// Creates a named symbol flow for specific imported/exported symbols.
    ///
    /// Use this for `import { A, B } from '...'` or `export { A, B } from '...'`.
    pub fn named(names: Vec<SymbolId>) -> Self {
        Self {
            names,
            is_wildcard: false,
        }
    }

    /// Creates a wildcard symbol flow.
    ///
    /// Use this for `import * as ns from '...'` or `export * from '...'`.
    /// All symbols from the source module flow through unconditionally.
    pub fn wildcard() -> Self {
        Self {
            names: Vec::new(),
            is_wildcard: true,
        }
    }

    /// Creates a file-level symbol flow (no symbols, not wildcard).
    ///
    /// Use this for side-effect imports like `import './polyfill'` where no
    /// symbols are imported but the dependency edge is still meaningful.
    pub fn file_level() -> Self {
        Self {
            names: Vec::new(),
            is_wildcard: false,
        }
    }

    /// Returns `true` if this is a file-level edge with no symbol tracking.
    ///
    /// File-level edges have neither named symbols nor wildcard semantics.
    pub fn is_file_level(&self) -> bool {
        !self.is_wildcard && self.names.is_empty()
    }

    /// Returns `true` if any symbol in `other` also appears in `self`.
    ///
    /// Used by the affected-set BFS to determine whether a propagated set of
    /// changed symbols intersects with the symbols on an importer's edge.
    ///
    /// - If either side is wildcard, the result is always `true` (wildcard
    ///   overlaps with everything).
    /// - If either side is file-level (empty names, not wildcard), the result
    ///   is `false` (no symbols to intersect with).
    /// - Otherwise, checks whether the named sets share at least one symbol.
    pub fn overlaps(&self, other: &SymbolFlow) -> bool {
        // Wildcard overlaps with everything.
        if self.is_wildcard || other.is_wildcard {
            return true;
        }
        // File-level has no symbols — never overlaps.
        if self.names.is_empty() || other.names.is_empty() {
            return false;
        }
        // Named intersection: O(n*m) but symbol lists are typically small (<10).
        self.names.iter().any(|s| other.names.contains(s))
    }
}
