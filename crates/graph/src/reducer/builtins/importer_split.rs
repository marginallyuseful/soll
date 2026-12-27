use std::path::Path;
use std::rc::Rc;

use soll_core::FileId;

use crate::reducer::builtins::resolve_utils::is_script_file;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImporterKind {
    Script,
    Other,
}

/// Runs a shared specifier reducer for one kind of importer.
///
/// [`ForImporters::split`] makes two views of one reducer. The first view
/// resolves the imports of script files and skips all other importers. The
/// second view does the reverse. Each view reports the name and the cache
/// scope of the reducer. The second view asks for a cache key for each
/// importing file, so a script importer and another importer in one
/// directory do not share a cached result.
#[derive(Debug)]
pub struct ForImporters {
    kind: ImporterKind,
    inner: Rc<dyn SpecifierReducer>,
}

impl ForImporters {
    /// Splits `reducer` into the view for script files and the view for other files.
    pub fn split(reducer: Box<dyn SpecifierReducer>) -> (Self, Self) {
        let inner: Rc<dyn SpecifierReducer> = Rc::from(reducer);
        (
            Self {
                kind: ImporterKind::Script,
                inner: Rc::clone(&inner),
            },
            Self {
                kind: ImporterKind::Other,
                inner,
            },
        )
    }
}

impl SpecifierReducer for ForImporters {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn cache_scope(&self) -> CacheScope {
        self.inner.cache_scope()
    }

    fn resolves_per_importing_file(&self, from_file: &Path) -> bool {
        match self.kind {
            ImporterKind::Script => self.inner.resolves_per_importing_file(from_file),
            ImporterKind::Other => {
                !is_script_file(from_file) || self.inner.resolves_per_importing_file(from_file)
            }
        }
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let kind = if is_script_file(from_file) {
            ImporterKind::Script
        } else {
            ImporterKind::Other
        };
        if kind != self.kind {
            return SpecifierResolution::Skip;
        }
        self.inner.resolve_specifier(specifier, from_file, ctx)
    }

    fn adds_edges_beside_any_resolution(&self) -> bool {
        self.inner.adds_edges_beside_any_resolution()
    }

    fn added_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        let kind = if is_script_file(from_file) {
            ImporterKind::Script
        } else {
            ImporterKind::Other
        };
        if kind != self.kind {
            return Vec::new();
        }
        self.inner.added_resolutions(specifier, from_file, ctx)
    }

    fn extra_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        let kind = if is_script_file(from_file) {
            ImporterKind::Script
        } else {
            ImporterKind::Other
        };
        if kind != self.kind {
            return Vec::new();
        }
        self.inner.extra_resolutions(specifier, from_file, ctx)
    }
}
