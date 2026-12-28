use std::collections::HashSet;

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::diff::diff_lockfiles;
use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::bun::BunLockfileParser;
use soll_lockfile::parsers::npm::NpmLockfileParser;
use soll_lockfile::parsers::yarn_berry::YarnBerryParser;
use soll_lockfile::parsers::yarn_classic::YarnClassicParser;

fn changed(parser: &dyn LockfileParser, old: &str, new: &str) -> HashSet<String> {
    let old = compute_composite_hashes(&parser.parse(old).unwrap());
    let new = compute_composite_hashes(&parser.parse(new).unwrap());
    diff_lockfiles(&old, &new)
}

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn npm_v3(nested: &str, bar: &str) -> String {
    format!(
        r#"{{"lockfileVersion": 3, "packages": {{"": {{}},
        "node_modules/foo": {{"version": "1.0.0", "integrity": "sha512-top"}},
        "node_modules/a/node_modules/foo": {{"version": "2.0.0", "integrity": "{nested}"}},
        "node_modules/bar": {{"version": "1.0.0", "integrity": "{bar}"}}}}}}"#
    )
}

fn npm_v1(top: &str, bar: &str) -> String {
    format!(
        r#"{{"lockfileVersion": 1, "dependencies": {{
        "foo": {{"version": "1.0.0", "integrity": "{top}"}},
        "holder": {{"version": "1.0.0", "dependencies": {{"foo": {{"version": "2.0.0", "integrity": "sha512-nested"}}}}}},
        "bar": {{"version": "1.0.0", "integrity": "{bar}"}}}}}}"#
    )
}

fn bun(nested: &str, bar: &str) -> String {
    format!(
        r#"{{"lockfileVersion": 0, "packages": {{
        "foo": ["foo@1.0.0", "", {{}}, "sha512-top"],
        "a/foo": ["foo@2.0.0", "", {{}}, "{nested}"],
        "bar": ["bar@1.0.0", "", {{}}, "{bar}"]}}}}"#
    )
}

fn yarn_classic(second: &str, bar: &str) -> String {
    format!(
        "# yarn lockfile v1\n\nbar@^1.0.0:\n  version \"{bar}\"\n  integrity sha512-bar\n\nfoo@^1.0.0:\n  version \"1.0.0\"\n  integrity sha512-first\n\nfoo@^2.0.0:\n  version \"{second}\"\n  integrity sha512-second{second}\n"
    )
}

fn yarn_berry(second: &str, bar: &str) -> String {
    format!(
        "__metadata:\n  version: 6\n\n\"bar@npm:^1.0.0\":\n  version: {bar}\n  checksum: bar{bar}\n\n\"foo@npm:^1.0.0\":\n  version: 1.0.0\n  checksum: first\n\n\"foo@npm:^2.0.0\":\n  version: {second}\n  checksum: second{second}\n"
    )
}

#[test]
fn npm_v3_nested_copy_of_a_name_changes_with_another_package() {
    let got = changed(
        &NpmLockfileParser,
        &npm_v3("sha512-n1", "sha512-b1"),
        &npm_v3("sha512-n2", "sha512-b2"),
    );
    assert_eq!(got, set(&["foo", "bar"]));
}

#[test]
fn npm_v1_top_level_copy_of_a_name_changes_with_another_package() {
    let got = changed(
        &NpmLockfileParser,
        &npm_v1("sha512-t1", "sha512-b1"),
        &npm_v1("sha512-t2", "sha512-b2"),
    );
    assert_eq!(got, set(&["foo", "bar"]));
}

#[test]
fn bun_nested_copy_of_a_name_changes_with_another_package() {
    let got = changed(
        &BunLockfileParser,
        &bun("sha512-n1", "sha512-b1"),
        &bun("sha512-n2", "sha512-b2"),
    );
    assert_eq!(got, set(&["foo", "bar"]));
}

#[test]
fn yarn_classic_second_version_of_a_name_changes_with_another_package() {
    let got = changed(
        &YarnClassicParser,
        &yarn_classic("2.0.0", "1.0.0"),
        &yarn_classic("2.1.0", "1.0.1"),
    );
    assert_eq!(got, set(&["foo", "bar"]));
}

#[test]
fn yarn_berry_second_version_of_a_name_changes_with_another_package() {
    let got = changed(
        &YarnBerryParser,
        &yarn_berry("2.0.0", "1.0.0"),
        &yarn_berry("2.1.0", "1.0.1"),
    );
    assert_eq!(got, set(&["foo", "bar"]));
}
