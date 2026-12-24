mod common;

use common::*;

#[test]
fn package_listed_in_types_selects_every_file_of_the_importer() {
    let tsconfig = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    assert!(selects_all("vitest", Some(tsconfig)));
}

#[test]
fn tsconfig_with_comments_and_trailing_commas_is_read() {
    let tsconfig = "{\n  // test globals\n  \"compilerOptions\": {\n    /* list */\n    \"types\": [\n      \"vitest/globals\", // runner\n    ],\n  },\n}\n";
    assert!(selects_all("vitest", Some(tsconfig)));
}

#[test]
fn comment_markers_inside_strings_do_not_hide_the_types() {
    let tsconfig = r#"{"compilerOptions":{"baseUrl":"http://x//y","types":["vitest/globals"]}}"#;
    assert!(selects_all("vitest", Some(tsconfig)));
}

#[test]
fn scoped_package_with_a_subpath_in_types_is_matched() {
    let tsconfig = r#"{"compilerOptions":{"types":["@testing-library/jest-dom/vitest"]}}"#;
    assert!(selects_all("@testing-library/jest-dom", Some(tsconfig)));
}

#[test]
fn package_not_listed_in_types_selects_by_name_only() {
    let tsconfig = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    assert!(!selects_all("left-pad", Some(tsconfig)));
}

#[test]
fn empty_types_list_selects_by_name_only() {
    let tsconfig = r#"{"compilerOptions":{"types":[]}}"#;
    assert!(!selects_all("vitest", Some(tsconfig)));
}

#[test]
fn tsconfig_without_a_types_list_selects_by_name_only() {
    let tsconfig = r#"{"compilerOptions":{"strict":true}}"#;
    assert!(!selects_all("vitest", Some(tsconfig)));
}

#[test]
fn types_name_without_a_scope_matches_the_types_package() {
    let tsconfig = r#"{"compilerOptions":{"types":["node"]}}"#;
    assert!(selects_all("node", Some(tsconfig)));
}

#[test]
fn unparsable_tsconfig_selects_every_file_of_the_importer() {
    assert!(selects_all("left-pad", Some("{ \"compilerOptions\": ")));
}

#[test]
fn relative_extends_gives_the_types_when_the_child_lists_none() {
    let child = r#"{"extends":"./base"}"#;
    let base = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    let files = added_dependency(
        "packages/a",
        "vitest",
        &[
            ("packages/a/tsconfig.json", child),
            ("packages/a/base.json", base),
        ],
    );
    assert!(change(&resolve("pnpm-lock.yaml", &files)).all_files);
}

#[test]
fn relative_extends_above_the_importer_is_followed() {
    let child = r#"{"extends":"../../tsconfig.base.json"}"#;
    let base = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    let files = added_dependency(
        "packages/a",
        "vitest",
        &[
            ("packages/a/tsconfig.json", child),
            ("tsconfig.base.json", base),
        ],
    );
    assert!(change(&resolve("pnpm-lock.yaml", &files)).all_files);
}

#[test]
fn types_of_the_child_replace_the_types_of_the_extended_config() {
    let child = r#"{"extends":"./base.json","compilerOptions":{"types":[]}}"#;
    let base = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    let files = added_dependency(
        "packages/a",
        "vitest",
        &[
            ("packages/a/tsconfig.json", child),
            ("packages/a/base.json", base),
        ],
    );
    assert!(!change(&resolve("pnpm-lock.yaml", &files)).all_files);
}

#[test]
fn last_entry_of_an_extends_array_that_lists_types_wins() {
    let child = r#"{"extends":["./first.json","./second.json"]}"#;
    let first = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    let second = r#"{"compilerOptions":{"types":["jest"]}}"#;
    let extra = [
        ("packages/a/tsconfig.json", child),
        ("packages/a/first.json", first),
        ("packages/a/second.json", second),
    ];
    let files = added_dependency("packages/a", "vitest", &extra);
    assert!(!change(&resolve("pnpm-lock.yaml", &files)).all_files);
    let files = added_dependency("packages/a", "@types/jest", &extra);
    assert!(change(&resolve("pnpm-lock.yaml", &files)).all_files);
}

#[test]
fn extends_cycle_ends_and_selects_every_file_of_the_importer() {
    let one = r#"{"extends":"./two.json"}"#;
    let two = r#"{"extends":"./tsconfig.json"}"#;
    let files = added_dependency(
        "packages/a",
        "left-pad",
        &[
            ("packages/a/tsconfig.json", one),
            ("packages/a/two.json", two),
        ],
    );
    assert!(change(&resolve("pnpm-lock.yaml", &files)).all_files);
}

#[test]
fn extends_of_a_package_matches_the_package_name_only() {
    let tsconfig = r#"{"extends":"@acme/tsconfig/base.json"}"#;
    assert!(selects_all("@acme/tsconfig", Some(tsconfig)));
    assert!(!selects_all("left-pad", Some(tsconfig)));
}

#[test]
fn types_removed_in_the_same_change_still_select_every_file() {
    let mut files = added_dependency("packages/a", "vitest", &[]);
    files.insert(
        "packages/a/tsconfig.json",
        (
            Some(r#"{"compilerOptions":{"types":["vitest/globals"]}}"#),
            Some(r#"{"compilerOptions":{}}"#),
        ),
    );
    assert!(change(&resolve("pnpm-lock.yaml", &files)).all_files);
}

#[test]
fn tsconfig_of_the_root_importer_is_read_at_the_repository_root() {
    let mut files = added_dependency(".", "vitest", &[]);
    let tsconfig = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    files.insert("tsconfig.json", (Some(tsconfig), Some(tsconfig)));
    assert!(change(&resolve("pnpm-lock.yaml", &files)).all_files);
}

#[test]
fn listed_package_bumped_in_package_json_selects_every_file_of_the_package() {
    let tsconfig = r#"{"compilerOptions":{"types":["vitest/globals"]}}"#;
    let files = package_json_files(
        r#"{"name":"a","devDependencies":{"vitest":"1.0.0"}}"#,
        r#"{"name":"a","devDependencies":{"vitest":"1.1.0"}}"#,
        Some(tsconfig),
    );
    let resolution = resolve("packages/a/package.json", &files);
    assert!(change(&resolution).all_files);
}
