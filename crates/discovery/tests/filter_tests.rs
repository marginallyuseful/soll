use filescope_discovery::DiscoveryOptions;
use std::path::{Path, PathBuf};

// The filter module is pub(crate), so we test it indirectly through
// ExplicitSources. For unit-level coverage we use a helper that calls
// the same logic path.

/// Helper: apply filters via ExplicitSources to test filter behavior.
fn apply_via_explicit(
    files: Vec<PathBuf>,
    root: &Path,
    options: &DiscoveryOptions,
) -> Vec<PathBuf> {
    use filescope_discovery::{ExplicitSources, SourceDiscovery};
    let mut sources = ExplicitSources::new(files);
    sources.discover(root, options).unwrap().all_files
}

#[test]
fn filter_by_extensions_keeps_matching() {
    let files = vec![
        PathBuf::from("/root/a.ts"),
        PathBuf::from("/root/b.tsx"),
        PathBuf::from("/root/c.rs"),
    ];
    let options = DiscoveryOptions {
        extensions: Some(vec!["ts".into(), "tsx".into()]),
        ..Default::default()
    };
    let result = apply_via_explicit(files, Path::new("/root"), &options);
    assert_eq!(
        result,
        vec![PathBuf::from("/root/a.ts"), PathBuf::from("/root/b.tsx")]
    );
}

#[test]
fn filter_by_extensions_drops_non_matching() {
    let files = vec![PathBuf::from("/root/a.rs"), PathBuf::from("/root/b.rs")];
    let options = DiscoveryOptions {
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let result = apply_via_explicit(files, Path::new("/root"), &options);
    assert!(result.is_empty(), "all .rs files should be dropped");
}

#[test]
fn filter_by_extensions_case_insensitive() {
    let files = vec![PathBuf::from("/root/a.TS"), PathBuf::from("/root/b.Ts")];
    let options = DiscoveryOptions {
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let result = apply_via_explicit(files, Path::new("/root"), &options);
    assert_eq!(
        result.len(),
        2,
        "case-insensitive matching should keep both"
    );
}

#[test]
fn filter_by_extensions_no_extension_dropped() {
    let files = vec![PathBuf::from("/root/Makefile"), PathBuf::from("/root/a.ts")];
    let options = DiscoveryOptions {
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let result = apply_via_explicit(files, Path::new("/root"), &options);
    assert_eq!(
        result,
        vec![PathBuf::from("/root/a.ts")],
        "file without extension should be dropped"
    );
}

#[test]
fn filter_by_excludes_drops_matching_prefix() {
    let files = vec![
        PathBuf::from("/root/vendor/foo.ts"),
        PathBuf::from("/root/src/bar.ts"),
    ];
    let options = DiscoveryOptions {
        exclude: vec!["vendor/".into()],
        ..Default::default()
    };
    let result = apply_via_explicit(files, Path::new("/root"), &options);
    assert_eq!(result, vec![PathBuf::from("/root/src/bar.ts")]);
}

#[test]
fn filter_by_excludes_keeps_non_matching() {
    let files = vec![
        PathBuf::from("/root/src/foo.ts"),
        PathBuf::from("/root/lib/bar.ts"),
    ];
    let options = DiscoveryOptions {
        exclude: vec!["vendor/".into()],
        ..Default::default()
    };
    let result = apply_via_explicit(files, Path::new("/root"), &options);
    assert_eq!(result.len(), 2, "no files should be excluded");
}

#[test]
fn apply_filters_combines_both() {
    let files = vec![
        PathBuf::from("/root/src/main.ts"),
        PathBuf::from("/root/src/lib.rs"),
        PathBuf::from("/root/vendor/dep.ts"),
    ];
    let options = DiscoveryOptions {
        extensions: Some(vec!["ts".into()]),
        exclude: vec!["vendor/".into()],
        ..Default::default()
    };
    let result = apply_via_explicit(files, Path::new("/root"), &options);
    assert_eq!(
        result,
        vec![PathBuf::from("/root/src/main.ts")],
        "should keep only .ts files not under vendor/"
    );
}

#[test]
fn apply_filters_noop_when_no_filters() {
    let files = vec![
        PathBuf::from("/root/a.ts"),
        PathBuf::from("/root/b.rs"),
        PathBuf::from("/root/Makefile"),
    ];
    let options = DiscoveryOptions::default();
    let result = apply_via_explicit(files.clone(), Path::new("/root"), &options);
    assert_eq!(
        result, files,
        "all files should pass through with no filters"
    );
}
