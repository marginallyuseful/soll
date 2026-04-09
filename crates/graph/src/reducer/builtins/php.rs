//! SpecifierReducer for PHP import resolution.
//!
//! PHP `use` statements carry fully-qualified namespace names
//! (e.g. `App\Models\User`) rather than relative filesystem paths.
//! This reducer intercepts specifiers from `.php` source files and maps them
//! to concrete source files using [`PhpResolver`] backed by a
//! [`PhpNamespaceIndex`] built from the current facts.
//!
//! The reducer is language-scoped: it only handles imports originating from
//! `.php` files, returning [`SpecifierResolution::Skip`] for all other files.
//!
//! The [`PhpNamespaceIndex`] is built once (on first PHP specifier) and cached
//! for the lifetime of the pipeline run via [`OnceLock`], avoiding O(n*m)
//! rebuild cost when resolving many specifiers against a large fact set.

use std::sync::OnceLock;

use filescope_facts::types::FactsMap;
use filescope_resolver::php::PhpResolver;
use filescope_resolver::php_index::PhpNamespaceIndex;
use filescope_resolver::types::Resolve;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// SpecifierReducer that resolves PHP namespace-qualified import specifiers.
///
/// Handles specifiers originating from `.php` source files by building a
/// [`PhpNamespaceIndex`] from the current fact set and delegating to
/// [`PhpResolver`]. Passes non-PHP files through to the next reducer via
/// [`SpecifierResolution::Skip`].
///
/// The namespace index is built lazily on the first PHP specifier and cached
/// for the entire pipeline run. This amortises the O(n) index build over all
/// specifier resolutions instead of paying it per-specifier.
///
/// Unknown specifiers (vendor/composer packages) are treated as
/// [`SpecifierResolution::External`] rather than errors, because PHP
/// vendor packages share the same namespace syntax as workspace code.
#[derive(Debug)]
pub struct PhpReducer {
    /// Lazily-built namespace index, populated on first PHP specifier.
    ///
    /// `OnceLock` is used because `SpecifierReducer::resolve_specifier`
    /// takes `&self` (not `&mut self`). The lock ensures the index is built
    /// exactly once even under concurrent access.
    index: OnceLock<PhpNamespaceIndex>,
}

impl PhpReducer {
    /// Create a new instance with an empty (not yet built) index cache.
    pub fn new() -> Self {
        Self {
            index: OnceLock::new(),
        }
    }
}

impl Default for PhpReducer {
    /// Creates a default instance, equivalent to [`PhpReducer::new`].
    fn default() -> Self {
        Self::new()
    }
}

/// Builds a [`PhpNamespaceIndex`] from the given facts.
///
/// Extracted as a free function so it can be passed to [`OnceLock::get_or_init`]
/// without capturing `self`.
fn build_index(facts: &FactsMap) -> PhpNamespaceIndex {
    PhpNamespaceIndex::build(facts)
}

impl SpecifierReducer for PhpReducer {
    fn name(&self) -> &str {
        "Php"
    }

    /// Resolve a PHP namespace-qualified specifier to a workspace file or external package.
    ///
    /// Only processes imports originating from `.php` files; all other files
    /// receive [`SpecifierResolution::Skip`] so the next reducer in the pipeline
    /// has a chance to handle them.
    ///
    /// Resolution steps:
    /// 1. Check that `from_file` has extension `php`; return `Skip` otherwise.
    /// 2. Get or build the [`PhpNamespaceIndex`] (cached after first call).
    /// 3. Delegate to [`PhpResolver`] which returns `Source` (found in index)
    ///    or `External` (unknown — assumed vendor package).
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // 1. Only handle imports originating from PHP source files.
        let is_php = from_file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e == "php");
        if !is_php {
            return SpecifierResolution::Skip;
        }

        // 2. Build or retrieve the cached namespace index.
        let index = self.index.get_or_init(|| build_index(ctx.facts));
        let resolver = PhpResolver::new(index);

        // 3. Delegate resolution and map result to SpecifierResolution.
        match resolver.resolve(specifier, from_file, ctx.interner, ctx.vfs) {
            Ok(filescope_resolver::types::ResolvedModule::Source { file_id, .. }) => {
                SpecifierResolution::Resolved { file_id }
            }
            Ok(filescope_resolver::types::ResolvedModule::External { package_name }) => {
                SpecifierResolution::External { package_name }
            }
            // PhpResolver never returns Err — unknown specifiers yield External.
            // Map to Unresolved defensively in case the contract changes.
            Err(_) => SpecifierResolution::Unresolved,
        }
    }
}
