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

fn includes(source: &str) -> Vec<String> {
    parse_config(source).include
}

fn assert_contains(include: &[String], expected: &[&str]) {
    for pattern in expected {
        assert!(
            include.iter().any(|p| p == pattern),
            "{pattern} in {include:?}"
        );
    }
}

fn default_include() -> Vec<String> {
    soll_vitest_config::types::DEFAULT_INCLUDE
        .iter()
        .map(|p| (*p).to_owned())
        .collect()
}

#[test]
fn merge_config_gives_the_union_of_the_include_lists() {
    let include = includes(
        "export default mergeConfig({ test: { include: ['**/*.test.ts'] } }, { test: { include: ['extra/**/*.check.ts'] } });",
    );
    assert_contains(&include, &["**/*.test.ts", "extra/**/*.check.ts"]);
}

#[test]
fn merge_config_keeps_the_setup_files_of_each_object() {
    let cfg = parse_config(
        "export default mergeConfig({ test: { setupFiles: ['./a.ts'] } }, { test: { setupFiles: ['./b.ts'] } });",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./a.ts", "./b.ts"]
    );
}

#[test]
fn merge_config_with_an_object_without_include_keeps_the_other_include() {
    let include = includes(
        "export default mergeConfig({ test: { include: ['a/**/*.test.ts'] } }, { test: { setupFiles: './s.ts' } });",
    );
    assert_contains(&include, &["a/**/*.test.ts"]);
}

#[test]
fn include_ternary_gives_the_patterns_of_both_branches_and_the_default_include() {
    let include = includes(
        "export default defineConfig(({ mode }) => ({ test: { include: mode === 'int' ? ['**/*.int.ts'] : ['**/*.unit.ts'] } }));",
    );
    assert_contains(&include, &["**/*.int.ts", "**/*.unit.ts"]);
    for pattern in default_include() {
        assert!(include.contains(&pattern), "{include:?}");
    }
}

#[test]
fn include_array_with_a_spread_adds_the_default_include() {
    let include =
        includes("export default { test: { include: [...base.include, 'x/**/*.test.ts'] } };");
    for pattern in default_include() {
        assert!(include.contains(&pattern), "{include:?}");
    }
    assert!(
        include.contains(&"x/**/*.test.ts".to_owned()),
        "{include:?}"
    );
}

#[test]
fn block_function_gives_the_union_of_all_returns() {
    let cfg = parse_config(
        "export default defineConfig(({ mode }) => { if (mode === 'a') { return { test: { include: ['a/**/*.test.ts'], setupFiles: ['./a.ts'] } }; } return { test: { include: ['b/**/*.test.ts'], setupFiles: ['./b.ts'] } }; });",
    );
    assert_contains(&cfg.include, &["a/**/*.test.ts", "b/**/*.test.ts"]);
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./a.ts", "./b.ts"]
    );
}

#[test]
fn function_expression_gives_its_returns() {
    let cfg = parse_config(
        "export default defineConfig(function () { return { test: { setupFiles: './s.ts' } }; });",
    );
    assert_eq!(specifiers(&cfg, ConfigOption::SetupFiles), vec!["./s.ts"]);
}

#[test]
fn return_without_include_adds_the_default_include_to_the_union() {
    let include = includes(
        "export default defineConfig(({ mode }) => { if (mode === 'a') { return { test: { include: ['a/**/*.test.ts'] } }; } return { test: {} }; });",
    );
    assert!(
        include.contains(&"a/**/*.test.ts".to_owned()),
        "{include:?}"
    );
    for pattern in default_include() {
        assert!(include.contains(&pattern), "{include:?}");
    }
}

#[test]
fn define_config_with_function_expression_gives_setup_files() {
    let cfg = parse_config(
        "export default defineConfig(function () { return { test: { setupFiles: ['./test/setup.ts'] } }; });",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./test/setup.ts"]
    );
}

#[test]
fn merge_config_reads_test_options_of_the_first_argument_only() {
    let cfg = parse_config(
        "export default mergeConfig({ test: { setupFiles: ['./test/setup.ts'] } }, { plugins: [] });",
    );
    assert_eq!(
        specifiers(&cfg, ConfigOption::SetupFiles),
        vec!["./test/setup.ts"]
    );
}

fn project_includes(config: &VitestConfig) -> Vec<Vec<String>> {
    config
        .projects
        .iter()
        .map(|project| project.include.clone())
        .collect()
}

#[test]
fn function_config_with_projects_keeps_the_default_include_in_a_project() {
    let config = parse_config(
        r#"export default defineConfig(() => {
  if (process.env.CI) {
    return { test: { projects: [{ test: { include: ["ci/**/*.ts"] } }] } };
  }
  return {};
});"#,
    );
    let includes = project_includes(&config);
    assert!(
        includes
            .iter()
            .any(|include| default_include().iter().all(|p| include.contains(p))),
        "{includes:?}"
    );
}

#[test]
fn merge_config_with_projects_keeps_the_include_of_the_first_object_in_a_project() {
    let config = parse_config(
        r#"export default mergeConfig(
  { test: { include: ["extra/**/*.check.ts"], setupFiles: ["./setup.ts"] } },
  { test: { projects: [{ test: { include: ["ci/**/*.ts"] } }] } },
);"#,
    );
    let includes = project_includes(&config);
    assert!(
        includes.iter().any(|include| {
            include.contains(&"extra/**/*.check.ts".to_owned())
                && default_include().iter().all(|p| include.contains(p))
        }),
        "{includes:?}"
    );
}

#[test]
fn object_config_with_projects_gets_no_extra_project() {
    let config = parse_config(
        r#"export default defineConfig({ test: { projects: [{ test: { include: ["ci/**/*.ts"] } }] } });"#,
    );
    assert_eq!(
        project_includes(&config),
        vec![vec!["ci/**/*.ts".to_owned()]]
    );
}

fn assert_no_alias(config: &VitestConfig) {
    assert!(config.resolve_aliases.is_empty(), "{config:?}");
    assert!(config.test_aliases.is_empty(), "{config:?}");
    for project in &config.projects {
        assert_no_alias(project);
    }
}

#[test]
fn function_config_gives_no_alias() {
    assert_no_alias(&parse_config(
        r#"export default defineConfig(({ mode }) => {
  if (mode === "mock") {
    return { test: { alias: [{ find: "@api", replacement: "src/api.mock" }] } };
  }
  return { resolve: { alias: { "@lib": "src/lib.mock.ts" } } };
});"#,
    ));
}

#[test]
fn merge_config_gives_no_alias() {
    assert_no_alias(&parse_config(
        r#"export default mergeConfig(base, {
  resolve: { alias: { "@api": "src/api.mock.ts" } },
  test: { projects: [{ resolve: { alias: { "@lib": "src/lib.mock.ts" } } }] },
});"#,
    ));
}

#[test]
fn object_config_still_gives_its_alias() {
    let config =
        parse_config(r#"export default { resolve: { alias: { "@api": "src/api.ts" } } };"#);
    assert_eq!(config.resolve_aliases.len(), 1);
}
