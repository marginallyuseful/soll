mod support;

use support::{ini, projects};

fn settings(p: &soll_pytest_config::PytestProjects) -> &soll_pytest_config::Settings {
    &p.config_for("x.py").unwrap().settings
}

#[test]
fn defaults_apply_when_keys_are_absent() {
    let p = ini("");
    let s = settings(&p);
    assert_eq!(s.python_files, vec!["test_*.py", "*_test.py"]);
    assert_eq!(
        s.norecursedirs,
        vec![
            "*.egg",
            ".*",
            "_darcs",
            "build",
            "CVS",
            "dist",
            "node_modules",
            "venv",
            "{arch}"
        ]
    );
    assert!(s.testpaths.is_empty());
    assert!(s.pythonpath.is_empty());
}

#[test]
fn indented_line_continues_the_value() {
    let p = ini("testpaths =\n    one\n    two\n");
    assert_eq!(settings(&p).testpaths, vec!["one", "two"]);
}

#[test]
fn comment_lines_are_skipped_also_inside_a_continuation() {
    let p = ini("testpaths = one\n# note\n    ; note\n    two\n; other\n");
    assert_eq!(settings(&p).testpaths, vec!["one", "two"]);
}

#[test]
fn inline_comment_is_part_of_the_value() {
    let p = ini("testpaths = one # two\n");
    assert_eq!(settings(&p).testpaths, vec!["one", "#", "two"]);
}

#[test]
fn empty_value_is_an_empty_list() {
    let p = ini("python_files =\n");
    assert!(settings(&p).python_files.is_empty());
    assert!(!p.is_test_file("test_a.py"));
}

#[test]
fn colon_works_as_separator() {
    let p = ini("testpaths: one\n");
    assert_eq!(settings(&p).testpaths, vec!["one"]);
}

#[test]
fn equals_sign_before_a_colon_wins() {
    let p = ini("testpaths = a:b\n");
    assert_eq!(settings(&p).testpaths, vec!["a:b"]);
}

#[test]
fn no_interpolation() {
    let p = ini("testpaths = %(here)s/tests\n");
    assert_eq!(settings(&p).testpaths, vec!["%(here)s/tests"]);
}

#[test]
fn duplicate_key_gives_a_diagnostic() {
    let p = ini("testpaths = a\ntestpaths = b\n");
    assert!(p.diagnostics()[0].reason.contains("duplicate"));
}

#[test]
fn line_without_separator_gives_a_diagnostic() {
    let p = ini("garbage\n");
    assert_eq!(p.diagnostics()[0].file, "pytest.ini");
}

#[test]
fn section_header_may_carry_a_comment() {
    let p = projects(&[("tox.ini", "[pytest] ; here\ntestpaths = a\n")]);
    assert_eq!(settings(&p).testpaths, vec!["a"]);
}

#[test]
fn pythonpath_and_norecursedirs_split_like_a_shell() {
    let p = ini("pythonpath = src \"my dir\"\nnorecursedirs = a b\n");
    assert_eq!(settings(&p).pythonpath, vec!["src", "my dir"]);
    assert_eq!(settings(&p).norecursedirs, vec!["a", "b"]);
}

#[test]
fn only_space_tab_and_line_breaks_separate_words() {
    let p = ini("testpaths = a\u{a0}b c\n");
    assert_eq!(settings(&p).testpaths, vec!["a\u{a0}b", "c"]);
}

#[test]
fn byte_order_mark_is_ignored() {
    let p = projects(&[(
        "pytest.ini",
        "\u{feff}[pytest]\npython_files = check_*.py\n",
    )]);
    assert!(p.diagnostics().is_empty());
    assert!(p.is_test_file("check_a.py"));
    assert!(!p.is_test_file("test_a.py"));
}

#[test]
fn carriage_return_ends_a_line() {
    let p = projects(&[("pytest.ini", "[pytest]\rpython_files = check_*.py\r")]);
    assert!(p.diagnostics().is_empty());
    assert!(p.is_test_file("check_a.py"));
    assert!(!p.is_test_file("test_a.py"));
}

#[test]
fn an_ini_file_that_does_not_parse_makes_every_file_a_test_file() {
    let p = projects(&[("pytest.ini", "[pytest]\ngarbage\n")]);
    assert_eq!(p.diagnostics().len(), 1);
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("docs/data.json"));
}

#[test]
fn a_toml_file_that_does_not_parse_makes_every_file_a_test_file() {
    let p = projects(&[(
        "pyproject.toml",
        "[tool.pytest.ini_options]\naddopts = = 1\n",
    )]);
    assert!(p.is_test_file("docs/data.json"));
}

#[test]
fn a_file_that_parses_keeps_its_own_patterns() {
    let p = ini("python_files = check_*.py\n");
    assert!(!p.is_test_file("docs/data.json"));
}

#[test]
fn toml_values_may_be_lists_or_strings() {
    let p = projects(&[(
        "pyproject.toml",
        "[tool.pytest.ini_options]\ntestpaths = [\"a\", \"b\"]\npython_files = \"x_*.py y_*.py\"\n",
    )]);
    assert_eq!(settings(&p).testpaths, vec!["a", "b"]);
    assert_eq!(settings(&p).python_files, vec!["x_*.py", "y_*.py"]);
}
