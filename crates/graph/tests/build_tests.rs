use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use filescope_core::vfs::{MemoryFs, Vfs};
use filescope_core::Interner;
use filescope_graph::GraphBuilder;
use filescope_resolver::types::{Resolve, ResolvedModule};

/// A fake resolver that returns pre-configured resolutions.
struct FakeResolver {
    /// Specifier → filesystem path for workspace-internal imports.
    source_paths: HashMap<String, String>,
    /// Specifiers that resolve to external (third-party) packages.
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
        _from_file: &std::path::Path,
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

#[test]
fn graph_build_empty_file_list() {
    let fs = MemoryFs::new();
    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[], &resolver, &fs);

    assert_eq!(result.graph.node_count(), 0);
    assert_eq!(result.graph.edge_count(), 0);
    assert!(!result.diagnostics.has_errors());
}

#[test]
fn graph_build_single_file_no_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("index.ts", "export const x = 1;");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[PathBuf::from("index.ts")], &resolver, &fs);

    assert_eq!(result.graph.node_count(), 1);
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn graph_build_two_files_with_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("utils.ts", "export function format() {}");
    fs.add_file("app.ts", "import { format } from './utils';");

    let mut resolver = FakeResolver::new();
    resolver.add_source("./utils", "utils.ts");

    let result = GraphBuilder::new().build(
        &[PathBuf::from("app.ts"), PathBuf::from("utils.ts")],
        &resolver,
        &fs,
    );

    assert_eq!(result.graph.node_count(), 2);
    assert_eq!(result.graph.edge_count(), 1);

    // Forward: app imports utils
    let app_id = filescope_core::FileId::new(result.interner.lookup("app.ts").unwrap());
    let imports = result.graph.imports(app_id);
    assert_eq!(imports.len(), 1);

    // Reverse: utils is imported by app
    let utils_id = filescope_core::FileId::new(result.interner.lookup("utils.ts").unwrap());
    let importers = result.graph.imported_by(utils_id);
    assert_eq!(importers.len(), 1);
}

#[test]
fn graph_build_external_import_no_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("index.ts", "import { z } from 'zod';");

    let mut resolver = FakeResolver::new();
    resolver.add_external("zod");

    let result = GraphBuilder::new().build(&[PathBuf::from("index.ts")], &resolver, &fs);

    assert_eq!(result.graph.node_count(), 1);
    // External imports don't create graph edges
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn graph_build_unresolved_import_produces_diagnostic() {
    let mut fs = MemoryFs::new();
    fs.add_file("broken.ts", "import { foo } from './nonexistent';");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[PathBuf::from("broken.ts")], &resolver, &fs);

    assert!(result.diagnostics.has_errors());
    assert_eq!(result.diagnostics.len(), 1);
}

#[test]
fn graph_build_test_file_detection_test_suffix() {
    let mut fs = MemoryFs::new();
    fs.add_file("app.test.ts", "test('works', () => {});");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[PathBuf::from("app.test.ts")], &resolver, &fs);

    let file_id = filescope_core::FileId::new(result.interner.lookup("app.test.ts").unwrap());
    let node = result.graph.node(file_id).unwrap();
    assert!(node.is_test_file);
}

#[test]
fn graph_build_test_file_detection_spec_suffix() {
    let mut fs = MemoryFs::new();
    fs.add_file("app.spec.ts", "");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[PathBuf::from("app.spec.ts")], &resolver, &fs);

    let file_id = filescope_core::FileId::new(result.interner.lookup("app.spec.ts").unwrap());
    let node = result.graph.node(file_id).unwrap();
    assert!(node.is_test_file);
}

#[test]
fn graph_build_test_file_detection_tests_dir() {
    let mut fs = MemoryFs::new();
    fs.add_file("__tests__/app.ts", "");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[PathBuf::from("__tests__/app.ts")], &resolver, &fs);

    let file_id = filescope_core::FileId::new(result.interner.lookup("__tests__/app.ts").unwrap());
    let node = result.graph.node(file_id).unwrap();
    assert!(node.is_test_file);
}

#[test]
fn graph_build_non_test_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/utils.ts", "");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[PathBuf::from("src/utils.ts")], &resolver, &fs);

    let file_id = filescope_core::FileId::new(result.interner.lookup("src/utils.ts").unwrap());
    let node = result.graph.node(file_id).unwrap();
    assert!(!node.is_test_file);
}

#[test]
fn graph_build_preserves_parsed_files() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "index.ts",
        "import { x } from './other';\nexport const y = 1;",
    );

    let mut resolver = FakeResolver::new();
    resolver.add_external("./other");

    let result = GraphBuilder::new().build(&[PathBuf::from("index.ts")], &resolver, &fs);

    assert_eq!(result.parsed_files.len(), 1);
}

#[test]
fn graph_build_type_only_import_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("types.ts", "export interface Config {}");
    fs.add_file("consumer.ts", "import type { Config } from './types';");

    let mut resolver = FakeResolver::new();
    resolver.add_source("./types", "types.ts");

    let result = GraphBuilder::new().build(
        &[PathBuf::from("consumer.ts"), PathBuf::from("types.ts")],
        &resolver,
        &fs,
    );

    let consumer_id = filescope_core::FileId::new(result.interner.lookup("consumer.ts").unwrap());
    let imports = result.graph.imports(consumer_id);
    assert_eq!(imports.len(), 1);
    assert!(imports[0].is_type_only);
}

#[test]
fn graph_build_multiple_imports_from_same_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("lib.ts", "export const a = 1;\nexport const b = 2;");
    fs.add_file(
        "consumer.ts",
        "import { a } from './lib';\nimport { b } from './lib';",
    );

    let mut resolver = FakeResolver::new();
    resolver.add_source("./lib", "lib.ts");

    let result = GraphBuilder::new().build(
        &[PathBuf::from("consumer.ts"), PathBuf::from("lib.ts")],
        &resolver,
        &fs,
    );

    let consumer_id = filescope_core::FileId::new(result.interner.lookup("consumer.ts").unwrap());
    // Two import statements → two edges
    let imports = result.graph.imports(consumer_id);
    assert_eq!(imports.len(), 2);
}

#[test]
fn graph_build_diamond_dependency() {
    let mut fs = MemoryFs::new();
    fs.add_file("shared.ts", "export const x = 1;");
    fs.add_file("a.ts", "import { x } from './shared';");
    fs.add_file("b.ts", "import { x } from './shared';");
    fs.add_file("main.ts", "import {} from './a';\nimport {} from './b';");

    let mut resolver = FakeResolver::new();
    resolver.add_source("./shared", "shared.ts");
    resolver.add_source("./a", "a.ts");
    resolver.add_source("./b", "b.ts");

    let result = GraphBuilder::new().build(
        &[
            PathBuf::from("main.ts"),
            PathBuf::from("a.ts"),
            PathBuf::from("b.ts"),
            PathBuf::from("shared.ts"),
        ],
        &resolver,
        &fs,
    );

    assert_eq!(result.graph.node_count(), 4);
    // main→a, main→b, a→shared, b→shared = 4 edges
    assert_eq!(result.graph.edge_count(), 4);

    // shared is imported by both a and b
    let shared_id = filescope_core::FileId::new(result.interner.lookup("shared.ts").unwrap());
    assert_eq!(result.graph.imported_by(shared_id).len(), 2);
}

#[test]
fn graph_build_dynamic_import_creates_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("lazy.ts", "export const z = 1;");
    fs.add_file("main.ts", "const mod = import('./lazy');");

    let mut resolver = FakeResolver::new();
    resolver.add_source("./lazy", "lazy.ts");

    let result = GraphBuilder::new().build(
        &[PathBuf::from("main.ts"), PathBuf::from("lazy.ts")],
        &resolver,
        &fs,
    );

    let main_id = filescope_core::FileId::new(result.interner.lookup("main.ts").unwrap());
    let imports = result.graph.imports(main_id);
    assert_eq!(imports.len(), 1);
}

#[test]
fn graph_build_missing_file_produces_diagnostic() {
    let fs = MemoryFs::new();
    // File not in VFS — should produce an IoError diagnostic.
    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[PathBuf::from("missing.ts")], &resolver, &fs);

    assert!(result.diagnostics.has_errors());
    assert_eq!(result.graph.node_count(), 0);
}
