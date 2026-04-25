//! Tests for tsconfig.json parsing: TsconfigPaths struct and parse_tsconfig_paths().

use std::path::Path;

use soll_core::vfs::MemoryFs;
use soll_resolver::tsconfig::parse_tsconfig_paths;

#[test]
fn tsconfig_parse_basic_paths_and_base_url() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "compilerOptions": {
                "baseUrl": "./src",
                "paths": {
                    "@app/*": ["./app/*"],
                    "@lib/*": ["./lib/*"]
                }
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.tsconfig_path, Path::new("/repo/tsconfig.json"));
    assert_eq!(result.base_url, Path::new("/repo/src"));
    assert_eq!(result.paths.len(), 2);

    let app_entry = result.paths.iter().find(|(k, _)| k == "@app/*").unwrap();
    assert_eq!(app_entry.1, vec!["./app/*"]);

    let lib_entry = result.paths.iter().find(|(k, _)| k == "@lib/*").unwrap();
    assert_eq!(lib_entry.1, vec!["./lib/*"]);
}

#[test]
fn tsconfig_parse_base_url_defaults_to_tsconfig_dir() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{
            "compilerOptions": {
                "paths": { "@/*": ["./*"] }
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/apps/web/tsconfig.json"), &fs).unwrap();
    assert_eq!(
        result.tsconfig_path,
        Path::new("/repo/apps/web/tsconfig.json")
    );
    assert_eq!(result.base_url, Path::new("/repo/apps/web"));
}

#[test]
fn tsconfig_parse_base_url_dot() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "compilerOptions": {
                "baseUrl": ".",
                "paths": { "@/*": ["./*"] }
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.base_url, Path::new("/repo"));
}

#[test]
fn tsconfig_parse_missing_compiler_options_returns_empty() {
    let mut fs = MemoryFs::new();
    fs.add_file("/repo/tsconfig.json", r#"{}"#);

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert!(result.paths.is_empty());
}

#[test]
fn tsconfig_parse_missing_paths_returns_empty_vec() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "strict": true } }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert!(result.paths.is_empty());
}

#[test]
fn tsconfig_parse_extends_single_level() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.base.json",
        r#"{
            "compilerOptions": {
                "baseUrl": "./src",
                "paths": { "@base/*": ["./base/*"] }
            }
        }"#,
    );
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "extends": "./tsconfig.base.json",
            "compilerOptions": {}
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    // Inherits paths and baseUrl from parent.
    assert_eq!(result.base_url, Path::new("/repo/src"));
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].0, "@base/*");
}

#[test]
fn tsconfig_parse_extends_child_paths_overrides_parent() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.base.json",
        r#"{
            "compilerOptions": {
                "paths": { "@base/*": ["./base/*"] }
            }
        }"#,
    );
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "extends": "./tsconfig.base.json",
            "compilerOptions": {
                "paths": { "@app/*": ["./app/*"] }
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    // Child paths fully overrides parent — no @base/*.
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].0, "@app/*");
}

#[test]
fn tsconfig_parse_extends_child_base_url_overrides_parent() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.base.json",
        r#"{
            "compilerOptions": {
                "baseUrl": "./parent-src"
            }
        }"#,
    );
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "extends": "./tsconfig.base.json",
            "compilerOptions": {
                "baseUrl": "./child-src"
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.base_url, Path::new("/repo/child-src"));
}

#[test]
fn tsconfig_parse_extends_chained_two_levels() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.root.json",
        r#"{
            "compilerOptions": {
                "baseUrl": "./root-src",
                "paths": { "@root/*": ["./root/*"] }
            }
        }"#,
    );
    fs.add_file(
        "/repo/tsconfig.base.json",
        r#"{
            "extends": "./tsconfig.root.json",
            "compilerOptions": {}
        }"#,
    );
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "extends": "./tsconfig.base.json",
            "compilerOptions": {}
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    // Inherits through two levels.
    assert_eq!(result.base_url, Path::new("/repo/root-src"));
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].0, "@root/*");
}

#[test]
fn tsconfig_parse_extends_depth_limit_prevents_infinite_loop() {
    let mut fs = MemoryFs::new();
    // Create a circular reference.
    fs.add_file(
        "/repo/a.json",
        r#"{ "extends": "./b.json", "compilerOptions": {} }"#,
    );
    fs.add_file(
        "/repo/b.json",
        r#"{ "extends": "./a.json", "compilerOptions": {} }"#,
    );

    // Should not infinite loop — depth limit terminates.
    let result = parse_tsconfig_paths(Path::new("/repo/a.json"), &fs);
    assert!(result.is_ok());
}

#[test]
fn tsconfig_parse_nonexistent_file_returns_error() {
    let fs = MemoryFs::new();
    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs);
    assert!(result.is_err());
}

#[test]
fn tsconfig_parse_multiple_candidates_per_pattern() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "compilerOptions": {
                "paths": {
                    "@app/*": ["./src/*", "./lib/*"]
                }
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].1, vec!["./src/*", "./lib/*"]);
}

#[test]
fn tsconfig_parse_exact_pattern_no_wildcard() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "compilerOptions": {
                "paths": {
                    "~config": ["./src/config/index"]
                }
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].0, "~config");
    assert_eq!(result.paths[0].1, vec!["./src/config/index"]);
}

#[test]
fn tsconfig_parse_extends_relative_to_parent_dir() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/configs/base.json",
        r#"{
            "compilerOptions": {
                "baseUrl": ".",
                "paths": { "@shared/*": ["./shared/*"] }
            }
        }"#,
    );
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{
            "extends": "../../configs/base.json",
            "compilerOptions": {}
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/apps/web/tsconfig.json"), &fs).unwrap();
    // baseUrl "." is relative to parent tsconfig's directory (configs/).
    assert_eq!(result.base_url, Path::new("/repo/configs"));
    assert_eq!(result.paths[0].0, "@shared/*");
}

/// Kills mutant: delete match arm `serde_json::Value::String(s)` (line 192).
/// Paths value as a bare string (instead of array) should still parse.
#[test]
fn tsconfig_parse_paths_value_as_string() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{
            "compilerOptions": {
                "paths": { "~config": "./src/config/index" }
            }
        }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.json"), &fs).unwrap();
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].0, "~config");
    assert_eq!(result.paths[0].1, vec!["./src/config/index"]);
}

/// Kills mutant: replace `<` with `<=` in extends depth check (line 206).
/// With depth limit 10, a chain of exactly 11 configs should stop.
#[test]
fn tsconfig_parse_extends_stops_at_depth_limit() {
    let mut fs = MemoryFs::new();
    // Build a chain of 12 configs (0..11), each extending the next.
    // At depth 10 (MAX_EXTENDS_DEPTH), the chain should stop.
    for i in 0..11 {
        let this_path = format!("/repo/tsconfig.{i}.json");
        let next_path = format!("./tsconfig.{}.json", i + 1);
        let content = format!(r#"{{ "extends": "{next_path}", "compilerOptions": {{}} }}"#,);
        fs.add_file(&this_path, &content);
    }
    // The deepest config has actual paths.
    fs.add_file(
        "/repo/tsconfig.11.json",
        r#"{ "compilerOptions": { "paths": { "@deep/*": ["./deep/*"] } } }"#,
    );

    let result = parse_tsconfig_paths(Path::new("/repo/tsconfig.0.json"), &fs).unwrap();
    // Depth limit should prevent reaching tsconfig.11.json.
    assert!(
        result.paths.is_empty(),
        "should not inherit past depth limit"
    );
}
