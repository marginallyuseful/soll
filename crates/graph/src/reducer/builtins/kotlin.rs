//! SpecifierReducer for Kotlin import resolution.
//!
//! Kotlin imports use fully-qualified package names (`com.example.Foo`) rather
//! than relative filesystem paths. This reducer intercepts specifiers from `.kt`
//! source files and maps them to concrete source files using [`KotlinResolver`].
//!
//! The reducer is language-scoped: it only handles imports originating from
//! `.kt` files, returning [`SpecifierResolution::Skip`] for all other files.

use filescope_core::path::{normalize_path, RootRelativePath};
use filescope_core::FileId;
use filescope_resolver::kotlin::KotlinResolver;
use filescope_resolver::types::Resolve;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// SpecifierReducer that resolves Kotlin package-qualified import specifiers.
///
/// Handles specifiers originating from `.kt` source files by converting
/// dot-separated package names to filesystem paths. Passes non-Kotlin files
/// through to the next reducer via [`SpecifierResolution::Skip`].
#[derive(Debug)]
pub struct KotlinReducer;

impl KotlinReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for KotlinReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for KotlinReducer {
    fn name(&self) -> &str {
        "Kotlin"
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &std::path::Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Only handle imports originating from Kotlin source files.
        let is_kotlin = from_file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e == "kt");
        if !is_kotlin {
            return SpecifierResolution::Skip;
        }

        // Build absolute source roots from workspace topology. The KotlinResolver
        // probes via vfs.is_file(), which needs absolute paths when using MemoryFs.
        let mut source_roots = Vec::new();
        let mut workspace_packages = Vec::new();

        if ctx.topology.is_empty() {
            // Single-project: source roots relative to root.
            source_roots.push(ctx.root.join("src/main/kotlin"));
            source_roots.push(ctx.root.join("src/test/kotlin"));
        } else {
            for pkg in ctx.topology.packages() {
                let pkg_path = ctx.root.join(pkg.path.as_path());
                source_roots.push(pkg_path.join("src/main/kotlin"));
                source_roots.push(pkg_path.join("src/test/kotlin"));
                // Extract workspace package prefix from package name (groupId:artifactId → groupId)
                if let Some(group) = pkg.name.split(':').next() {
                    workspace_packages.push(group.to_string());
                }
            }
        }

        let resolver = KotlinResolver::new(source_roots, workspace_packages);
        match resolver.resolve(specifier, from_file, ctx.interner, ctx.vfs) {
            Ok(filescope_resolver::types::ResolvedModule::Source { path, .. }) => {
                // The resolver returns absolute paths (since source roots are absolute).
                // Convert to root-relative for the graph.
                let normalized = normalize_path(&path);
                match RootRelativePath::from_absolute(&normalized, ctx.root) {
                    Some(rel) => {
                        let file_id = FileId::from_root_relative(&rel, ctx.interner);
                        SpecifierResolution::Resolved { file_id }
                    }
                    None => SpecifierResolution::Unresolved,
                }
            }
            Ok(filescope_resolver::types::ResolvedModule::External { package_name }) => {
                SpecifierResolution::External { package_name }
            }
            Err(_) => SpecifierResolution::Unresolved,
        }
    }
}
