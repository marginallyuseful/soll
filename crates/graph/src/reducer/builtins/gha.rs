//! SpecifierReducer for GitHub Actions action file resolution.
//!
//! Resolves root-relative `.github/` specifiers produced by the GHA parser:
//!
//! - **Composite action paths** (e.g., `.github/actions/mise/action.yml`):
//!   produced by step-level `uses:` references to local composite actions.
//! - **Reusable workflow paths** (e.g., `.github/workflows/build.yml`):
//!   produced by job-level `uses:` references to local reusable workflows.
//! - **JS action entry points** (e.g., `.github/actions/soll/dist/index.js`):
//!   produced by `runs.main` in JS action definitions.
//!
//! These specifiers are root-relative paths without a `./` prefix. The reducer
//! only activates for specifiers starting with `.github/` to avoid interfering
//! with other language resolvers.

use std::path::Path;

use soll_core::FileId;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves GitHub Actions specifiers to graph nodes.
///
/// Handles root-relative `.github/` paths by checking whether a graph node
/// with that path exists. Only processes specifiers starting with `.github/`
/// to avoid false positives with other language resolvers.
#[derive(Debug)]
pub struct GhaReducer;

impl SpecifierReducer for GhaReducer {
    fn name(&self) -> &str {
        "Gha"
    }

    /// Returns [`CacheScope::FileLocal`] because resolution depends only on
    /// the specifier string and the graph's node set.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::FileLocal
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if !specifier.starts_with(".github/") && !is_actions_yaml(from_file) {
            return SpecifierResolution::Skip;
        }

        // Intern the specifier and check if a node with that FileId exists.
        // This covers real file paths (action.yml, workflow.yml, dist/index.js)
        // that were added to the graph by BaseGraphBuilder.
        let file_id = FileId::new(ctx.interner.intern(&specifier.replace("/./", "/")));
        if ctx.graph.node(file_id).is_some() {
            return SpecifierResolution::Resolved { file_id };
        }

        if is_run_script_specifier(specifier, from_file) {
            return SpecifierResolution::Unresolved;
        }

        // Fall through to let other reducers try (e.g., the file might be
        // discovered but not yet in the graph as a node).
        SpecifierResolution::Skip
    }
}

pub(crate) fn is_bare_run_specifier(specifier: &str) -> bool {
    specifier.contains("/./")
}

pub(crate) fn is_run_script_specifier(specifier: &str, from_file: &Path) -> bool {
    is_actions_yaml(from_file)
        && !specifier.starts_with(".github/")
        && !specifier.ends_with("/action.yml")
}

fn is_actions_yaml(file: &Path) -> bool {
    file.starts_with(".github")
        && file
            .extension()
            .is_some_and(|extension| extension == "yml" || extension == "yaml")
}
