use filescope_discovery::{DiscoveryError, DiscoveryMode, DiscoveryOptions, SourceSnapshot};
use std::path::PathBuf;

#[test]
fn discovery_mode_default_is_auto() {
    let mode = DiscoveryMode::default();
    assert!(
        matches!(mode, DiscoveryMode::Auto),
        "DiscoveryMode::default() should be Auto"
    );
}

#[test]
fn discovery_options_default() {
    let opts = DiscoveryOptions::default();
    assert!(
        matches!(opts.mode, DiscoveryMode::Auto),
        "default mode should be Auto"
    );
    assert!(opts.base_ref.is_none(), "default base_ref should be None");
    assert!(
        opts.extensions.is_none(),
        "default extensions should be None"
    );
    assert!(opts.exclude.is_empty(), "default exclude should be empty");
}

#[test]
fn source_snapshot_empty() {
    let snap = SourceSnapshot {
        all_files: vec![],
        all_files_relative: vec![],
        changed_files: None,
        listing_ms: 0,
        diff_ms: 0,
        git_index: None,
    };
    assert!(snap.all_files.is_empty());
    assert!(snap.all_files_relative.is_empty());
    assert!(snap.changed_files.is_none());
}

#[test]
fn source_snapshot_with_changed_files() {
    let snap = SourceSnapshot {
        all_files: vec![PathBuf::from("/src/main.rs"), PathBuf::from("/src/lib.rs")],
        all_files_relative: vec!["src/main.rs".to_string(), "src/lib.rs".to_string()],
        changed_files: Some(vec![PathBuf::from("/src/lib.rs")]),
        listing_ms: 0,
        diff_ms: 0,
        git_index: None,
    };
    assert_eq!(snap.all_files.len(), 2);
    let changed = snap.changed_files.expect("changed_files should be Some");
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0], PathBuf::from("/src/lib.rs"));
}

#[test]
fn discovery_error_display_git() {
    let err = DiscoveryError::Git(Box::new(std::io::Error::new(
        std::io::ErrorKind::Other,
        "repo not found",
    )));
    let msg = err.to_string();
    assert!(
        msg.contains("git error"),
        "Git error display should contain 'git error', got: {msg}"
    );
    assert!(
        msg.contains("repo not found"),
        "Git error display should contain cause, got: {msg}"
    );
}

#[test]
fn discovery_error_display_io() {
    let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "file missing");
    let err: DiscoveryError = io_err.into();
    let msg = err.to_string();
    assert!(
        msg.contains("io error"),
        "Io error display should contain 'io error', got: {msg}"
    );
    assert!(
        msg.contains("file missing"),
        "Io error display should contain cause, got: {msg}"
    );
}

#[test]
fn discovery_error_display_invalid_base_ref() {
    let err = DiscoveryError::InvalidBaseRef {
        ref_name: "origin/nonexistent".to_string(),
        reason: "ref not found in remote".to_string(),
    };
    let msg = err.to_string();
    assert!(
        msg.contains("origin/nonexistent"),
        "InvalidBaseRef display should contain ref_name, got: {msg}"
    );
    assert!(
        msg.contains("ref not found in remote"),
        "InvalidBaseRef display should contain reason, got: {msg}"
    );
}
