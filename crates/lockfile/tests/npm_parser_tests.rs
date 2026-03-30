//! Tests for the npm package-lock.json parser (v1 and v2/v3 formats).

use filescope_lockfile::parser::LockfileParser;
use filescope_lockfile::parsers::npm::NpmLockfileParser;
use filescope_lockfile::types::LockfileFormat;

static V2_FIXTURE: &str = include_str!("fixtures/package-lock-v2.json");
static V1_FIXTURE: &str = include_str!("fixtures/package-lock-v1.json");

#[test]
fn lockfile_parse_npm_v2_format() {
    let parser = NpmLockfileParser;
    let result = parser.parse(V2_FIXTURE).expect("v2 parse must succeed");
    assert_eq!(result.format, LockfileFormat::Npm);
}

#[test]
fn lockfile_parse_npm_v2_extracts_packages() {
    let parser = NpmLockfileParser;
    let result = parser.parse(V2_FIXTURE).unwrap();
    // The empty root entry ("") is skipped; only real packages are included.
    assert!(
        result.packages.contains_key("lodash"),
        "lodash must be present"
    );
    assert!(
        result.packages.contains_key("react"),
        "react must be present"
    );
    assert!(
        result.packages.contains_key("loose-envify"),
        "loose-envify must be present"
    );
    assert!(
        result.packages.contains_key("js-tokens"),
        "js-tokens must be present"
    );
}

#[test]
fn lockfile_parse_npm_v2_workspace_links_filtered() {
    // Entries with "link": true must be excluded (workspace packages).
    let parser = NpmLockfileParser;
    let result = parser.parse(V2_FIXTURE).unwrap();
    assert!(
        !result.packages.contains_key("my-workspace"),
        "workspace link must be filtered"
    );
}

#[test]
fn lockfile_parse_npm_v2_correct_version() {
    let parser = NpmLockfileParser;
    let result = parser.parse(V2_FIXTURE).unwrap();
    assert_eq!(result.packages["lodash"].version, "4.17.21");
    assert_eq!(result.packages["react"].version, "18.3.0");
}

#[test]
fn lockfile_parse_npm_v2_correct_integrity() {
    let parser = NpmLockfileParser;
    let result = parser.parse(V2_FIXTURE).unwrap();
    let lodash = &result.packages["lodash"];
    assert!(lodash
        .integrity
        .as_deref()
        .unwrap_or("")
        .starts_with("sha512-"));
}

#[test]
fn lockfile_parse_npm_v2_resolved_deps() {
    // react depends on loose-envify (from dependencies key).
    let parser = NpmLockfileParser;
    let result = parser.parse(V2_FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("loose-envify"),
        "react must have loose-envify as resolved dep"
    );
}

#[test]
fn lockfile_parse_npm_v2_peer_deps() {
    // react's peerDependencies must also be in resolved_deps.
    let parser = NpmLockfileParser;
    let result = parser.parse(V2_FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("react-dom"),
        "react peerDependency react-dom must be in resolved_deps"
    );
}

#[test]
fn lockfile_parse_npm_v1_format() {
    let parser = NpmLockfileParser;
    let result = parser.parse(V1_FIXTURE).expect("v1 parse must succeed");
    assert_eq!(result.format, LockfileFormat::Npm);
}

#[test]
fn lockfile_parse_npm_v1_extracts_packages() {
    let parser = NpmLockfileParser;
    let result = parser.parse(V1_FIXTURE).unwrap();
    assert!(result.packages.contains_key("lodash"));
    assert!(result.packages.contains_key("react"));
    assert!(result.packages.contains_key("loose-envify"));
}

#[test]
fn lockfile_parse_npm_v1_correct_version() {
    let parser = NpmLockfileParser;
    let result = parser.parse(V1_FIXTURE).unwrap();
    assert_eq!(result.packages["react"].version, "18.2.0");
}

#[test]
fn lockfile_parse_npm_v1_requires_as_resolved_deps() {
    // In v1, the "requires" object maps to resolved_deps.
    let parser = NpmLockfileParser;
    let result = parser.parse(V1_FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("loose-envify"),
        "react v1 requires loose-envify"
    );
}

#[test]
fn lockfile_parse_npm_invalid_json_returns_error() {
    let parser = NpmLockfileParser;
    let result = parser.parse("{ not valid json !!!");
    assert!(result.is_err());
}
