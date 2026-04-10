use crate::interner::{InternId, Interner};
use crate::path::RootRelativePath;

/// Identifies a source file within the import graph.
///
/// Wraps an [`InternId`] so that file paths are interned once and compared
/// cheaply by integer equality throughout the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FileId(pub InternId);

/// Identifies a named symbol (variable, function, class, etc.) within a file.
///
/// Like [`FileId`], this is an interned identifier enabling O(1) comparisons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SymbolId(pub InternId);

/// An interned module specifier string (e.g. `"./utils"` or `"react"`).
///
/// Preserved verbatim from the source; resolution to a concrete file path
/// happens in the resolver crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ModuleSpecifier(pub InternId);

impl FileId {
    /// Wraps a raw [`InternId`] as a [`FileId`].
    pub fn new(id: InternId) -> Self {
        Self(id)
    }

    /// Creates a [`FileId`] from a root-relative path, interning the path string.
    ///
    /// This is the canonical constructor for `FileId` — it makes the invariant
    /// explicit that file identifiers always use root-relative paths (no leading `/`).
    pub fn from_root_relative(path: &RootRelativePath, interner: &mut Interner) -> Self {
        let id = interner.intern(path.as_str());
        Self::debug_assert_relative(id, interner);
        Self(id)
    }

    /// Debug-only check that a resolved FileId string is root-relative.
    ///
    /// Call after interning to validate the contract. Zero-cost in release.
    /// FileIds must always use root-relative paths (no leading `/`, no drive letter)
    /// to ensure identity across the pipeline.
    #[inline]
    pub fn debug_assert_relative(id: InternId, interner: &Interner) {
        if cfg!(debug_assertions) {
            let s = interner.resolve(id);
            debug_assert!(
                !s.starts_with('/') && !s.contains(":\\"),
                "FileId interned with absolute path: '{s}'. Use root-relative paths."
            );
        }
    }

    /// Resolves this id back to the original file path string via the interner.
    pub fn resolve<'a>(&self, interner: &'a Interner) -> &'a str {
        interner.resolve(self.0)
    }
}

impl SymbolId {
    /// Wraps a raw [`InternId`] as a [`SymbolId`].
    pub fn new(id: InternId) -> Self {
        Self(id)
    }

    /// Resolves this id back to the original symbol name via the interner.
    pub fn resolve<'a>(&self, interner: &'a Interner) -> &'a str {
        interner.resolve(self.0)
    }
}

impl ModuleSpecifier {
    /// Wraps a raw [`InternId`] as a [`ModuleSpecifier`].
    pub fn new(id: InternId) -> Self {
        Self(id)
    }

    /// Resolves this id back to the original specifier string via the interner.
    pub fn resolve<'a>(&self, interner: &'a Interner) -> &'a str {
        interner.resolve(self.0)
    }
}
