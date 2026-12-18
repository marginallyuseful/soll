mod support;

use support::{ini, projects};

#[test]
fn default_python_files_patterns() {
    let p = ini("");
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("tests/a_test.py"));
    assert!(!p.is_test_file("tests/helpers.py"));
    assert!(!p.is_test_file("conftest.py"));
}

#[test]
fn pattern_without_slash_matches_the_basename() {
    let p = ini("python_files = check_*.py\n");
    assert!(p.is_test_file("deep/dir/check_a.py"));
    assert!(!p.is_test_file("deep/dir/test_a.py"));
}

#[test]
fn pattern_with_slash_matches_the_path_with_a_star_in_front() {
    let p = ini("python_files = tests/*.py\n");
    assert!(p.is_test_file("tests/a.py"));
    assert!(p.is_test_file("pkg/tests/a.py"));
    assert!(!p.is_test_file("pkg/other/a.py"));
}

#[test]
fn star_also_matches_a_slash() {
    let p = ini("python_files = tests/*_x.py\n");
    assert!(p.is_test_file("tests/a/b/c_x.py"));
}

#[test]
fn question_mark_and_brackets_match() {
    let p = ini("python_files = t?[!a]_*.py\n");
    assert!(p.is_test_file("tb_b_1.py"));
    assert!(!p.is_test_file("tb_a_1.py"));
}

#[test]
fn norecursedirs_default_excludes_directories() {
    let p = ini("");
    assert!(!p.is_test_file("node_modules/pkg/test_a.py"));
    assert!(!p.is_test_file("src/.hidden/test_a.py"));
    assert!(!p.is_test_file("build/test_a.py"));
    assert!(!p.is_test_file("lib/x.egg/test_a.py"));
    assert!(p.is_test_file("src/test_a.py"));
}

#[test]
fn norecursedirs_replaces_the_default() {
    let p = ini("norecursedirs = skipme\n");
    assert!(!p.is_test_file("skipme/test_a.py"));
    assert!(p.is_test_file("build/test_a.py"));
}

#[test]
fn norecursedirs_does_not_exclude_the_file_name() {
    let p = ini("norecursedirs = test_a.py\n");
    assert!(p.is_test_file("test_a.py"));
}

#[test]
fn norecursedirs_only_applies_below_the_config_directory() {
    let p = projects(&[("build/pytest.ini", "[pytest]\n")]);
    assert!(p.is_test_file("build/test_a.py"));
}

#[test]
fn virtualenv_directories_are_skipped() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\n"),
        ("env1/pyvenv.cfg", ""),
        ("env2/conda-meta/history", ""),
        ("env1/lib/test_a.py", ""),
        ("env2/lib/test_a.py", ""),
    ]);
    assert!(!p.is_test_file("env1/lib/test_a.py"));
    assert!(!p.is_test_file("env2/lib/test_a.py"));
    assert!(p.is_test_file("other/test_a.py"));
}

#[test]
fn testpaths_limit_the_test_files() {
    let p = ini("testpaths = tests unit/*\n");
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("tests/deep/test_a.py"));
    assert!(p.is_test_file("unit/one/test_a.py"));
    assert!(!p.is_test_file("src/test_a.py"));
    assert!(!p.is_test_file("testsX/test_a.py"));
}

#[test]
fn testpaths_are_relative_to_the_config_directory() {
    let p = projects(&[("pkg/pytest.ini", "[pytest]\ntestpaths = tests\n")]);
    assert!(p.is_test_file("pkg/tests/test_a.py"));
    assert!(!p.is_test_file("tests/test_a.py"));
    assert!(!p.is_test_file("pkg/src/test_a.py"));
}

#[test]
fn without_any_config_the_defaults_apply() {
    let p = projects(&[("src/x.py", "")]);
    assert!(p.is_test_file("src/test_x.py"));
    assert!(!p.is_test_file("node_modules/test_x.py"));
}

#[test]
fn text_files_named_test_star_are_doctest_items() {
    let p = ini("");
    assert!(p.is_test_file("docs/test_usage.txt"));
    assert!(!p.is_test_file("docs/usage.txt"));
}

#[test]
fn doctest_glob_replaces_the_default_pattern() {
    let p = ini("addopts = --doctest-glob=*.rst\n");
    assert!(p.is_test_file("docs/a.rst"));
    assert!(!p.is_test_file("docs/test_usage.txt"));
}

#[test]
fn doctest_modules_makes_every_python_file_a_source() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = --doctest-modules\n"),
        ("setup.py", "from setuptools import setup\n"),
        ("tools/setup.py", "print(1)\n"),
    ]);
    assert!(p.is_test_file("pkg/helpers.py"));
    assert!(p.is_test_file("conftest.py"));
    assert!(!p.is_test_file("pkg/__main__.py"));
    assert!(!p.is_test_file("setup.py"));
    assert!(p.is_test_file("tools/setup.py"));
}

#[test]
fn distutils_setup_py_is_skipped_for_doctests() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = --doctest-modules\n"),
        ("setup.py", "from distutils.core import setup\n"),
    ]);
    assert!(!p.is_test_file("setup.py"));
}

#[test]
fn checker_flags_make_every_python_file_a_test_file() {
    for flag in [
        "--mypy", "--ruff", "--flake8", "--pylint", "--black", "--isort",
    ] {
        let p = ini(&format!("addopts = {flag}\n"));
        assert!(p.is_test_file("pkg/helpers.py"), "{flag}");
        assert!(!p.is_test_file("pkg/data.json"), "{flag}");
        assert!(!p.is_test_file("node_modules/x.py"), "{flag}");
    }
}
