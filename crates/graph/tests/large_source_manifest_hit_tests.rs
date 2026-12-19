use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::config::SollConfig;
use soll_core::OsFs;
use soll_graph::cached_builder::{CachedBuildResult, CachedGraphBuilder};
use soll_graph::reducer::cache::ReducerCache;
use soll_store::git_cache::GitCache;

const OVERSIZED_TS: &str = "src/generated.ts";
const TYPESCRIPT_PARSE_LIMIT: usize = 2 * 1024 * 1024;
const RUNS: usize = 4;

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn repository_with(files: &[(&str, String)]) -> tempfile::TempDir {
    let repository = tempfile::TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn oversized_source() -> String {
    let mut content = String::from("export const generated = 1;\n");
    content.extend(std::iter::repeat_n(' ', TYPESCRIPT_PARSE_LIMIT));
    content
}

fn app_importing(specifier: &str) -> String {
    format!("import {{ value }} from \"{specifier}\";\nexport const app = value;\n")
}

fn build(root: &Path) -> CachedBuildResult {
    let cache = GitCache::open(root).expect("the repository has a cache");
    CachedGraphBuilder::new(root, SollConfig::default())
        .with_git_cache(Arc::new(cache))
        .with_source_hash("one soll build".to_string())
        .build(&OsFs, &mut ReducerCache::new())
        .expect("the graph builds")
}

fn diagnostics_of(built: &CachedBuildResult) -> Vec<String> {
    let mut diagnostics: Vec<String> = built
        .result
        .diagnostics
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            format!(
                "{:?} {} {}",
                diagnostic.code,
                diagnostic.file.as_deref().unwrap_or("-"),
                diagnostic.message
            )
        })
        .collect();
    diagnostics.sort_unstable();
    diagnostics
}

fn served_from_the_manifest_graph(built: &CachedBuildResult) -> bool {
    let timing = &built.timing;
    timing.cache_tier1_hits + timing.cache_tier2_hits + timing.cache_misses == 0
}

#[test]
fn large_source_manifest_hit_reports_the_oversized_file_of_the_cold_run() {
    let source = oversized_source();
    let repository = repository_with(&[
        (OVERSIZED_TS, source.clone()),
        ("src/app.ts", app_importing("./generated")),
    ]);
    let root = repository
        .path()
        .canonicalize()
        .expect("the repository path resolves");

    let runs: Vec<Vec<String>> = (0..RUNS).map(|_| diagnostics_of(&build(&root))).collect();

    let expected = vec![format!(
        "OversizedFile {OVERSIZED_TS} included {OVERSIZED_TS} without parsing \
         ({} bytes exceeds {TYPESCRIPT_PARSE_LIMIT} byte parse threshold)",
        source.len()
    )];
    for (run, diagnostics) in runs.iter().enumerate() {
        assert_eq!(diagnostics, &expected, "run {run}");
    }
}

#[test]
fn large_source_manifest_hit_still_serves_a_repository_without_diagnostics() {
    let repository = repository_with(&[
        ("src/value.ts", "export const value = 1;\n".to_string()),
        ("src/app.ts", app_importing("./value")),
    ]);
    let root = repository
        .path()
        .canonicalize()
        .expect("the repository path resolves");

    let runs: Vec<CachedBuildResult> = (0..RUNS).map(|_| build(&root)).collect();

    assert!(!served_from_the_manifest_graph(&runs[0]));
    assert!(served_from_the_manifest_graph(&runs[RUNS - 1]));
    for built in &runs {
        assert_eq!(diagnostics_of(built), Vec::<String>::new());
    }
}

#[test]
fn large_source_manifest_hit_serves_a_star_export_barrel_with_its_warning() {
    let repository = repository_with(&[
        ("src/value.ts", "export const value = 1;\n".to_string()),
        ("src/index.ts", "export * from \"./value\";\n".to_string()),
        ("src/app.ts", app_importing("./index")),
    ]);
    let root = repository
        .path()
        .canonicalize()
        .expect("the repository path resolves");

    let runs: Vec<CachedBuildResult> = (0..RUNS).map(|_| build(&root)).collect();

    let cold = diagnostics_of(&runs[0]);
    assert_eq!(
        cold,
        [
            "StarExportInBarrel src/index.ts star export in barrel file prevents symbol-level \
          affected analysis: export * from './value'"
        ]
    );
    assert!(!served_from_the_manifest_graph(&runs[0]));
    assert!(
        served_from_the_manifest_graph(&runs[RUNS - 1]),
        "a warning must not stop the manifest graph cache"
    );
    for (run, built) in runs.iter().enumerate() {
        assert_eq!(diagnostics_of(built), cold, "run {run}");
    }
}
