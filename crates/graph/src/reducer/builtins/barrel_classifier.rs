//! EnrichmentReducer that classifies barrel files and emits diagnostics for
//! wildcard re-exports.
//!
//! A *barrel file* is a file whose exports are exclusively re-exports — it
//! introduces no locally-declared symbols. Such files exist to aggregate
//! exports from multiple implementation files into a single public surface
//! (e.g. `src/index.ts` that does `export { Foo } from './foo'`).
//!
//! When a barrel file contains `export * from '...'` (a wildcard re-export),
//! symbol-level affected-set analysis cannot determine which symbols are
//! actually re-exported without following the chain at analysis time. The
//! `BarrelClassifierReducer` emits a [`ErrorCode::StarExportInBarrel`]
//! diagnostic for each such statement so consumers can ask authors to replace
//! them with explicit named re-exports.

use filescope_core::{Diagnostic, ErrorCode};
use filescope_parser::types::ExportKind;

use crate::reducer::traits::EnrichmentReducer;
use crate::reducer::types::ReducerContext;

/// EnrichmentReducer that detects barrel files, sets `is_barrel` on their
/// graph nodes, and emits `StarExportInBarrel` diagnostics for any
/// `export * from '...'` found in them.
///
/// A file is considered a barrel if every export record is a re-export kind
/// (`ReExportNamed`, `ReExportWildcard`, or `ReExportNamespace`) — that is,
/// the file declares no local symbols via `export const …` or `export default`.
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

    /// Scan all file facts, identify barrel files, set `is_barrel` on their
    /// graph nodes, and emit a `StarExportInBarrel` diagnostic for each
    /// wildcard re-export found in them.
    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        // Collect barrel info in one borrow of `ctx.facts` so we can later
        // borrow `ctx.graph` and `ctx.diagnostics` mutably without conflict.
        //
        // For each barrel file we store:
        //   - the file_id (to set is_barrel on the node)
        //   - the root-relative path string (for the diagnostic `file` field)
        //   - a vec of specifier strings for every `export * from` in the file
        let barrel_info: Vec<(filescope_core::FileId, String, Vec<String>)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let exports = &fact.parsed.exports;

                // A file with no exports is not a barrel — skip it.
                if exports.is_empty() {
                    return None;
                }

                // A barrel file has only re-export kinds; any local declaration
                // (Named or Default) disqualifies it.
                let is_barrel = exports.iter().all(|exp| {
                    matches!(
                        exp.kind,
                        ExportKind::ReExportNamed { .. }
                            | ExportKind::ReExportWildcard { .. }
                            | ExportKind::ReExportNamespace { .. }
                    )
                });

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

                Some((fact.file_id, fact.path.as_str().to_owned(), star_specifiers))
            })
            .collect();

        // Set is_barrel on graph nodes and emit diagnostics.
        for (file_id, file_path, star_specifiers) in barrel_info {
            if let Some(node) = ctx.graph.node_mut(file_id) {
                node.is_barrel = true;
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
