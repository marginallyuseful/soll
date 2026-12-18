mod support;

use support::{ini, projects};

#[test]
fn conftest_chain_runs_from_the_root_to_the_file_directory() {
    let p = projects(&[
        ("conftest.py", ""),
        ("a/conftest.py", ""),
        ("a/b/c/conftest.py", ""),
        ("a/b/test_x.py", ""),
        ("z/conftest.py", ""),
    ]);
    assert_eq!(
        p.conftest_chain("a/b/c/test_x.py"),
        vec!["conftest.py", "a/conftest.py", "a/b/c/conftest.py"]
    );
    assert_eq!(
        p.conftest_chain("a/b/test_x.py"),
        vec!["conftest.py", "a/conftest.py"]
    );
}

#[test]
fn conftest_chain_ignores_the_confcutdir() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\nconfcutdir = sub\n"),
        ("conftest.py", ""),
        ("sub/test_x.py", ""),
    ]);
    assert_eq!(p.conftest_chain("sub/test_x.py"), vec!["conftest.py"]);
}

#[test]
fn prepend_and_append_use_the_first_directory_without_init() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\n"),
        ("pkg/__init__.py", ""),
        ("pkg/sub/__init__.py", ""),
        ("pkg/sub/test_x.py", ""),
        ("loose/test_y.py", ""),
    ]);
    assert_eq!(p.sys_path_roots("pkg/sub/test_x.py"), vec!["."]);
    assert_eq!(p.sys_path_roots("loose/test_y.py"), vec!["loose"]);
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = --import-mode=append\n"),
        ("loose/test_y.py", ""),
    ]);
    assert_eq!(p.sys_path_roots("loose/test_y.py"), vec!["loose"]);
}

#[test]
fn pythonpath_entries_are_relative_to_the_config_directory() {
    let p = projects(&[
        ("proj/pytest.ini", "[pytest]\npythonpath = src ../shared\n"),
        ("proj/tests/test_x.py", ""),
    ]);
    assert_eq!(
        p.sys_path_roots("proj/tests/test_x.py"),
        vec!["proj/tests", "proj/src", "shared"]
    );
}

#[test]
fn pythonpath_entries_outside_the_repository_are_dropped() {
    let p = projects(&[("pytest.ini", "[pytest]\npythonpath = ../outside .\n")]);
    assert_eq!(p.sys_path_roots("test_x.py"), vec![".", "."][..1].to_vec());
}

#[test]
fn importlib_mode_uses_only_pythonpath() {
    let p = projects(&[(
        "pytest.ini",
        "[pytest]\naddopts = --import-mode=importlib\npythonpath = src\n",
    )]);
    assert_eq!(p.sys_path_roots("tests/test_x.py"), vec!["src"]);
}

#[test]
fn plugin_modules_come_from_addopts_and_entry_points() {
    let p = projects(&[
        (
            "pytest.ini",
            "[pytest]\naddopts = -p first.plugin -p no:cacheprovider\n",
        ),
        (
            "tools/pyproject.toml",
            "[project.entry-points.pytest11]\nsecond = \"second.mod:hook\"\nthird = \"third\"\n",
        ),
    ]);
    let modules: Vec<&str> = p
        .plugin_modules()
        .iter()
        .map(|m| m.module.as_str())
        .collect();
    assert_eq!(modules, vec!["first.plugin", "second.mod", "third"]);
}

#[test]
fn plugin_modules_are_empty_without_plugins() {
    assert!(ini("").plugin_modules().is_empty());
}

#[test]
fn invalid_entry_point_table_gives_a_diagnostic() {
    let p = projects(&[("pyproject.toml", "[project.entry-points.pytest11]\nx = 3\n")]);
    assert_eq!(p.diagnostics()[0].file, "pyproject.toml");
}
