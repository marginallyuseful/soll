use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::npm::NpmLockfileParser;

fn composite_hash_of(content: &str, package: &str) -> String {
    let parsed = NpmLockfileParser.parse(content).unwrap();
    compute_composite_hashes(&parsed)[package].to_string()
}

fn v3_lockfile(entries: &[(&str, &str)]) -> String {
    let body: Vec<String> = entries
        .iter()
        .map(|(key, version)| format!(r#""{key}": {{"version": "{version}"}}"#))
        .collect();
    format!(
        r#"{{"lockfileVersion": 3, "packages": {{"": {{}}, {}}}}}"#,
        body.join(", ")
    )
}

fn v1_lockfile(top_level_first: bool) -> String {
    let nested_holder =
        r#""holder": {"version": "1.0.0", "dependencies": {"shared": {"version": "2.0.0"}}}"#;
    let top_level = r#""shared": {"version": "1.0.0"}"#;
    let body = if top_level_first {
        format!("{top_level}, {nested_holder}")
    } else {
        format!("{nested_holder}, {top_level}")
    };
    format!(r#"{{"lockfileVersion": 1, "dependencies": {{{body}}}}}"#)
}

#[test]
fn npm_v3_composite_hash_is_independent_of_packages_key_order() {
    let hoisted = ("node_modules/shared", "1.0.0");
    let nested = ("node_modules/holder/node_modules/shared", "2.0.0");

    let hoisted_first = v3_lockfile(&[hoisted, nested]);
    let nested_first = v3_lockfile(&[nested, hoisted]);

    assert_eq!(
        composite_hash_of(&hoisted_first, "shared"),
        composite_hash_of(&nested_first, "shared")
    );
}

#[test]
fn npm_v3_duplicate_package_name_resolves_the_same_in_any_key_order() {
    let hoisted = ("node_modules/shared", "1.0.0");
    let nested = ("node_modules/holder/node_modules/shared", "2.0.0");

    let from_hoisted_first = NpmLockfileParser
        .parse(&v3_lockfile(&[hoisted, nested]))
        .unwrap();
    let from_nested_first = NpmLockfileParser
        .parse(&v3_lockfile(&[nested, hoisted]))
        .unwrap();

    assert_eq!(
        from_hoisted_first.packages["shared"],
        from_nested_first.packages["shared"]
    );
}

#[test]
fn npm_v1_duplicate_package_name_resolves_the_same_in_any_key_order() {
    let from_top_level_first = NpmLockfileParser.parse(&v1_lockfile(true)).unwrap();
    let from_holder_first = NpmLockfileParser.parse(&v1_lockfile(false)).unwrap();

    assert_eq!(
        from_top_level_first.packages["shared"],
        from_holder_first.packages["shared"]
    );
}
