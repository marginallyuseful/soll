mod support;

use support::{ini_with_files, projects};

#[test]
fn a_path_in_addopts_is_an_initial_path() {
    let p = ini_with_files(
        "addopts = src tests/check_smoke.py\ntestpaths = tests\n",
        &["src/test_s.py", "tests/check_smoke.py", "tests/test_t.py"],
    );
    assert!(p.is_test_file("src/test_s.py"));
    assert!(p.is_test_file("tests/check_smoke.py"));
    assert!(!p.is_test_file("tests/test_t.py"));
}

#[test]
fn an_initial_path_is_relative_to_the_config_directory() {
    let p = projects(&[
        ("proj/pytest.ini", "[pytest]\naddopts = tests/check_a.py\n"),
        ("proj/tests/check_a.py", ""),
        ("proj/tests/check_b.py", ""),
    ]);
    assert!(p.is_test_file("proj/tests/check_a.py"));
    assert!(!p.is_test_file("proj/tests/check_b.py"));
}

#[test]
fn the_separate_value_of_a_known_option_is_not_a_path() {
    let p = ini_with_files(
        "addopts = --ignore src -k tests -m src\ntestpaths = tests\n",
        &["src/test_s.py", "tests/test_t.py"],
    );
    assert!(p.is_test_file("tests/test_t.py"));
    assert!(!p.is_test_file("src/test_s.py"));
}

#[test]
fn a_word_of_an_override_with_a_space_is_an_initial_path() {
    let p = ini_with_files(
        "addopts = -o testpaths=a b\n",
        &["a/test_a.py", "b/test_b.py", "c/test_c.py"],
    );
    assert!(p.is_test_file("b/test_b.py"));
    assert!(!p.is_test_file("a/test_a.py"));
    assert!(!p.is_test_file("c/test_c.py"));
}

#[test]
fn a_word_after_an_unknown_option_is_read_as_a_value_and_as_a_path() {
    let p = ini_with_files(
        "addopts = --frobnicate src\ntestpaths = tests\n",
        &["src/test_s.py", "tests/test_t.py", "other/test_o.py"],
    );
    assert!(p.is_test_file("src/test_s.py"));
    assert!(p.is_test_file("tests/test_t.py"));
    assert!(!p.is_test_file("other/test_o.py"));
}

#[test]
fn a_word_after_an_unknown_option_that_names_no_path_changes_nothing() {
    let p = ini_with_files(
        "addopts = -n 4\ntestpaths = tests\n",
        &["src/test_s.py", "tests/test_t.py"],
    );
    assert!(p.is_test_file("tests/test_t.py"));
    assert!(!p.is_test_file("src/test_s.py"));
}

#[test]
fn each_word_after_an_unknown_option_is_read_as_a_value_and_as_a_path() {
    let p = ini_with_files(
        "addopts = --plugin-list a tests2\ntestpaths = tests\n",
        &["a/test_a.py", "tests2/test_t2.py", "tests/test_t.py"],
    );
    assert!(p.is_test_file("tests/test_t.py"));
    assert!(p.is_test_file("tests2/test_t2.py"));
}

#[test]
fn a_path_in_addopts_that_does_not_exist_keeps_the_testpaths() {
    let p = ini_with_files(
        "addopts = missing\ntestpaths = tests\n",
        &["src/test_s.py", "tests/test_t.py"],
    );
    assert!(p.is_test_file("tests/test_t.py"));
    assert!(!p.is_test_file("src/test_s.py"));
}

#[test]
fn pyargs_entries_stay_initial_paths() {
    let p = ini_with_files(
        "addopts = --pyargs\ntestpaths = pkg.smoke\n",
        &["pkg/__init__.py", "pkg/smoke.py", "pkg/test_other.py"],
    );
    assert!(p.is_test_file("pkg/smoke.py"));
    assert!(!p.is_test_file("pkg/test_other.py"));
}

#[test]
fn a_pyargs_module_in_addopts_is_an_initial_path() {
    let p = ini_with_files(
        "addopts = --pyargs pkg.smoke\n",
        &["pkg/__init__.py", "pkg/smoke.py", "pkg/test_other.py"],
    );
    assert!(p.is_test_file("pkg/smoke.py"));
    assert!(!p.is_test_file("pkg/test_other.py"));
}

#[test]
fn a_pyargs_module_resolves_through_pythonpath() {
    let p = projects(&[
        (
            "proj/pytest.ini",
            "[pytest]\naddopts = --pyargs\npythonpath = ../lib\ntestpaths = mypkg\npython_files = check_*.py\n",
        ),
        ("lib/mypkg/__init__.py", ""),
        ("lib/mypkg/check_a.py", ""),
        ("lib/mypkg/helper.py", ""),
    ]);
    assert!(p.is_test_file("lib/mypkg/check_a.py"));
    assert!(!p.is_test_file("lib/mypkg/helper.py"));
}

#[test]
fn pyargs_keeps_the_existing_entries_as_conftest_anchors() {
    let p = projects(&[
        (
            "pytest.ini",
            "[pytest]\naddopts = --pyargs\ntestpaths = tests\nnorecursedirs = testdata\n",
        ),
        ("tests/testdata/conftest.py", ""),
        ("testdata/conftest.py", ""),
        ("tests/test_a.py", ""),
    ]);
    assert_eq!(
        p.session_conftests("tests/test_a.py"),
        vec!["tests/testdata/conftest.py"]
    );
}

#[test]
fn a_pyargs_entry_that_does_not_resolve_gives_a_diagnostic_and_the_whole_directory() {
    let p = ini_with_files(
        "addopts = --pyargs\ntestpaths = missing.mod\n",
        &["src/test_s.py"],
    );
    assert!(p.is_test_file("src/test_s.py"));
    let diagnostic = p
        .diagnostics()
        .iter()
        .find(|d| d.reason.contains("missing.mod"))
        .expect("a diagnostic names the entry");
    assert_eq!(diagnostic.file, "pytest.ini");
}

#[test]
fn initial_paths_outside_a_config_directory_are_the_testpaths_and_addopts_paths_outside_it() {
    let p = projects(&[
        (
            "pkg/pytest.ini",
            "[pytest]\ntestpaths = sub ../shared/* ../other\naddopts = --import-mode=importlib\n",
        ),
        ("pkg/sub/test_y.py", ""),
        ("shared/a/test_a.py", ""),
        ("shared/test_top.py", ""),
        ("other/test_o.py", ""),
        (
            "cli/pytest.ini",
            "[pytest]\naddopts = ../shared/test_top.py tests\n",
        ),
        ("cli/tests/test_c.py", ""),
    ]);
    assert_eq!(
        p.initial_paths_outside("pkg"),
        ["other", "shared/a", "shared/test_top.py"]
            .map(String::from)
            .into()
    );
    assert_eq!(
        p.initial_paths_outside("cli"),
        ["shared/test_top.py"].map(String::from).into()
    );
    assert!(p.initial_paths_outside("shared").is_empty());
}
