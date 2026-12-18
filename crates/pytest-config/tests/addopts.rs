mod support;

use soll_pytest_config::ImportMode;
use support::ini;

fn opts(addopts: &str) -> soll_pytest_config::AddOpts {
    let p = ini(&format!("addopts = {addopts}\n"));
    p.config_for("x.py").unwrap().settings.addopts.clone()
}

#[test]
fn plugin_flag_forms() {
    let o = opts("-p alpha -pbeta -p no:gamma -pno:delta");
    assert_eq!(o.plugins, vec!["alpha", "beta"]);
    assert_eq!(o.disabled_plugins, vec!["gamma", "delta"]);
}

#[test]
fn import_mode_defaults_to_prepend() {
    assert_eq!(opts("-q").import_mode, ImportMode::Prepend);
}

#[test]
fn import_mode_values() {
    assert_eq!(opts("--import-mode=append").import_mode, ImportMode::Append);
    assert_eq!(
        opts("--import-mode importlib").import_mode,
        ImportMode::Importlib
    );
    assert_eq!(
        opts("--import-mode=prepend").import_mode,
        ImportMode::Prepend
    );
}

#[test]
fn doctest_flags() {
    let o = opts("--doctest-modules --doctest-glob=*.rst --doctest-glob '*.md'");
    assert!(o.doctest_modules);
    assert_eq!(o.doctest_globs, vec!["*.rst", "*.md"]);
}

#[test]
fn source_checker_flags() {
    for flag in [
        "--mypy",
        "--ruff",
        "--flake8",
        "--pylint",
        "--black",
        "--isort",
        "--pycodestyle",
        "--flakes",
        "--pydocstyle",
        "--mccabe",
        "--pep8",
        "--mypy-ignore-missing-imports",
        "--mypy-no-status-check",
        "--mypy-xfail",
        "--mypy-config-file=mypy.ini",
        "--mypy-config-file mypy.ini",
        "--mypy-report-style=mypy",
        "--mypy-report-style mypy",
    ] {
        assert!(opts(flag).source_checkers, "{flag}");
    }
    assert!(!opts("-q").source_checkers);
}

#[test]
fn plugin_value_is_trimmed() {
    let o = opts("-p ' myplug ' -p ' no:other'");
    assert_eq!(o.plugins, vec!["myplug"]);
    assert_eq!(o.disabled_plugins, vec!["other"]);
}

#[test]
fn a_toml_list_item_with_a_space_names_a_plugin_module() {
    let p = support::projects(&[(
        "pyproject.toml",
        "[tool.pytest.ini_options]\naddopts = [\"-p myplug\"]\n",
    )]);
    assert_eq!(p.plugin_modules()[0].module, "myplug");
}

#[test]
fn quotes_group_words() {
    let o = opts("-p \"my plugin\"");
    assert_eq!(o.plugins, vec!["my plugin"]);
}

#[test]
fn unbalanced_quote_gives_a_diagnostic() {
    let p = ini("addopts = -p \"open\n");
    assert!(p.diagnostics()[0].reason.contains("addopts"));
}

#[test]
fn toml_list_addopts_are_already_split() {
    let p = support::projects(&[(
        "pyproject.toml",
        "[tool.pytest]\naddopts = [\"-p\", \"alpha\", \"--doctest-modules\"]\n",
    )]);
    let o = &p.config_for("x.py").unwrap().settings.addopts;
    assert_eq!(o.plugins, vec!["alpha"]);
    assert!(o.doctest_modules);
}

#[test]
fn an_unknown_long_option_gives_a_diagnostic() {
    let p = ini(
        "addopts = --strict-markers --tb=short -ra -p x --doctest-modules --mypy --frobnicate=1\n",
    );
    let reasons: Vec<&str> = p.diagnostics().iter().map(|d| d.reason.as_str()).collect();
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert!(reasons[0].contains("--frobnicate"), "{reasons:?}");
    assert_eq!(p.diagnostics()[0].file, "pytest.ini");
}
