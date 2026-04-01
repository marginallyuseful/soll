//! Integration tests for extractor config loading from filescope.toml.

use filescope_core::MemoryFs;
use filescope_facts::custom::config::{build_runners, load_extractors, ExtractorConfig};
use filescope_facts::custom::templates::BuiltinTemplate;
use std::path::{Path, PathBuf};

fn builtin_count() -> usize {
    BuiltinTemplate::all().len()
}

#[test]
fn extractor_config_load_no_config_file_returns_builtins() {
    let fs = MemoryFs::new();
    let configs = load_extractors(Path::new("filescope.toml"), &fs)
        .expect("should succeed when config file is absent");
    assert_eq!(configs.len(), builtin_count());
}

#[test]
fn extractor_config_load_empty_config_returns_builtins() {
    let mut fs = MemoryFs::new();
    fs.add_file("filescope.toml", "");
    let configs = load_extractors(Path::new("filescope.toml"), &fs)
        .expect("should succeed with empty config");
    assert_eq!(configs.len(), builtin_count());
}

#[test]
fn extractor_config_load_user_extractors_merges_after_builtins() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "filescope.toml",
        r#"
[[extractors]]
name = "my-extractor"
query_file = "queries/my.scm"
language = "typescript"
"#,
    );
    let configs = load_extractors(Path::new("filescope.toml"), &fs)
        .expect("should succeed with user extractors");
    assert_eq!(configs.len(), builtin_count() + 1);
    let last = configs.last().unwrap();
    assert_eq!(last.name, "my-extractor");
    assert_eq!(last.query_file.to_string_lossy(), "queries/my.scm");
}

#[test]
fn extractor_config_build_runners_from_builtin_configs() {
    let fs = MemoryFs::new();
    let configs = load_extractors(Path::new("filescope.toml"), &fs).unwrap();
    let runners = build_runners(&configs, &fs).expect("should build runners from built-in configs");
    assert_eq!(runners.len(), builtin_count());
}

#[test]
fn extractor_config_build_runners_invalid_query_returns_err() {
    use filescope_core::Language;

    let mut fs = MemoryFs::new();
    fs.add_file("bad.scm", "this is not valid query syntax !@#$%");

    let configs = vec![ExtractorConfig {
        name: "bad".to_string(),
        query_file: PathBuf::from("bad.scm"),
        language: Language::TypeScript,
    }];

    let result = build_runners(&configs, &fs);
    assert!(result.is_err(), "expected Err for invalid query syntax");
}
