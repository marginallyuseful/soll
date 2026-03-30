//! Tests for the pnpm pnpm-lock.yaml parser (v6 and v9 formats).

use filescope_lockfile::parser::LockfileParser;
use filescope_lockfile::parsers::pnpm::PnpmLockfileParser;
use filescope_lockfile::types::LockfileFormat;

static V9_FIXTURE: &str = include_str!("fixtures/pnpm-lock-v9.yaml");
static V6_FIXTURE: &str = include_str!("fixtures/pnpm-lock-v6.yaml");

#[test]
fn lockfile_parse_pnpm_v9_format() {
    let parser = PnpmLockfileParser;
    let result = parser.parse(V9_FIXTURE).expect("v9 parse must succeed");
    assert_eq!(result.format, LockfileFormat::Pnpm);
}

#[test]
fn lockfile_parse_pnpm_v9_extracts_packages() {
    let parser = PnpmLockfileParser;
    let result = parser.parse(V9_FIXTURE).unwrap();
    assert!(
        result.packages.contains_key("lodash"),
        "lodash must be present"
    );
    assert!(
        result.packages.contains_key("js-tokens"),
        "js-tokens must be present"
    );
}

#[test]
fn lockfile_parse_pnpm_v9_correct_version() {
    let parser = PnpmLockfileParser;
    let result = parser.parse(V9_FIXTURE).unwrap();
    assert_eq!(result.packages["lodash"].version, "4.17.21");
}

#[test]
fn lockfile_parse_pnpm_v9_integrity_extracted() {
    let parser = PnpmLockfileParser;
    let result = parser.parse(V9_FIXTURE).unwrap();
    let lodash = &result.packages["lodash"];
    assert!(
        lodash
            .integrity
            .as_deref()
            .unwrap_or("")
            .starts_with("sha512-"),
        "integrity must be a sha512 hash"
    );
}

#[test]
fn lockfile_parse_pnpm_v6_format() {
    let parser = PnpmLockfileParser;
    let result = parser.parse(V6_FIXTURE).expect("v6 parse must succeed");
    assert_eq!(result.format, LockfileFormat::Pnpm);
}

#[test]
fn lockfile_parse_pnpm_v6_extracts_packages() {
    let parser = PnpmLockfileParser;
    let result = parser.parse(V6_FIXTURE).unwrap();
    assert!(
        result.packages.contains_key("lodash"),
        "lodash must be present"
    );
    assert!(
        result.packages.contains_key("react"),
        "react must be present"
    );
    assert!(
        result.packages.contains_key("typescript"),
        "typescript must be present"
    );
}

#[test]
fn lockfile_parse_pnpm_v6_correct_version() {
    let parser = PnpmLockfileParser;
    let result = parser.parse(V6_FIXTURE).unwrap();
    assert_eq!(result.packages["lodash"].version, "4.17.21");
    assert_eq!(result.packages["typescript"].version, "5.6.3");
}

#[test]
fn lockfile_parse_pnpm_v6_workspace_packages_filtered() {
    // Packages with type: directory are workspace packages — must be excluded.
    let parser = PnpmLockfileParser;
    let result = parser.parse(V6_FIXTURE).unwrap();
    assert!(
        !result.packages.contains_key("workspace-pkg"),
        "workspace package must be filtered"
    );
}

#[test]
fn lockfile_parse_pnpm_invalid_yaml_returns_error() {
    let parser = PnpmLockfileParser;
    let result = parser.parse("{ not: [valid: yaml");
    assert!(result.is_err());
}
