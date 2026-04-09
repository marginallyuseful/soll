//! Convention-based PHP namespace resolver.
//!
//! Resolves fully-qualified PHP `use` statement specifiers (e.g.
//! `App\Models\User`) to source files by consulting a pre-built
//! [`PhpNamespaceIndex`]. Specifiers not present in the index are treated as
//! external — no error is emitted for unresolved imports.
//!
//! # Resolution algorithm
//!
//! 1. Look up `specifier` in the [`PhpNamespaceIndex`].
//! 2. Found → [`ResolvedModule::Source`] with the file's [`FileId`] and path.
//! 3. Not found → [`ResolvedModule::External`] with the specifier as-is.
//!
//! This "unresolved = external" policy matches the design decision that PHP
//! vendor packages (Composer dependencies) share the same namespace-qualified
//! syntax as workspace code, so an unknown specifier is assumed external rather
//! than an error.

use std::path::Path;

use filescope_core::error::Diagnostic;
use filescope_core::interner::Interner;
use filescope_core::vfs::Vfs;

use crate::php_index::PhpNamespaceIndex;
use crate::types::{Resolve, ResolvedModule};

/// Convention-based resolver for PHP namespace-qualified import specifiers.
///
/// Uses the [`PhpNamespaceIndex`] to resolve fully-qualified PHP use statements
/// to source files. Specifiers not found in the index are treated as external.
///
/// # Construction
///
/// ```ignore
/// let resolver = PhpResolver::new(&index);
/// ```
pub struct PhpResolver<'a> {
    /// The pre-built namespace index used for all lookups.
    ///
    /// Borrowed for the lifetime of the resolver so multiple resolvers can
    /// share a single index without cloning.
    index: &'a PhpNamespaceIndex,
}

impl<'a> PhpResolver<'a> {
    /// Creates a new `PhpResolver` backed by the given index.
    ///
    /// The index must outlive the resolver. Typically both are created together
    /// at the start of a resolution pass and discarded afterwards.
    pub fn new(index: &'a PhpNamespaceIndex) -> Self {
        Self { index }
    }
}

impl<'a> Resolve for PhpResolver<'a> {
    /// Resolves a PHP namespace-qualified specifier to a [`ResolvedModule`].
    ///
    /// See the [module-level documentation](self) for the full resolution
    /// algorithm. The `from_file` and `vfs` parameters are accepted for trait
    /// compatibility but are not consulted — all resolution is index-driven.
    ///
    /// This method never returns `Err`: unknown specifiers yield
    /// [`ResolvedModule::External`] rather than a diagnostic.
    fn resolve(
        &self,
        specifier: &str,
        _from_file: &Path,
        _interner: &mut Interner,
        _vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        match self.index.resolve_with_path(specifier) {
            Some((file_id, path)) => Ok(ResolvedModule::Source { file_id, path }),
            None => Ok(ResolvedModule::External {
                package_name: specifier.to_string(),
            }),
        }
    }
}
