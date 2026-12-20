//! Tests for TsReplayReducer against the build snapshot.

use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::workspace::WorkspaceTopology;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::ts_replay::TsReplayReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::ImportGraph;

const TSCONFIG: &str = r#"{"compilerOptions":{"baseUrl":".","paths":{"@app/*":["src/*"]}}}"#;

fn memory_fs() -> MemoryFs {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/tsconfig.json", TSCONFIG);
    fs.add_file("/project/src/a.ts", "import './b';\n");
    fs.add_file("/project/src/b.ts", "export const b = 1;\n");
    fs
}

fn resolve(
    fs: &MemoryFs,
    file_set: Option<&FxHashSet<String>>,
    from: &str,
    specifier: &str,
) -> (SpecifierResolution, Interner) {
    let (result, interner, _) = resolve_with_diagnostics(fs, file_set, from, specifier);
    (result, interner)
}

fn resolve_with_diagnostics(
    fs: &MemoryFs,
    file_set: Option<&FxHashSet<String>>,
    from: &str,
    specifier: &str,
) -> (SpecifierResolution, Interner, Vec<Diagnostic>) {
    let mut graph = ImportGraph::new();
    let facts = FactsMap::default();
    let mut interner = Interner::new();
    let root = Path::new("/project");
    let mut diagnostics = DiagnosticBag::new();
    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let mut cache = ReducerCache::new();
    let result = {
        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: fs,
            root,
            diagnostics: &mut diagnostics,
            topology: &topology,
            file_set,
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };
        TsReplayReducer::new().resolve_specifier(specifier, Path::new(from), &mut ctx)
    };
    (result, interner, diagnostics.into_diagnostics())
}

fn set(paths: &[&str]) -> FxHashSet<String> {
    paths.iter().map(|p| (*p).to_owned()).collect()
}

fn resolved_path(result: &SpecifierResolution, interner: &Interner) -> Option<String> {
    match result {
        SpecifierResolution::Resolved { file_id } => {
            let FileId(id) = *file_id;
            Some(interner.resolve(id).to_owned())
        }
        _ => None,
    }
}

#[test]
fn resolves_a_tsconfig_path_alias_through_the_vfs_without_a_file_set() {
    let fs = memory_fs();
    let (result, interner) = resolve(&fs, None, "src/a.ts", "@app/b");
    assert_eq!(
        resolved_path(&result, &interner).as_deref(),
        Some("src/b.ts")
    );
}

#[test]
fn resolves_a_relative_import_from_the_file_set() {
    let fs = memory_fs();
    let files = set(&["tsconfig.json", "src/a.ts", "src/b.ts"]);
    let (result, interner) = resolve(&fs, Some(&files), "src/a.ts", "./b");
    assert_eq!(
        resolved_path(&result, &interner).as_deref(),
        Some("src/b.ts")
    );
}

#[test]
fn ignores_a_file_that_the_vfs_has_but_the_file_set_lacks() {
    let fs = memory_fs();
    let files = set(&["tsconfig.json", "src/a.ts"]);
    let (relative, _) = resolve(&fs, Some(&files), "src/a.ts", "./b");
    assert_eq!(relative, SpecifierResolution::Skip);
    let (alias, _) = resolve(&fs, Some(&files), "src/a.ts", "@app/b");
    assert!(
        !matches!(alias, SpecifierResolution::Resolved { .. }),
        "{alias:?}"
    );
}

fn resolve_on_disk(files_on_disk: &[&str], file_set: &[&str]) -> SpecifierResolution {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for file in files_on_disk {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "export const x = 1;\n").unwrap();
    }
    let fs = soll_core::OsFs;
    let files = set(file_set);
    let mut graph = ImportGraph::new();
    let facts = FactsMap::default();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let topology = WorkspaceTopology::new(root.clone(), vec![]);
    let mut cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: &root,
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: Some(&files),
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    TsReplayReducer::new().resolve_specifier("./b", Path::new("src/a.ts"), &mut ctx)
}

#[test]
fn resolves_a_file_that_the_file_set_has_but_the_working_tree_lacks() {
    let result = resolve_on_disk(&[], &["src/a.ts", "src/b.ts"]);
    assert!(
        matches!(result, SpecifierResolution::Resolved { .. }),
        "{result:?}"
    );
}

#[test]
fn ignores_a_file_that_the_working_tree_has_but_the_file_set_lacks() {
    let result = resolve_on_disk(&["src/a.ts", "src/b.ts"], &["src/a.ts"]);
    assert_eq!(result, SpecifierResolution::Skip);
}

fn codes(diagnostics: &[Diagnostic]) -> Vec<ErrorCode> {
    diagnostics.iter().map(|d| d.code).collect()
}

fn malformed_package_json_fs() -> MemoryFs {
    let mut fs = memory_fs();
    fs.add_file("/project/src/package.json", "{\"name\":");
    fs
}

#[test]
fn a_malformed_package_json_is_reported_for_a_relative_import_that_falls_through() {
    let fs = malformed_package_json_fs();
    let (result, _, diagnostics) = resolve_with_diagnostics(&fs, None, "src/a.ts", "./b");
    assert_eq!(result, SpecifierResolution::Skip);
    assert_eq!(codes(&diagnostics), vec![ErrorCode::MalformedPackageJson]);
}

#[test]
fn a_malformed_package_json_is_reported_for_a_bare_import() {
    let fs = malformed_package_json_fs();
    let (result, _, diagnostics) = resolve_with_diagnostics(&fs, None, "src/a.ts", "dep");
    assert_eq!(result, SpecifierResolution::Unresolved);
    assert_eq!(codes(&diagnostics), vec![ErrorCode::MalformedPackageJson]);
}

#[test]
fn a_clean_resolution_pushes_no_diagnostic() {
    let fs = memory_fs();
    let (_, _, diagnostics) = resolve_with_diagnostics(&fs, None, "src/a.ts", "./b");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}
