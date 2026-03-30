//! Tests for LockfileParser trait dispatch and detect_format function.

use std::path::Path;

use filescope_lockfile::parser::{detect_format, parser_for_path};
use filescope_lockfile::types::LockfileFormat;

#[test]
fn lockfile_parser_dispatch_npm_recognized() {
    // package-lock.json must return a parser.
    let path = Path::new("package-lock.json");
    assert!(parser_for_path(path).is_some());
}

#[test]
fn lockfile_parser_dispatch_pnpm_recognized() {
    // pnpm-lock.yaml must return a parser.
    let path = Path::new("pnpm-lock.yaml");
    assert!(parser_for_path(path).is_some());
}

#[test]
fn lockfile_parser_dispatch_yarn_recognized() {
    // yarn.lock must return a parser (classic by default — berry detected inside parser).
    let path = Path::new("yarn.lock");
    assert!(parser_for_path(path).is_some());
}

#[test]
fn lockfile_parser_dispatch_bun_recognized() {
    // bun.lock must return a parser.
    let path = Path::new("bun.lock");
    assert!(parser_for_path(path).is_some());
}

#[test]
fn lockfile_parser_dispatch_unknown_returns_none() {
    // Unrecognised filenames return None rather than an error.
    let path = Path::new("Cargo.lock");
    assert!(parser_for_path(path).is_none());

    let path2 = Path::new("package.json");
    assert!(parser_for_path(path2).is_none());
}

#[test]
fn lockfile_parser_dispatch_detect_format_npm() {
    let path = Path::new("package-lock.json");
    assert_eq!(detect_format(path), Some(LockfileFormat::Npm));
}

#[test]
fn lockfile_parser_dispatch_detect_format_pnpm() {
    let path = Path::new("pnpm-lock.yaml");
    assert_eq!(detect_format(path), Some(LockfileFormat::Pnpm));
}

#[test]
fn lockfile_parser_dispatch_detect_format_yarn_classic_default() {
    // yarn.lock defaults to YarnClassic — berry is probed inside the parser.
    let path = Path::new("yarn.lock");
    assert_eq!(detect_format(path), Some(LockfileFormat::YarnClassic));
}

#[test]
fn lockfile_parser_dispatch_detect_format_bun() {
    let path = Path::new("bun.lock");
    assert_eq!(detect_format(path), Some(LockfileFormat::Bun));
}

#[test]
fn lockfile_parser_dispatch_detect_format_unknown_none() {
    assert_eq!(detect_format(Path::new("Cargo.lock")), None);
    assert_eq!(detect_format(Path::new("package.json")), None);
    assert_eq!(detect_format(Path::new("requirements.txt")), None);
}

#[test]
fn lockfile_parser_dispatch_detect_format_with_directory_prefix() {
    // detect_format uses only the filename component, not the full path.
    let path = Path::new("some/nested/dir/pnpm-lock.yaml");
    assert_eq!(detect_format(path), Some(LockfileFormat::Pnpm));
}
