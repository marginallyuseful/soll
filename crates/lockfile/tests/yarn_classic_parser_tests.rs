//! Tests for the yarn classic v1 lockfile parser.

use filescope_lockfile::parser::LockfileParser;
use filescope_lockfile::parsers::yarn_classic::YarnClassicParser;
use filescope_lockfile::types::LockfileFormat;

static FIXTURE: &str = include_str!("fixtures/yarn-v1.lock");

#[test]
fn lockfile_parse_yarn_classic_format() {
    let parser = YarnClassicParser;
    let result = parser.parse(FIXTURE).expect("yarn v1 parse must succeed");
    assert_eq!(result.format, LockfileFormat::YarnClassic);
}

#[test]
fn lockfile_parse_yarn_classic_extracts_packages() {
    let parser = YarnClassicParser;
    let result = parser.parse(FIXTURE).unwrap();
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
fn lockfile_parse_yarn_classic_correct_version() {
    let parser = YarnClassicParser;
    let result = parser.parse(FIXTURE).unwrap();
    assert_eq!(result.packages["lodash"].version, "4.17.21");
    assert_eq!(result.packages["react"].version, "18.3.0");
    assert_eq!(result.packages["js-tokens"].version, "4.0.0");
}

#[test]
fn lockfile_parse_yarn_classic_integrity_extracted() {
    let parser = YarnClassicParser;
    let result = parser.parse(FIXTURE).unwrap();
    let lodash = &result.packages["lodash"];
    assert!(
        lodash
            .integrity
            .as_deref()
            .unwrap_or("")
            .starts_with("sha512-"),
        "integrity must start with sha512-"
    );
}

#[test]
fn lockfile_parse_yarn_classic_dependencies() {
    // react depends on loose-envify.
    let parser = YarnClassicParser;
    let result = parser.parse(FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("loose-envify"),
        "react must have loose-envify dep"
    );
}

#[test]
fn lockfile_parse_yarn_classic_scoped_package() {
    // Scoped packages (@scope/pkg) must be correctly parsed.
    let parser = YarnClassicParser;
    let result = parser.parse(FIXTURE).unwrap();
    // The fixture has two entries for @scope/pkg at different versions.
    // Both should be present with their version keys.
    let has_scope_pkg = result.packages.keys().any(|k| k.contains("@scope/pkg"));
    assert!(has_scope_pkg, "@scope/pkg entries must be present");
}

#[test]
fn lockfile_parse_yarn_classic_multi_range_key_deduplicated() {
    // Multi-range keys (e.g. "lodash@^4.17.20, lodash@^4.17.21") should produce
    // one entry per resolved version, not one per range.
    let parser = YarnClassicParser;
    let result = parser.parse(FIXTURE).unwrap();
    // lodash appears as two ranges but resolves to a single version 4.17.21.
    assert_eq!(result.packages["lodash"].version, "4.17.21");
}

#[test]
fn lockfile_parse_yarn_classic_empty_input() {
    // An empty or comment-only file produces an empty package map.
    let parser = YarnClassicParser;
    let result = parser.parse("# yarn lockfile v1\n").unwrap();
    assert!(result.packages.is_empty());
}
