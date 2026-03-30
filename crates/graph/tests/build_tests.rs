use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use filescope_core::vfs::{OsFs, Vfs};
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

/// Helper: create a temp dir with TypeScript files and return file paths.
fn write_file(dir: &std::path::Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, content).unwrap();
    path
}

#[test]
fn graph_build_empty_file_list() {
    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[], &resolver, &OsFs);

    assert_eq!(result.graph.node_count(), 0);
    assert_eq!(result.graph.edge_count(), 0);
    assert!(!result.diagnostics.has_errors());
}

#[test]
fn graph_build_single_file_no_imports() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(dir.path(), "index.ts", "export const x = 1;");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[file], &resolver, &OsFs);

    assert_eq!(result.graph.node_count(), 1);
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn graph_build_two_files_with_import() {
    let dir = tempfile::tempdir().unwrap();
    let utils = write_file(dir.path(), "utils.ts", "export function format() {}");
    let app = write_file(dir.path(), "app.ts", "import { format } from './utils';");

    let mut resolver = FakeResolver::new();
    resolver.add_source("./utils", utils.to_str().unwrap());

    let result = GraphBuilder::new().build(&[app.clone(), utils.clone()], &resolver, &OsFs);

    assert_eq!(result.graph.node_count(), 2);
    assert_eq!(result.graph.edge_count(), 1);

    // Forward: app imports utils
    let app_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(app.to_string_lossy().as_ref())
            .unwrap(),
    );
    let imports = result.graph.imports(app_id);
    assert_eq!(imports.len(), 1);

    // Reverse: utils is imported by app
    let utils_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(utils.to_string_lossy().as_ref())
            .unwrap(),
    );
    let importers = result.graph.imported_by(utils_id);
    assert_eq!(importers.len(), 1);
}

#[test]
fn graph_build_external_import_no_edge() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(dir.path(), "index.ts", "import { z } from 'zod';");

    let mut resolver = FakeResolver::new();
    resolver.add_external("zod");

    let result = GraphBuilder::new().build(&[file], &resolver, &OsFs);

    assert_eq!(result.graph.node_count(), 1);
    // External imports don't create graph edges
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn graph_build_unresolved_import_produces_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(
        dir.path(),
        "broken.ts",
        "import { foo } from './nonexistent';",
    );

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[file], &resolver, &OsFs);

    assert!(result.diagnostics.has_errors());
    assert_eq!(result.diagnostics.len(), 1);
}

#[test]
fn graph_build_test_file_detection_test_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(dir.path(), "app.test.ts", "test('works', () => {});");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[file.clone()], &resolver, &OsFs);

    let file_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(file.to_string_lossy().as_ref())
            .unwrap(),
    );
    let node = result.graph.node(file_id).unwrap();
    assert!(node.is_test_file);
}

#[test]
fn graph_build_test_file_detection_spec_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(dir.path(), "app.spec.ts", "");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[file.clone()], &resolver, &OsFs);

    let file_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(file.to_string_lossy().as_ref())
            .unwrap(),
    );
    let node = result.graph.node(file_id).unwrap();
    assert!(node.is_test_file);
}

#[test]
fn graph_build_test_file_detection_tests_dir() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(dir.path(), "__tests__/app.ts", "");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[file.clone()], &resolver, &OsFs);

    let file_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(file.to_string_lossy().as_ref())
            .unwrap(),
    );
    let node = result.graph.node(file_id).unwrap();
    assert!(node.is_test_file);
}

#[test]
fn graph_build_non_test_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(dir.path(), "src/utils.ts", "");

    let resolver = FakeResolver::new();
    let result = GraphBuilder::new().build(&[file.clone()], &resolver, &OsFs);

    let file_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(file.to_string_lossy().as_ref())
            .unwrap(),
    );
    let node = result.graph.node(file_id).unwrap();
    assert!(!node.is_test_file);
}

#[test]
fn graph_build_preserves_parsed_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(
        dir.path(),
        "index.ts",
        "import { x } from './other';\nexport const y = 1;",
    );

    let mut resolver = FakeResolver::new();
    resolver.add_external("./other");

    let result = GraphBuilder::new().build(&[file], &resolver, &OsFs);

    assert_eq!(result.parsed_files.len(), 1);
}

#[test]
fn graph_build_type_only_import_edge() {
    let dir = tempfile::tempdir().unwrap();
    let types_file = write_file(dir.path(), "types.ts", "export interface Config {}");
    let consumer = write_file(
        dir.path(),
        "consumer.ts",
        "import type { Config } from './types';",
    );

    let mut resolver = FakeResolver::new();
    resolver.add_source("./types", types_file.to_str().unwrap());

    let result = GraphBuilder::new().build(&[consumer.clone(), types_file], &resolver, &OsFs);

    let consumer_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(consumer.to_string_lossy().as_ref())
            .unwrap(),
    );
    let imports = result.graph.imports(consumer_id);
    assert_eq!(imports.len(), 1);
    assert!(imports[0].is_type_only);
}

#[test]
fn graph_build_multiple_imports_from_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let lib = write_file(
        dir.path(),
        "lib.ts",
        "export const a = 1;\nexport const b = 2;",
    );
    let consumer = write_file(
        dir.path(),
        "consumer.ts",
        "import { a } from './lib';\nimport { b } from './lib';",
    );

    let mut resolver = FakeResolver::new();
    resolver.add_source("./lib", lib.to_str().unwrap());

    let result = GraphBuilder::new().build(&[consumer.clone(), lib], &resolver, &OsFs);

    let consumer_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(consumer.to_string_lossy().as_ref())
            .unwrap(),
    );
    // Two import statements → two edges
    let imports = result.graph.imports(consumer_id);
    assert_eq!(imports.len(), 2);
}

#[test]
fn graph_build_diamond_dependency() {
    let dir = tempfile::tempdir().unwrap();
    let shared = write_file(dir.path(), "shared.ts", "export const x = 1;");
    let a = write_file(dir.path(), "a.ts", "import { x } from './shared';");
    let b = write_file(dir.path(), "b.ts", "import { x } from './shared';");
    let main = write_file(
        dir.path(),
        "main.ts",
        "import {} from './a';\nimport {} from './b';",
    );

    let mut resolver = FakeResolver::new();
    resolver.add_source("./shared", shared.to_str().unwrap());
    resolver.add_source("./a", a.to_str().unwrap());
    resolver.add_source("./b", b.to_str().unwrap());

    let result = GraphBuilder::new().build(
        &[main.clone(), a.clone(), b.clone(), shared.clone()],
        &resolver,
        &OsFs,
    );

    assert_eq!(result.graph.node_count(), 4);
    // main→a, main→b, a→shared, b→shared = 4 edges
    assert_eq!(result.graph.edge_count(), 4);

    // shared is imported by both a and b
    let shared_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(shared.to_string_lossy().as_ref())
            .unwrap(),
    );
    assert_eq!(result.graph.imported_by(shared_id).len(), 2);
}

#[test]
fn graph_build_dynamic_import_creates_edge() {
    let dir = tempfile::tempdir().unwrap();
    let lazy = write_file(dir.path(), "lazy.ts", "export const z = 1;");
    let main = write_file(dir.path(), "main.ts", "const mod = import('./lazy');");

    let mut resolver = FakeResolver::new();
    resolver.add_source("./lazy", lazy.to_str().unwrap());

    let result = GraphBuilder::new().build(&[main.clone(), lazy], &resolver, &OsFs);

    let main_id = filescope_core::FileId::new(
        result
            .interner
            .lookup(main.to_string_lossy().as_ref())
            .unwrap(),
    );
    let imports = result.graph.imports(main_id);
    assert_eq!(imports.len(), 1);
}
