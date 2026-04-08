use filescope_discovery::{DiscoveryOptions, ExplicitSources, SourceDiscovery};
use std::path::{Path, PathBuf};

#[test]
fn explicit_returns_all_files() {
    let files = vec![
        PathBuf::from("/project/src/main.ts"),
        PathBuf::from("/project/src/utils.ts"),
    ];
    let mut sources = ExplicitSources::new(files.clone());
    let snapshot = sources
        .discover(Path::new("/project"), &DiscoveryOptions::default())
        .unwrap();
    assert_eq!(snapshot.all_files, files);
}

#[test]
fn explicit_no_changed_by_default() {
    let mut sources = ExplicitSources::new(vec![PathBuf::from("/project/src/main.ts")]);
    let snapshot = sources
        .discover(Path::new("/project"), &DiscoveryOptions::default())
        .unwrap();
    assert!(
        snapshot.changed_files.is_none(),
        "changed_files should be None by default"
    );
}

#[test]
fn explicit_with_changed_files() {
    let mut sources = ExplicitSources::new(vec![
        PathBuf::from("/project/src/main.ts"),
        PathBuf::from("/project/src/utils.ts"),
    ])
    .with_changed(vec![PathBuf::from("/project/src/utils.ts")]);

    let snapshot = sources
        .discover(Path::new("/project"), &DiscoveryOptions::default())
        .unwrap();

    let changed = snapshot
        .changed_files
        .expect("changed_files should be Some");
    assert_eq!(changed, vec![PathBuf::from("/project/src/utils.ts")]);
}

#[test]
fn explicit_filters_by_extension() {
    let files = vec![
        PathBuf::from("/project/src/main.ts"),
        PathBuf::from("/project/src/lib.rs"),
        PathBuf::from("/project/src/app.tsx"),
    ];
    let mut sources = ExplicitSources::new(files);
    let options = DiscoveryOptions {
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let snapshot = sources.discover(Path::new("/project"), &options).unwrap();
    assert_eq!(
        snapshot.all_files,
        vec![PathBuf::from("/project/src/main.ts")]
    );
}

#[test]
fn explicit_filters_by_exclude() {
    let files = vec![
        PathBuf::from("/project/src/main.ts"),
        PathBuf::from("/project/vendor/dep.ts"),
    ];
    let mut sources = ExplicitSources::new(files);
    let options = DiscoveryOptions {
        exclude: vec!["vendor/".into()],
        ..Default::default()
    };
    let snapshot = sources.discover(Path::new("/project"), &options).unwrap();
    assert_eq!(
        snapshot.all_files,
        vec![PathBuf::from("/project/src/main.ts")]
    );
}

#[test]
fn explicit_filters_applied_to_changed() {
    let files = vec![
        PathBuf::from("/project/src/main.ts"),
        PathBuf::from("/project/src/lib.rs"),
    ];
    let changed = vec![
        PathBuf::from("/project/src/main.ts"),
        PathBuf::from("/project/src/lib.rs"),
    ];
    let mut sources = ExplicitSources::new(files).with_changed(changed);
    let options = DiscoveryOptions {
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let snapshot = sources.discover(Path::new("/project"), &options).unwrap();

    assert_eq!(
        snapshot.all_files,
        vec![PathBuf::from("/project/src/main.ts")]
    );
    let changed = snapshot
        .changed_files
        .expect("changed_files should be Some");
    assert_eq!(changed, vec![PathBuf::from("/project/src/main.ts")]);
}
