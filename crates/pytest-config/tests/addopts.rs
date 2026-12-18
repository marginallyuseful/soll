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
        "--mypy", "--ruff", "--flake8", "--pylint", "--black", "--isort",
    ] {
        assert!(opts(flag).source_checkers, "{flag}");
    }
    assert!(!opts("-q").source_checkers);
}

#[test]
fn directory_and_config_options() {
    let o = opts("--confcutdir=sub --rootdir other -c cfg.ini");
    assert_eq!(o.confcutdir.as_deref(), Some("sub"));
    assert_eq!(o.rootdir.as_deref(), Some("other"));
    assert_eq!(o.config_file.as_deref(), Some("cfg.ini"));
    assert_eq!(opts("-ccfg.ini").config_file.as_deref(), Some("cfg.ini"));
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
