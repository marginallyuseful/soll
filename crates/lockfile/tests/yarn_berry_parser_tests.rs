//! Tests for the yarn berry (v2+) lockfile parser.

use filescope_lockfile::parser::LockfileParser;
use filescope_lockfile::parsers::yarn_berry::{is_berry, YarnBerryParser};
use filescope_lockfile::types::LockfileFormat;

static FIXTURE: &str = include_str!("fixtures/yarn-berry.lock");
static V1_FIXTURE: &str = include_str!("fixtures/yarn-v1.lock");

#[test]
fn lockfile_parse_yarn_berry_is_berry_detection() {
    assert!(is_berry(FIXTURE), "berry file must be detected as berry");
    assert!(
        !is_berry(V1_FIXTURE),
        "v1 file must not be detected as berry"
    );
}

#[test]
fn lockfile_parse_yarn_berry_format() {
    let parser = YarnBerryParser;
    let result = parser.parse(FIXTURE).expect("berry parse must succeed");
    assert_eq!(result.format, LockfileFormat::YarnBerry);
}

#[test]
fn lockfile_parse_yarn_berry_extracts_packages() {
    let parser = YarnBerryParser;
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
fn lockfile_parse_yarn_berry_correct_version() {
    let parser = YarnBerryParser;
    let result = parser.parse(FIXTURE).unwrap();
    assert_eq!(result.packages["lodash"].version, "4.17.21");
    assert_eq!(result.packages["react"].version, "18.3.0");
}

#[test]
fn lockfile_parse_yarn_berry_checksum_as_integrity() {
    // Berry uses `checksum` instead of `integrity` — it should be captured.
    let parser = YarnBerryParser;
    let result = parser.parse(FIXTURE).unwrap();
    let lodash = &result.packages["lodash"];
    assert!(
        lodash.integrity.is_some(),
        "checksum must be captured as integrity"
    );
}

#[test]
fn lockfile_parse_yarn_berry_dependencies() {
    let parser = YarnBerryParser;
    let result = parser.parse(FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("loose-envify"),
        "react must depend on loose-envify"
    );
}

#[test]
fn lockfile_parse_yarn_berry_peer_deps() {
    let parser = YarnBerryParser;
    let result = parser.parse(FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("react-dom"),
        "react peer dep react-dom must be in resolved_deps"
    );
}

#[test]
fn lockfile_parse_yarn_berry_scoped_package() {
    let parser = YarnBerryParser;
    let result = parser.parse(FIXTURE).unwrap();
    let has_scope_pkg = result.packages.keys().any(|k| k.contains("@scope/pkg"));
    assert!(has_scope_pkg, "@scope/pkg must be present");
}

#[test]
fn lockfile_parse_yarn_berry_metadata_not_a_package() {
    // __metadata must NOT appear as a package entry.
    let parser = YarnBerryParser;
    let result = parser.parse(FIXTURE).unwrap();
    assert!(
        !result.packages.contains_key("__metadata"),
        "__metadata must not be a package"
    );
}
