use soll_vitest_config::{parse_js, ConfigOption, VitestConfig};

fn parse_config(source: &str) -> VitestConfig {
    let allocator = oxc_allocator::Allocator::default();
    let source_type = oxc_span::SourceType::ts();
    let ret = oxc_parser::Parser::new(&allocator, source, source_type).parse();
    assert!(ret.errors.is_empty(), "oxc parse errors: {:?}", ret.errors);
    parse_js(&ret.program).expect("expected a config export pattern in the source")
}

fn specifiers(cfg: &VitestConfig, option: ConfigOption) -> Vec<String> {
    cfg.file_refs
        .iter()
        .filter(|r| r.option == option)
        .map(|r| r.specifier.clone())
        .collect()
}

#[test]
fn global_setup_array_gives_each_file() {
    let cfg = parse_config(
        "export default defineConfig({ test: { globalSetup: ['./test/global-a.ts', './test/global-b.ts'] } });",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::GlobalSetup),
        vec!["./test/global-a.ts", "./test/global-b.ts"]
    );
}

#[test]
fn setup_files_single_string_gives_the_file() {
    let cfg =
        parse_config("export default defineConfig({ test: { setupFiles: './test/setup.ts' } });");
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./test/setup.ts"]
    );
}

#[test]
fn define_config_with_arrow_function_gives_setup_files() {
    let cfg = parse_config(
        "export default defineConfig(() => ({ test: { setupFiles: ['./test/setup.ts'] } }));",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./test/setup.ts"]
    );
}

#[test]
fn define_config_with_block_arrow_function_gives_setup_files() {
    let cfg = parse_config(
        "export default defineConfig(({ mode }) => { return { test: { setupFiles: ['./test/setup.ts'] } }; });",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./test/setup.ts"]
    );
}

#[test]
fn merge_config_gives_setup_files_of_the_test_object() {
    let cfg = parse_config(
        "import base from './vite.config';\nexport default mergeConfig(base, defineConfig({ test: { setupFiles: ['./test/setup.ts'], globalSetup: './test/global.ts' } }));",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./test/setup.ts"]
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::GlobalSetup),
        vec!["./test/global.ts"]
    );
}

#[test]
fn merge_config_with_plain_object_gives_setup_files() {
    let cfg = parse_config(
        "import base from './vite.config';\nexport default mergeConfig(base, { test: { setupFiles: ['./test/setup.ts'] } });",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./test/setup.ts"]
    );
}
