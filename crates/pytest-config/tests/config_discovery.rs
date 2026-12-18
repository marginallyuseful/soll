mod support;

use soll_pytest_config::ConfigKind;
use support::projects;

fn chosen(p: &soll_pytest_config::PytestProjects, file: &str) -> String {
    p.config_for(file).expect("config").path.clone()
}

#[test]
fn nearest_directory_with_a_config_wins() {
    let p = projects(&[
        ("pytest.ini", ""),
        ("a/tox.ini", "[pytest]\n"),
        ("a/test_x.py", ""),
        ("test_y.py", ""),
    ]);
    assert_eq!(chosen(&p, "a/test_x.py"), "a/tox.ini");
    assert_eq!(chosen(&p, "test_y.py"), "pytest.ini");
}

#[test]
fn order_inside_one_directory() {
    let ordered = [
        ("pytest.toml", "[pytest]\n"),
        (".pytest.toml", "[pytest]\n"),
        ("pytest.ini", ""),
        (".pytest.ini", ""),
        ("pyproject.toml", "[tool.pytest.ini_options]\n"),
        ("tox.ini", "[pytest]\n"),
        ("setup.cfg", "[tool:pytest]\n"),
    ];
    for start in 0..ordered.len() {
        let files: Vec<(&str, &str)> = ordered[start..].to_vec();
        let p = projects(&files);
        assert_eq!(chosen(&p, "test_x.py"), ordered[start].0);
    }
}

#[test]
fn native_pyproject_table_counts() {
    let p = projects(&[("pyproject.toml", "[tool.pytest]\ntestpaths = [\"t\"]\n")]);
    let config = p.config_for("t/test_x.py").unwrap();
    assert_eq!(config.kind, ConfigKind::PyprojectNative);
    assert_eq!(config.settings.testpaths, vec!["t"]);
}

#[test]
fn empty_pytest_ini_counts() {
    let p = projects(&[("pytest.ini", ""), ("tox.ini", "[pytest]\n")]);
    assert_eq!(chosen(&p, "test_x.py"), "pytest.ini");
}

#[test]
fn empty_pytest_toml_counts() {
    let p = projects(&[("pytest.toml", ""), ("tox.ini", "[pytest]\n")]);
    assert_eq!(chosen(&p, "test_x.py"), "pytest.toml");
}

#[test]
fn tox_ini_and_setup_cfg_need_their_section() {
    let p = projects(&[
        ("tox.ini", "[tox]\nenvlist = py\n"),
        ("setup.cfg", "[metadata]\nname = x\n"),
    ]);
    assert!(p.config_for("test_x.py").is_none());
}

#[test]
fn pyproject_with_both_pytest_tables_gives_a_diagnostic() {
    let p = projects(&[(
        "pyproject.toml",
        "[tool.pytest]\naddopts = \"-q\"\n[tool.pytest.ini_options]\naddopts = \"-q\"\n",
    )]);
    let diagnostic = &p.diagnostics()[0];
    assert_eq!(diagnostic.file, "pyproject.toml");
    assert!(diagnostic.reason.contains("both"));
    assert!(p.config_for("test_x.py").is_some());
}

#[test]
fn pyproject_without_table_sets_the_root_when_nothing_else_exists() {
    let p = projects(&[("a/pyproject.toml", "[project]\nname = \"x\"\n")]);
    let config = p.config_for("a/test_x.py").unwrap();
    assert_eq!(config.kind, ConfigKind::RootOnly);
    assert_eq!(config.dir, "a");
}

#[test]
fn pyproject_without_table_loses_to_a_config_further_up() {
    let p = projects(&[
        ("pytest.ini", ""),
        ("a/pyproject.toml", "[project]\nname = \"x\"\n"),
    ]);
    assert_eq!(chosen(&p, "a/test_x.py"), "pytest.ini");
}

#[test]
fn pyproject_without_table_is_skipped_for_a_later_file_in_the_directory() {
    let p = projects(&[
        ("pyproject.toml", "[project]\nname = \"x\"\n"),
        ("tox.ini", "[pytest]\n"),
    ]);
    assert_eq!(chosen(&p, "test_x.py"), "tox.ini");
}

#[test]
fn nested_projects_use_the_nearest_config_and_list_both_files() {
    let p = projects(&[
        (
            "a/pyproject.toml",
            "[tool.pytest.ini_options]\npython_files = \"outer_*.py\"\n",
        ),
        ("a/b/pytest.ini", "[pytest]\npython_files = inner_*.py\n"),
    ]);
    assert_eq!(chosen(&p, "a/b/inner_x.py"), "a/b/pytest.ini");
    assert!(p.is_test_file("a/b/inner_x.py"));
    assert!(p.is_test_file("a/b/outer_x.py"));
    assert_eq!(
        p.config_files("a/b/inner_x.py"),
        vec!["a/pyproject.toml", "a/b/pytest.ini"]
    );
}

#[test]
fn a_run_from_the_root_applies_the_root_config_to_nested_directories() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\npython_files = outer_*.py\n"),
        ("a/b/pytest.ini", "[pytest]\npython_files = inner_*.py\n"),
    ]);
    assert!(p.is_test_file("a/b/outer_x.py"));
    assert!(p.is_test_file("a/b/inner_x.py"));
    assert!(!p.is_test_file("a/b/test_x.py"));
}

#[test]
fn a_run_inside_a_directory_with_a_pyproject_uses_the_config_above_without_testpaths() {
    let p = projects(&[
        (
            "pytest.ini",
            "[pytest]\ntestpaths = tests\npython_files = check_*.py\n",
        ),
        ("packages/foo/pyproject.toml", "[project]\nname = \"foo\"\n"),
        ("packages/foo/check_a.py", ""),
        ("packages/foo/test_a.py", ""),
        ("tests/check_t.py", ""),
        ("src/check_s.py", ""),
    ]);
    assert!(p.is_test_file("packages/foo/check_a.py"));
    assert!(!p.is_test_file("packages/foo/test_a.py"));
    assert!(p.is_test_file("tests/check_t.py"));
    assert!(!p.is_test_file("src/check_s.py"));
}

#[test]
fn a_run_from_a_root_without_config_applies_the_defaults_to_nested_directories() {
    let p = projects(&[("a/pytest.ini", "[pytest]\npython_files = inner_*.py\n")]);
    assert!(p.is_test_file("a/test_x.py"));
    assert!(p.is_test_file("a/inner_x.py"));
}

#[test]
fn pytest_toml_in_a_subdirectory_does_not_hide_the_parent_config() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\npython_files = check_*.py\n"),
        ("a/pytest.toml", "[pytest]\ntestpaths = [\"t\"]\n"),
    ]);
    assert!(p.is_test_file("a/check_x.py"));
}

#[test]
fn native_pyproject_table_in_a_subdirectory_does_not_hide_the_parent_config() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\npython_files = check_*.py\n"),
        ("a/pyproject.toml", "[tool.pytest]\ntestpaths = [\"t\"]\n"),
    ]);
    assert!(p.is_test_file("a/check_x.py"));
}

#[test]
fn pytest_8_and_9_choose_different_files_in_one_directory() {
    let p = projects(&[
        (
            "pytest.toml",
            "[pytest]\npython_files = [\"narrow_*.py\"]\n",
        ),
        ("pytest.ini", "[pytest]\npython_files = broad_*.py\n"),
    ]);
    assert!(p.is_test_file("narrow_x.py"));
    assert!(p.is_test_file("broad_x.py"));
}

#[test]
fn pytest_8_skips_a_native_pyproject_table_in_one_directory() {
    let p = projects(&[
        (
            "pyproject.toml",
            "[tool.pytest]\npython_files = [\"narrow_*.py\"]\n",
        ),
        ("tox.ini", "[pytest]\npython_files = broad_*.py\n"),
    ]);
    assert!(p.is_test_file("narrow_x.py"));
    assert!(p.is_test_file("broad_x.py"));
}

#[test]
fn config_files_list_a_pyproject_without_a_pytest_table() {
    let p = projects(&[
        ("pytest.ini", ""),
        ("a/pyproject.toml", "[project]\nname = \"x\"\n"),
    ]);
    assert_eq!(
        p.config_files("a/test_x.py"),
        vec!["pytest.ini", "a/pyproject.toml"]
    );
}

#[test]
fn config_files_list_each_config_name_in_one_directory() {
    let p = projects(&[
        ("pyproject.toml", "[project]\nname = \"x\"\n"),
        ("tox.ini", "[pytest]\n"),
    ]);
    assert_eq!(
        p.config_files("test_x.py"),
        vec!["pyproject.toml", "tox.ini"]
    );
}

#[test]
fn config_files_list_tox_ini_and_setup_cfg_without_a_pytest_section() {
    let p = projects(&[
        ("tox.ini", "[tox]\nenvlist = py\n"),
        ("setup.cfg", "[metadata]\nname = x\n"),
    ]);
    assert_eq!(p.config_files("test_x.py"), vec!["tox.ini", "setup.cfg"]);
}

#[test]
fn config_files_lists_each_ancestor_config() {
    let p = projects(&[
        ("pytest.ini", ""),
        ("a/tox.ini", "[pytest]\n"),
        ("c/tox.ini", "[pytest]\n"),
    ]);
    assert_eq!(
        p.config_files("a/b/test_x.py"),
        vec!["pytest.ini", "a/tox.ini"]
    );
}

#[test]
fn duplicate_section_gives_a_diagnostic_and_keeps_the_file() {
    let p = projects(&[("pytest.ini", "[pytest]\n[pytest]\n")]);
    let diagnostic = &p.diagnostics()[0];
    assert_eq!(diagnostic.file, "pytest.ini");
    assert!(diagnostic.reason.contains("duplicate section"));
    assert_eq!(chosen(&p, "test_x.py"), "pytest.ini");
}

#[test]
fn invalid_toml_with_a_pytest_table_is_reported_and_kept() {
    let p = projects(&[(
        "pyproject.toml",
        "[tool.pytest.ini_options]\naddopts = = 1\n",
    )]);
    assert_eq!(p.diagnostics()[0].file, "pyproject.toml");
    assert_eq!(chosen(&p, "test_x.py"), "pyproject.toml");
}

#[test]
fn invalid_toml_without_a_pytest_table_is_reported() {
    let p = projects(&[("pyproject.toml", "[project\nname = 1\n")]);
    assert_eq!(p.diagnostics()[0].file, "pyproject.toml");
    assert!(p.config_for("test_x.py").is_none());
}

#[test]
fn pytest_section_in_setup_cfg_gives_a_diagnostic() {
    let p = projects(&[("setup.cfg", "[pytest]\naddopts = -q\n")]);
    assert_eq!(p.diagnostics()[0].file, "setup.cfg");
    assert!(p.config_for("test_x.py").is_none());
}

#[test]
fn pytest_toml_options_outside_the_table_give_a_diagnostic() {
    let p = projects(&[("pytest.toml", "addopts = \"-q\"\n")]);
    assert_eq!(p.diagnostics()[0].file, "pytest.toml");
    assert_eq!(chosen(&p, "test_x.py"), "pytest.toml");
}
