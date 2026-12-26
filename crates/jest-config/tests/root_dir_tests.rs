use serde_json::json;
use soll_jest_config::{parse_js, parse_json, ConfigOption, JestConfig};

fn parse_config(source: &str) -> JestConfig {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let ret = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    assert!(ret.errors.is_empty(), "oxc parse errors: {:?}", ret.errors);
    parse_js(&ret.program).expect("expected a config export pattern in the source")
}

fn specifiers(cfg: &JestConfig, option: ConfigOption) -> Vec<String> {
    cfg.file_refs
        .iter()
        .filter(|r| r.option == option)
        .map(|r| r.specifier.clone())
        .collect()
}

#[test]
fn root_dir_token_resolves_against_the_root_dir() {
    let cfg = parse_config(
        "module.exports = { rootDir: '..', setupFiles: ['<rootDir>/test/setup.js'], preset: '<rootDir>/test/preset.js' };",
    );
    assert!(specifiers(&cfg, ConfigOption::SetupFiles).contains(&"./../test/setup.js".to_owned()));
    assert!(specifiers(&cfg, ConfigOption::Preset).contains(&"./../test/preset.js".to_owned()));
}

#[test]
fn root_dir_token_without_root_dir_resolves_against_the_config_directory() {
    let cfg = parse_config("module.exports = { setupFiles: ['<rootDir>/test/setup.js'] };");
    assert!(specifiers(&cfg, ConfigOption::SetupFiles).contains(&"./test/setup.js".to_owned()));
}

#[test]
fn relative_setup_file_resolves_against_the_root_dir() {
    let cfg = parse_config("module.exports = { rootDir: '..', setupFiles: ['./test/setup.js'] };");
    let found = specifiers(&cfg, ConfigOption::SetupFiles);
    assert!(found.contains(&"./test/setup.js".to_owned()));
    assert!(found.contains(&"./.././test/setup.js".to_owned()));
}

#[test]
fn setup_files_after_env_gives_the_file() {
    let cfg = parse_config("module.exports = { setupFilesAfterEnv: ['./test/after-env.js'] };");
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFilesAfterFramework),
        vec!["./test/after-env.js"]
    );
}

#[test]
fn json_config_resolves_the_root_dir_token() {
    let cfg = parse_json(
        &json!({ "rootDir": "..", "setupFilesAfterEnv": ["<rootDir>/test/after-env.js"] }),
    );
    assert!(specifiers(&cfg, ConfigOption::SetupFilesAfterFramework)
        .contains(&"./../test/after-env.js".to_owned()));
}
