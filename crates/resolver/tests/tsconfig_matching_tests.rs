//! Tests for tsconfig path pattern matching and candidate resolution.

use std::path::{Path, PathBuf};

use soll_resolver::tsconfig::TsconfigPaths;

fn make_config(base_url: &str, paths: Vec<(&str, Vec<&str>)>) -> TsconfigPaths {
    TsconfigPaths {
        tsconfig_path: PathBuf::from("/repo/tsconfig.json"),
        base_url: PathBuf::from(base_url),
        paths: paths
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.into_iter().map(String::from).collect()))
            .collect(),
    }
}

#[test]
fn tsconfig_matching_wildcard_match() {
    let config = make_config("/repo", vec![("@app/*", vec!["./src/*"])]);
    let candidates = config.resolve_candidates("@app/utils/string");
    assert_eq!(candidates, vec![Path::new("/repo/src/utils/string")]);
}

#[test]
fn tsconfig_matching_exact_match() {
    let config = make_config("/repo", vec![("@app/config", vec!["./src/config/index"])]);
    let candidates = config.resolve_candidates("@app/config");
    assert_eq!(candidates, vec![Path::new("/repo/src/config/index")]);
}

#[test]
fn tsconfig_matching_no_match_returns_empty() {
    let config = make_config("/repo", vec![("@app/*", vec!["./src/*"])]);
    let candidates = config.resolve_candidates("lodash");
    assert!(candidates.is_empty());
}

#[test]
fn tsconfig_matching_multiple_candidates() {
    let config = make_config("/repo", vec![("@app/*", vec!["./src/*", "./lib/*"])]);
    let candidates = config.resolve_candidates("@app/utils");
    assert_eq!(
        candidates,
        vec![Path::new("/repo/src/utils"), Path::new("/repo/lib/utils")]
    );
}

#[test]
fn tsconfig_matching_longest_pattern_wins() {
    let config = make_config(
        "/repo",
        vec![
            ("@app/*", vec!["./src/*"]),
            ("@app/utils/*", vec!["./src/utils/*"]),
        ],
    );
    // "@app/utils/*" is longer and should match first.
    let candidates = config.resolve_candidates("@app/utils/string");
    assert_eq!(candidates, vec![Path::new("/repo/src/utils/string")]);
}

#[test]
fn tsconfig_matching_exact_pattern_priority_over_wildcard() {
    let config = make_config(
        "/repo",
        vec![
            ("@app/*", vec!["./src/*"]),
            ("@app/config", vec!["./src/config/index"]),
        ],
    );
    // Exact match wins over wildcard even if wildcard is longer.
    let candidates = config.resolve_candidates("@app/config");
    assert_eq!(candidates, vec![Path::new("/repo/src/config/index")]);
}

#[test]
fn tsconfig_matching_resolves_relative_to_base_url() {
    let config = make_config("/repo/src", vec![("@/*", vec!["./*"])]);
    let candidates = config.resolve_candidates("@/components/button");
    assert_eq!(candidates, vec![Path::new("/repo/src/components/button")]);
}

#[test]
fn tsconfig_matching_dot_slash_prefix_stripped() {
    let config = make_config("/repo", vec![("@/*", vec!["./src/*"])]);
    let candidates = config.resolve_candidates("@/lib/foo");
    assert_eq!(candidates, vec![Path::new("/repo/src/lib/foo")]);
}

#[test]
fn tsconfig_matching_wildcard_captures_everything_after_prefix() {
    let config = make_config("/repo", vec![("@/*", vec!["./src/*"])]);
    let candidates = config.resolve_candidates("@/deeply/nested/path/to/file");
    assert_eq!(
        candidates,
        vec![Path::new("/repo/src/deeply/nested/path/to/file")]
    );
}

#[test]
fn tsconfig_matching_pattern_without_star_does_not_match_extensions() {
    let config = make_config("/repo", vec![("@app/config", vec!["./src/config/index"])]);
    // Should not match — specifier has extra characters after the pattern.
    let candidates = config.resolve_candidates("@app/config/extra");
    assert!(candidates.is_empty());
}

/// Kills mutant: replace `-` with `+` in `match_paths_pattern` (line 94).
/// Pattern with a non-empty suffix after `*` must capture only the middle portion.
#[test]
fn tsconfig_matching_wildcard_with_suffix() {
    let config = make_config("/repo", vec![("@app/*.module", vec!["./src/*.module"])]);
    let candidates = config.resolve_candidates("@app/users.module");
    assert_eq!(candidates, vec![Path::new("/repo/src/users.module")]);

    // Should not match — suffix doesn't match.
    let no_match = config.resolve_candidates("@app/users.service");
    assert!(no_match.is_empty());
}
