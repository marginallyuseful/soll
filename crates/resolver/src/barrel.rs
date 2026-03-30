//! Barrel re-export resolution.
//!
//! Follows `export *` chains through parsed files to discover the
//! original source file of a re-exported symbol. Used post-parse
//! when the full set of [`ParsedFile`]s is available.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use filescope_core::error::DiagnosticBag;
use filescope_core::ids::FileId;
use filescope_core::interner::Interner;
use filescope_core::vfs::Vfs;
use filescope_parser::types::{ExportKind, ParsedFile};

use crate::types::Resolve;
use crate::typescript::TypeScriptResolver;

/// Follows `export *` re-export chains to find original source files.
///
/// Given a map of all parsed files and a resolver, the barrel resolver
/// can trace wildcard re-exports back to the files that actually define
/// the exported symbols. This is critical for monorepos that use barrel
/// files like `libs/*/src/index.ts` with `export * from './impl'`.
pub struct BarrelResolver<'a> {
    parsed_files: &'a HashMap<FileId, ParsedFile>,
    resolver: &'a TypeScriptResolver,
    interner: &'a mut Interner,
    vfs: &'a dyn Vfs,
}

impl<'a> BarrelResolver<'a> {
    /// Creates a new barrel resolver.
    ///
    /// The `vfs` parameter is passed through to the underlying resolver
    /// for filesystem access during re-export chain resolution.
    pub fn new(
        parsed_files: &'a HashMap<FileId, ParsedFile>,
        resolver: &'a TypeScriptResolver,
        interner: &'a mut Interner,
        vfs: &'a dyn Vfs,
    ) -> Self {
        Self {
            parsed_files,
            resolver,
            interner,
            vfs,
        }
    }

    /// Given a file that contains `export *` re-exports, follows the chain
    /// and returns all original source [`FileId`]s that contribute exports.
    ///
    /// Uses a visited set to protect against cycles in re-export chains.
    pub fn resolve_barrel(
        &mut self,
        file_id: FileId,
        diagnostics: &mut DiagnosticBag,
    ) -> Vec<FileId> {
        let mut sources = Vec::new();
        let mut visited = HashSet::new();
        self.follow_reexports(file_id, &mut sources, &mut visited, diagnostics);
        sources
    }

    /// Resolves where a specific named symbol is originally defined,
    /// following re-export chains.
    ///
    /// Returns the [`FileId`] of the file that has a named export matching
    /// `symbol_name`, or `None` if the symbol can't be found.
    pub fn resolve_symbol_origin(
        &mut self,
        symbol_name: &str,
        file_id: FileId,
        diagnostics: &mut DiagnosticBag,
    ) -> Option<FileId> {
        let mut visited = HashSet::new();
        self.find_symbol_origin(symbol_name, file_id, &mut visited, diagnostics)
    }

    /// Recursively follows `export *` chains, collecting source file IDs.
    fn follow_reexports(
        &mut self,
        file_id: FileId,
        sources: &mut Vec<FileId>,
        visited: &mut HashSet<FileId>,
        diagnostics: &mut DiagnosticBag,
    ) {
        if !visited.insert(file_id) {
            return; // Cycle detected.
        }

        let Some(parsed) = self.parsed_files.get(&file_id) else {
            return;
        };

        // Collect wildcard re-export specifiers.
        let reexport_specifiers: Vec<_> = parsed
            .exports
            .iter()
            .filter_map(|export| match &export.kind {
                ExportKind::ReExportWildcard { source } => Some(*source),
                _ => None,
            })
            .collect();

        let from_path_str = file_id.resolve(self.interner).to_string();
        let from_path = std::path::Path::new(&from_path_str);

        for spec in reexport_specifiers {
            let specifier_str = spec.resolve(self.interner).to_string();
            match self
                .resolver
                .resolve(&specifier_str, from_path, self.interner, self.vfs)
            {
                Ok(crate::types::ResolvedModule::Source {
                    file_id: target, ..
                }) => {
                    sources.push(target);
                    // Recursively follow the target's re-exports.
                    self.follow_reexports(target, sources, visited, diagnostics);
                }
                Ok(crate::types::ResolvedModule::External { .. }) => {
                    // External packages can't be followed.
                }
                Err(diag) => {
                    diagnostics.push(diag);
                }
            }
        }
    }

    /// Recursively searches for a named symbol through re-export chains.
    fn find_symbol_origin(
        &mut self,
        symbol_name: &str,
        file_id: FileId,
        visited: &mut HashSet<FileId>,
        diagnostics: &mut DiagnosticBag,
    ) -> Option<FileId> {
        if !visited.insert(file_id) {
            return None; // Cycle detected.
        }

        let parsed = self.parsed_files.get(&file_id)?;

        // Check if this file directly exports the symbol.
        for export in &parsed.exports {
            match &export.kind {
                ExportKind::Named | ExportKind::Default => {
                    for name in &export.names {
                        if name.exported.resolve(self.interner) == symbol_name {
                            return Some(file_id);
                        }
                    }
                }
                _ => {}
            }
        }

        // Follow wildcard re-exports to find the symbol.
        let reexport_specifiers: Vec<_> = parsed
            .exports
            .iter()
            .filter_map(|export| match &export.kind {
                ExportKind::ReExportWildcard { source } => Some(*source),
                _ => None,
            })
            .collect();

        let from_path_str = file_id.resolve(self.interner).to_string();
        let from_path = Path::new(&from_path_str);

        for spec in reexport_specifiers {
            let specifier_str = spec.resolve(self.interner).to_string();
            match self
                .resolver
                .resolve(&specifier_str, from_path, self.interner, self.vfs)
            {
                Ok(crate::types::ResolvedModule::Source {
                    file_id: target, ..
                }) => {
                    if let Some(origin) =
                        self.find_symbol_origin(symbol_name, target, visited, diagnostics)
                    {
                        return Some(origin);
                    }
                }
                Ok(crate::types::ResolvedModule::External { .. }) => {}
                Err(diag) => {
                    diagnostics.push(diag);
                }
            }
        }

        None
    }
}
