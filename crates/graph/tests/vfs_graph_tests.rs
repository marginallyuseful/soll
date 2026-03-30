/// Tests for graph crate VFS integration.
///
/// Covers:
/// - VFS-006: GraphBuilder::build accepts &dyn Vfs (reads source files via VFS)
/// - VFS-006: ContentHash::from_file and hash_graph_files accept &dyn Vfs
///
/// These tests use MemoryFs exclusively — no tempdir, no real filesystem.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use filescope_core::vfs::{MemoryFs, Vfs};
use filescope_core::Interner;
use filescope_graph::build::GraphBuilder;
use filescope_graph::hash::hash_graph_files;
use filescope_graph::types::ContentHash;
use filescope_resolver::types::{Resolve, ResolvedModule};

/// A fake resolver that returns pre-configured resolutions.
struct FakeResolver {
    source_paths: HashMap<String, String>,
    externals: HashSet<String>,
}

impl FakeResolver {
    fn new() -> Self {
        Self {
            source_paths: HashMap::new(),
            externals: HashSet::new(),
        }
    }

    fn add_source(&mut self, specifier: &str, path: &str) {
        self.source_paths
            .insert(specifier.to_string(), path.to_string());
    }

    fn add_external(&mut self, specifier: &str) {
        self.externals.insert(specifier.to_string());
    }
}

impl Resolve for FakeResolver {
    fn resolve(
        &self,
        specifier: &str,
        _from_file: &Path,
        interner: &mut Interner,
        _vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, filescope_core::Diagnostic> {
        if let Some(path) = self.source_paths.get(specifier) {
            let file_id = filescope_core::FileId::new(interner.intern(path.as_str()));
            return Ok(ResolvedModule::Source {
                file_id,
                path: PathBuf::from(path),
            });
        }
        if self.externals.contains(specifier) {
            return Ok(ResolvedModule::External {
                package_name: specifier.to_string(),
            });
        }
        Err(filescope_core::Diagnostic::new(
            filescope_core::ErrorCode::UnresolvedImport,
            format!("cannot resolve '{}'", specifier),
        ))
    }
}

// ============================================================
// VFS-006: GraphBuilder::build with MemoryFs
// ============================================================

#[test]
fn vfs_graph_build_single_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/index.ts", "export const x = 1;");

    let resolver = FakeResolver::new();
    let files = vec![PathBuf::from("src/index.ts")];
    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    assert_eq!(result.graph.node_count(), 1);
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn vfs_graph_build_two_files_with_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("utils.ts", "export function format() {}");
    fs.add_file("app.ts", "import { format } from './utils';");

    let mut resolver = FakeResolver::new();
    resolver.add_source("./utils", "utils.ts");

    let files = vec![PathBuf::from("app.ts"), PathBuf::from("utils.ts")];
    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    assert_eq!(result.graph.node_count(), 2);
    assert_eq!(result.graph.edge_count(), 1);
}

#[test]
fn vfs_graph_build_missing_file_produces_diagnostic() {
    let fs = MemoryFs::new();
    // File not in VFS — should produce an IoError diagnostic.

    let resolver = FakeResolver::new();
    let files = vec![PathBuf::from("missing.ts")];
    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    assert!(result.diagnostics.has_errors());
    assert_eq!(result.graph.node_count(), 0);
}

#[test]
fn vfs_graph_build_external_import_no_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("index.ts", "import { z } from 'zod';");

    let mut resolver = FakeResolver::new();
    resolver.add_external("zod");

    let files = vec![PathBuf::from("index.ts")];
    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    assert_eq!(result.graph.node_count(), 1);
    assert_eq!(result.graph.edge_count(), 0);
}

// ============================================================
// VFS-006: ContentHash + hash_graph_files with MemoryFs
// ============================================================

#[test]
fn vfs_content_hash_from_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/index.ts", "export const x = 1;");

    let hash = ContentHash::from_file(Path::new("src/index.ts"), &fs).unwrap();
    assert_eq!(hash.to_hex().len(), 16); // xxHash3-64 hex
}

#[test]
fn vfs_content_hash_missing_file() {
    let fs = MemoryFs::new();
    let result = ContentHash::from_file(Path::new("missing.ts"), &fs);
    assert!(result.is_err());
}

#[test]
fn vfs_content_hash_deterministic() {
    let mut fs = MemoryFs::new();
    fs.add_file("a.ts", "same content");

    let hash1 = ContentHash::from_file(Path::new("a.ts"), &fs).unwrap();
    let hash2 = ContentHash::from_file(Path::new("a.ts"), &fs).unwrap();
    assert_eq!(hash1.to_hex(), hash2.to_hex());
}

#[test]
fn vfs_hash_graph_files_uses_vfs() {
    let mut fs = MemoryFs::new();
    fs.add_file("a.ts", "const a = 1;");
    fs.add_file("b.ts", "const b = 2;");

    // Build a graph first to get nodes.
    let resolver = FakeResolver::new();
    let files = vec![PathBuf::from("a.ts"), PathBuf::from("b.ts")];
    let result = GraphBuilder::new().build(&files, &resolver, &fs);

    let hashes = hash_graph_files(&result.graph, &fs);
    assert_eq!(hashes.len(), 2);
}
