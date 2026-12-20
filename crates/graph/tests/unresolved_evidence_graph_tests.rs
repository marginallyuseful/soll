use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use tempfile::TempDir;

use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_core::{DiagnosticBag, Interner, MemoryFs, Vfs};
use soll_facts::types::FactsMap;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::builtins::external_fallback::ExternalFallbackReducer;
use soll_graph::reducer::builtins::workspace::WorkspaceReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};
use soll_graph::types::{EdgeKind, FileEdge, ImportGraph};

fn root() -> &'static str {
    static ROOT_DIR: OnceLock<(TempDir, String)> = OnceLock::new();
    &ROOT_DIR
        .get_or_init(|| {
            let dir = TempDir::new().expect("create the root directory");
            let canonical = dir.path().canonicalize().expect("canonical root");
            for package in ["packages/ui", "packages/api-client"] {
                std::fs::create_dir_all(canonical.join(package))
                    .expect("create a package directory");
            }
            let root = canonical.to_string_lossy().into_owned();
            (dir, root)
        })
        .1
}
const MAIN_TS: &str = "apps/web/src/main.ts";
const OTHER_IMPORTER: &str = "apps/web/src/main.vue";
const MAIN_SOURCE: &str = r#"import { helper } from "./helper";
import { Button } from "@acme/ui";
import { extra } from "@acme/ui/extra";
import React from "react";
import { Client } from "@acme/api-client/generated/client";
import { ApiClient } from "@acme/api-client";
import { manifest } from "../dist/manifest.js";
"#;
const GENERATED_SUBPATH: &str = "@acme/api-client/generated/client";
const GENERATED_PACKAGE: &str = "@acme/api-client";
const MISSING_RELATIVE: &str = "../dist/manifest.js";

const SYNTHETIC_FILES: [(&str, &str); 7] = [
    (MAIN_TS, MAIN_SOURCE),
    ("apps/web/src/helper.ts", "export const helper = 1;"),
    (
        "packages/ui/package.json",
        r#"{
            "name": "@acme/ui",
            "main": "src/index.ts",
            "exports": { ".": "./src/index.ts", "./extra": "./src/extra.ts" }
        }"#,
    ),
    ("packages/ui/src/index.ts", "export const Button = 1;"),
    ("packages/ui/src/extra.ts", "export const extra = 2;"),
    (
        "packages/api-client/package.json",
        r#"{
            "name": "@acme/api-client",
            "main": "dist/index.js",
            "exports": { ".": "./dist/index.js", "./generated/*": "./generated/*.ts" }
        }"#,
    ),
    ("packages/api-client/schema.json", "{}"),
];

fn synthetic_files() -> MemoryFs {
    let mut fs = MemoryFs::new();
    for (path, content) in SYNTHETIC_FILES {
        fs.add_file(&format!("{}/{path}", root()), content);
    }
    fs
}

fn synthetic_topology() -> WorkspaceTopology {
    WorkspaceTopology::new(
        PathBuf::from(root()),
        vec![
            WorkspacePackage {
                name: "@acme/ui".to_string(),
                path: PathBuf::from(format!("{}/packages/ui", root())),
                main_entry: Some("src/index.ts".to_string()),
                source_entry: Some("src/index.ts".to_string()),
            },
            WorkspacePackage {
                name: GENERATED_PACKAGE.to_string(),
                path: PathBuf::from(format!("{}/packages/api-client", root())),
                main_entry: Some("dist/index.js".to_string()),
                source_entry: None,
            },
        ],
    )
}

fn build_synthetic_graph() -> GraphBuildResult {
    build_synthetic_graph_on(&synthetic_files())
}

fn build_synthetic_graph_on(fs: &dyn Vfs) -> GraphBuildResult {
    let topology = synthetic_topology();
    let files: Vec<PathBuf> = [
        format!("{}/apps/web/src/main.ts", root()),
        format!("{}/apps/web/src/helper.ts", root()),
        format!("{}/packages/ui/src/index.ts", root()),
        format!("{}/packages/ui/src/extra.ts", root()),
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    let input = PipelineInput {
        files: &files,
        root: Path::new(root()),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result
}

fn edge_for<'a>(result: &'a GraphBuildResult, specifier: &str) -> &'a FileEdge {
    let main = result
        .interner
        .lookup(MAIN_TS)
        .map(soll_core::FileId::new)
        .expect("the fixture has main.ts");
    let edges: Vec<&FileEdge> = result
        .graph
        .imports(main)
        .filter(|edge| {
            edge.raw_specifier
                .is_some_and(|raw| raw.resolve(&result.interner) == specifier)
        })
        .collect();
    assert_eq!(edges.len(), 1, "one edge for {specifier}: {edges:?}");
    edges[0]
}

fn target_of<'a>(result: &'a GraphBuildResult, specifier: &str) -> (&'a str, EdgeKind) {
    let edge = edge_for(result, specifier);
    (edge.to.resolve(&result.interner), edge.kind)
}

fn unresolved_diagnostics(result: &GraphBuildResult) -> Vec<&Diagnostic> {
    result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == ErrorCode::UnresolvedImport)
        .collect()
}

fn diagnostic_for<'a>(result: &'a GraphBuildResult, specifier: &str) -> &'a Diagnostic {
    let prefix = format!("cannot resolve '{specifier}' from ");
    let found: Vec<&Diagnostic> = unresolved_diagnostics(result)
        .into_iter()
        .filter(|diagnostic| diagnostic.message.starts_with(&prefix))
        .collect();
    assert_eq!(found.len(), 1, "one diagnostic for {specifier}: {found:?}");
    found[0]
}

fn line_of(specifier: &str) -> u32 {
    let quoted = format!("\"{specifier}\"");
    let at = MAIN_SOURCE
        .find(&quoted)
        .expect("the fixture source imports the specifier");
    MAIN_SOURCE[..at].matches('\n').count() as u32 + 1
}

fn resolve_with<R: SpecifierReducer>(
    reducer: &R,
    specifier: &str,
) -> (SpecifierResolution, Interner) {
    let fs = synthetic_files();
    let topology = synthetic_topology();
    let mut graph = ImportGraph::new();
    let facts = FactsMap::default();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new(root()),
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    let resolution = reducer.resolve_specifier(specifier, Path::new(OTHER_IMPORTER), &mut ctx);
    (resolution, interner)
}

#[test]
fn unresolved_evidence_graph_workspace_subpath_resolves_to_its_own_file() {
    let result = build_synthetic_graph();

    assert_eq!(
        target_of(&result, "@acme/ui/extra"),
        ("packages/ui/src/extra.ts", EdgeKind::Resolved)
    );
    assert_eq!(
        target_of(&result, "@acme/ui"),
        ("packages/ui/src/index.ts", EdgeKind::Resolved)
    );
}

#[test]
fn unresolved_evidence_graph_package_directory_is_not_a_resolved_file() {
    let result = build_synthetic_graph();

    for specifier in [GENERATED_SUBPATH, GENERATED_PACKAGE] {
        assert_eq!(
            target_of(&result, specifier),
            (specifier, EdgeKind::Unresolved)
        );
    }
    assert_eq!(result.interner.lookup("packages/api-client"), None);
}

#[test]
fn unresolved_evidence_graph_missing_workspace_import_is_not_external() {
    let result = build_synthetic_graph();

    assert!(result
        .graph
        .files_importing_external(GENERATED_PACKAGE)
        .is_empty());
    let imported_externals: Vec<&str> = result
        .graph
        .external_imported_by_iter()
        .map(|(package, _)| package)
        .collect();
    assert_eq!(imported_externals, vec!["react"]);
}

#[test]
fn unresolved_evidence_graph_missing_relative_file_is_unresolved() {
    let result = build_synthetic_graph();

    assert_eq!(
        target_of(&result, MISSING_RELATIVE),
        (MISSING_RELATIVE, EdgeKind::Unresolved)
    );
}

#[test]
fn unresolved_evidence_graph_each_unresolved_import_has_one_diagnostic() {
    let result = build_synthetic_graph();

    let mut messages: Vec<&str> = unresolved_diagnostics(&result)
        .into_iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    messages.sort_unstable();

    assert_eq!(
        messages,
        vec![
            "cannot resolve '../dist/manifest.js' from 'apps/web/src/main.ts': \
             no discovered source file matches the relative path",
            "cannot resolve '@acme/api-client' from 'apps/web/src/main.ts': \
             workspace package '@acme/api-client' has no source entry file",
            "cannot resolve '@acme/api-client/generated/client' from 'apps/web/src/main.ts': \
             workspace package '@acme/api-client' has no source file for this subpath",
        ]
    );
}

#[test]
fn unresolved_evidence_graph_diagnostic_has_span_and_location() {
    let result = build_synthetic_graph();

    for specifier in [GENERATED_SUBPATH, GENERATED_PACKAGE, MISSING_RELATIVE] {
        let diagnostic = diagnostic_for(&result, specifier);
        let span = diagnostic.span.expect("the diagnostic has a span");
        let location = diagnostic.location.expect("the diagnostic has a location");

        assert_eq!(diagnostic.file.as_deref(), Some(MAIN_TS), "{specifier}");
        assert!(
            MAIN_SOURCE[span.start as usize..span.end as usize]
                .contains(&format!("\"{specifier}\"")),
            "{specifier}: {span:?}"
        );
        assert_eq!(location, span.start_line_column(MAIN_SOURCE), "{specifier}");
        assert_eq!(location.line, line_of(specifier), "{specifier}");
        assert!(diagnostic.help.is_some(), "{specifier}");
    }
}

#[test]
fn unresolved_evidence_graph_traced_and_external_imports_have_no_diagnostic() {
    let result = build_synthetic_graph();

    for specifier in ["./helper", "@acme/ui", "@acme/ui/extra", "react"] {
        let prefix = format!("cannot resolve '{specifier}' from ");
        assert!(
            result
                .diagnostics
                .diagnostics()
                .iter()
                .all(|diagnostic| !diagnostic.message.starts_with(&prefix)),
            "{specifier}"
        );
    }
    assert_eq!(unresolved_diagnostics(&result).len(), 3);
}

#[test]
fn unresolved_evidence_graph_workspace_reducer_keeps_the_subpath() {
    let (resolution, interner) = resolve_with(&WorkspaceReducer::new(), "@acme/ui/extra");

    match resolution {
        SpecifierResolution::Resolved { file_id } => {
            assert_eq!(file_id.resolve(&interner), "packages/ui/src/extra.ts");
        }
        other => panic!("expected a resolved file, got {other:?}"),
    }
}

#[test]
fn unresolved_evidence_graph_workspace_reducer_skips_a_miss_and_invents_no_file() {
    for specifier in [GENERATED_SUBPATH, GENERATED_PACKAGE, "react"] {
        let (resolution, interner) = resolve_with(&WorkspaceReducer::new(), specifier);

        assert_eq!(resolution, SpecifierResolution::Skip, "{specifier}");
        assert!(interner.is_empty(), "{specifier}");
    }
}

#[test]
fn unresolved_evidence_graph_external_fallback_separates_workspace_from_third_party() {
    let fallback = ExternalFallbackReducer::new();

    for specifier in [GENERATED_SUBPATH, GENERATED_PACKAGE, "@acme/ui/missing"] {
        let (resolution, _) = resolve_with(&fallback, specifier);
        assert_eq!(resolution, SpecifierResolution::Unresolved, "{specifier}");
    }
    for (specifier, package) in [
        ("react", "react"),
        ("lodash/merge", "lodash"),
        ("@scope/unknown/sub", "@scope/unknown"),
        ("@acme/ui-kit", "@acme/ui-kit"),
    ] {
        let (resolution, _) = resolve_with(&fallback, specifier);
        assert_eq!(
            resolution,
            SpecifierResolution::External {
                package_name: package.to_string()
            },
            "{specifier}"
        );
    }
}

#[test]
fn unresolved_evidence_graph_external_fallback_cache_is_dropped_when_a_file_changes() {
    assert_eq!(
        ExternalFallbackReducer::new().cache_scope(),
        CacheScope::Global
    );
}

#[test]
fn unresolved_evidence_graph_attribution_does_not_count_an_unresolved_import() {
    let fs = synthetic_files();
    let topology = synthetic_topology();
    let files = vec![PathBuf::from(format!("{}/apps/web/src/main.ts", root()))];
    let input = PipelineInput {
        files: &files,
        root: Path::new(root()),
        topology: &topology,
        vfs: &fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };

    let (_result, _timing, attribution) =
        FactsPipelineBuilder::new().build_with_attribution(&input, &mut ReducerCache::new());

    let mut wins: Vec<(&str, usize)> = attribution
        .specifier_wins
        .iter()
        .map(|(reducer, count)| (reducer.as_str(), *count))
        .collect();
    wins.sort_unstable();
    assert_eq!(wins, vec![("TsReplay", 4)]);
}

struct CountingFs {
    files: MemoryFs,
    reads_of_main: AtomicUsize,
}

impl CountingFs {
    fn count(&self, path: &Path) {
        if path.ends_with(MAIN_TS) {
            self.reads_of_main.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Vfs for CountingFs {
    fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        self.count(path);
        self.files.read_to_string(path)
    }

    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.count(path);
        self.files.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.files.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> std::io::Result<Vec<PathBuf>> {
        self.files.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> std::io::Result<u64> {
        self.files.file_size(path)
    }
}

#[test]
fn unresolved_evidence_graph_reads_the_importer_once_for_its_unresolved_imports() {
    let fs = CountingFs {
        files: synthetic_files(),
        reads_of_main: AtomicUsize::new(0),
    };

    let result = build_synthetic_graph_on(&fs);

    assert_eq!(unresolved_diagnostics(&result).len(), 3);
    let one_read_for_the_facts_and_one_for_the_diagnostics = 2;
    assert_eq!(
        fs.reads_of_main.load(Ordering::Relaxed),
        one_read_for_the_facts_and_one_for_the_diagnostics
    );
}
