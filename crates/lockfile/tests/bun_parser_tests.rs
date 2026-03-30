//! Tests for the bun bun.lock parser (JSONC array-based format).

use filescope_lockfile::parser::LockfileParser;
use filescope_lockfile::parsers::bun::BunLockfileParser;
use filescope_lockfile::types::LockfileFormat;

static FIXTURE: &str = include_str!("fixtures/bun.lock");

#[test]
fn lockfile_parse_bun_format() {
    let parser = BunLockfileParser;
    let result = parser.parse(FIXTURE).expect("bun parse must succeed");
    assert_eq!(result.format, LockfileFormat::Bun);
}

#[test]
fn lockfile_parse_bun_extracts_packages() {
    let parser = BunLockfileParser;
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
fn lockfile_parse_bun_correct_version() {
    let parser = BunLockfileParser;
    let result = parser.parse(FIXTURE).unwrap();
    assert_eq!(result.packages["lodash"].version, "4.17.21");
    assert_eq!(result.packages["react"].version, "18.3.0");
    assert_eq!(result.packages["js-tokens"].version, "4.0.0");
}

#[test]
fn lockfile_parse_bun_integrity_extracted() {
    let parser = BunLockfileParser;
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
fn lockfile_parse_bun_dependencies() {
    let parser = BunLockfileParser;
    let result = parser.parse(FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("loose-envify"),
        "react must depend on loose-envify"
    );
}

#[test]
fn lockfile_parse_bun_peer_deps() {
    let parser = BunLockfileParser;
    let result = parser.parse(FIXTURE).unwrap();
    let react = &result.packages["react"];
    assert!(
        react.resolved_deps.contains_key("react-dom"),
        "react peerDependency react-dom must be in resolved_deps"
    );
}

#[test]
fn lockfile_parse_bun_scoped_package() {
    let parser = BunLockfileParser;
    let result = parser.parse(FIXTURE).unwrap();
    let has_scope = result.packages.keys().any(|k| k.contains("@scope/pkg"));
    assert!(has_scope, "@scope/pkg must be present");
}

#[test]
fn lockfile_parse_bun_strips_jsonc_comments() {
    // JSONC comments at the top of the file must be stripped before parsing.
    let jsonc = r#"// this is a comment
/* multi
   line */
{
  "lockfileVersion": 0,
  "packages": {
    "foo": ["foo@1.0.0", "", {}, "sha512-foo=="]
  }
}
"#;
    let parser = BunLockfileParser;
    let result = parser.parse(jsonc).expect("JSONC with comments must parse");
    assert!(result.packages.contains_key("foo"));
}
