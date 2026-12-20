//! EnrichmentReducer that classifies barrel files and emits diagnostics for
//! wildcard re-exports.
//!
//! A *barrel file* is a file that contains at least one re-export. Such files
//! aggregate exports from other modules into a public surface
//! (e.g. `src/index.ts` that does `export { Foo } from './foo'`). Files that
//! mix local declarations with re-exports are also considered barrels.
//!
//! When a barrel file contains `export * from '...'` (a wildcard re-export),
//! symbol-level affected-set analysis cannot determine which symbols are
//! actually re-exported without following the chain at analysis time. The
//! `BarrelClassifierReducer` emits a [`ErrorCode::StarExportInBarrel`]
//! diagnostic for each such statement so consumers can ask authors to replace
//! them with explicit named re-exports.

use serde::{Deserialize, Serialize};
use soll_core::{AnnotationKey, Diagnostic, ErrorCode, TypeTag};
use soll_parser::types::{ExportKind, ExportRecord};

use crate::reducer::traits::EnrichmentReducer;
use crate::reducer::types::ReducerContext;

/// Typed annotation key under which [`BarrelInfo`] is stored on node annotations.
///
/// Replaces the former `&str` constant `"barrel"`. The [`TypeTag::BarrelInfo`]
/// discriminant enables runtime type checking on deserialization, preventing
/// accidental cross-type reads.
pub const BARREL: AnnotationKey<BarrelInfo> = AnnotationKey::new("barrel", TypeTag::BarrelInfo);

/// Barrel classification metadata stored as a node annotation.
///
/// Attached to `FileNode.annotations` under [`BARREL`] by the
/// [`BarrelClassifierReducer`]. Consumers check for the presence of this
/// annotation to determine whether a file is a barrel, replacing the
/// former `FileNode.is_barrel` boolean field.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BarrelInfo {
    /// Whether this barrel file contains at least one `export * from '...'`.
    ///
    /// When `true`, symbol-level affected-set analysis cannot precisely
    /// determine which symbols are re-exported through this barrel.
    pub has_star_export: bool,
}

impl soll_core::annotations::OrderedPayload for BarrelInfo {}

fn is_reexport(kind: &ExportKind) -> bool {
    matches!(
        kind,
        ExportKind::ReExportNamed { .. }
            | ExportKind::ReExportWildcard { .. }
            | ExportKind::ReExportNamespace { .. }
    )
}

/// Returns `true` when a file has both local exports and re-exports.
///
/// The affected-set filter tracks names only through re-exports. A local export
/// depends on the whole file body, so the pipeline records no names on the
/// import edges of such a file.
pub(crate) fn mixes_local_exports_and_reexports(exports: &[ExportRecord]) -> bool {
    exports.iter().any(|exp| is_reexport(&exp.kind))
        && exports
            .iter()
            .any(|exp| matches!(exp.kind, ExportKind::Named | ExportKind::Default))
}

/// EnrichmentReducer that detects barrel files, writes a [`BarrelInfo`]
/// annotation on their graph nodes, and emits `StarExportInBarrel`
/// diagnostics for any `export * from '...'` found in them.
///
/// A file is considered a barrel if it contains at least one re-export
/// (`ReExportNamed`, `ReExportWildcard`, or `ReExportNamespace`). Files that
/// mix local declarations with re-exports are also classified as barrels.
#[derive(Debug)]
pub struct BarrelClassifierReducer;

impl BarrelClassifierReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for BarrelClassifierReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl EnrichmentReducer for BarrelClassifierReducer {
    fn name(&self) -> &str {
        "BarrelClassifier"
    }

    /// Scan all file facts, identify barrel files, write a [`BarrelInfo`]
    /// annotation on their graph nodes, and emit a `StarExportInBarrel`
    /// diagnostic for each wildcard re-export found in them.
    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        // Collect barrel info in one borrow of `ctx.facts` so we can later
        // borrow `ctx.graph` and `ctx.diagnostics` mutably without conflict.
        //
        // For each barrel file we store:
        //   - the file_id (to write the barrel annotation on the node)
        //   - the root-relative path string (for the diagnostic `file` field)
        //   - whether there are star exports (for BarrelInfo)
        //   - a vec of specifier strings for every `export * from` in the file
        let barrel_info: Vec<(soll_core::FileId, String, bool, Vec<String>)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let exports = &fact.parsed.exports;

                // A file with no exports is not a barrel — skip it.
                if exports.is_empty() {
                    return None;
                }

                // A barrel file has at least one re-export.
                let is_barrel = exports.iter().any(|exp| is_reexport(&exp.kind));

                if !is_barrel {
                    return None;
                }

                // Collect specifier strings for every wildcard re-export.
                let star_specifiers: Vec<String> = exports
                    .iter()
                    .filter_map(|exp| match &exp.kind {
                        ExportKind::ReExportWildcard { source } => {
                            Some(source.resolve(ctx.interner).to_owned())
                        }
                        _ => None,
                    })
                    .collect();

                let has_star_export = !star_specifiers.is_empty();
                Some((
                    fact.file_id,
                    fact.path.as_str().to_owned(),
                    has_star_export,
                    star_specifiers,
                ))
            })
            .collect();

        // Write barrel annotations on graph nodes and emit diagnostics.
        for (file_id, file_path, has_star_export, star_specifiers) in barrel_info {
            if let Some(node) = ctx.graph.node_mut(file_id) {
                node.annotations
                    .set(&BARREL, &BarrelInfo { has_star_export });
            }

            for specifier in star_specifiers {
                ctx.diagnostics.push(
                    Diagnostic::new(
                        ErrorCode::StarExportInBarrel,
                        format!(
                            "star export in barrel file prevents symbol-level affected analysis: \
                             export * from '{specifier}'"
                        ),
                    )
                    .with_file(&file_path)
                    .with_help("replace with named re-exports: export { Foo, Bar } from '...'"),
                );
            }
        }
    }
}
