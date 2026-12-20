mod support;

use support::{ini, ini_with_files, projects};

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
    assert!(!p.is_test_file("pkg/other/a.txt"));
}

#[test]
fn pattern_with_slash_can_match_through_the_checkout_path() {
    let p = ini("python_files = tests/*.py\n");
    assert!(p.is_test_file("pkg/util.py"));
}

#[test]
fn star_inside_a_path_segment_can_match_through_the_checkout_path() {
    let p = ini("python_files = tests/a*b.py\n");
    assert!(p.is_test_file("yy/zb.py"));
    assert!(!p.is_test_file("yy/zb.txt"));
}

#[test]
fn python_files_apply_only_to_python_sources() {
    let p = ini("python_files = test_*\n");
    assert!(p.is_test_file("test_a.py"));
    assert!(!p.is_test_file("test_data.json"));
}

#[test]
fn star_also_matches_a_slash() {
    let p = ini("python_files = tests/*_x.py\n");
    assert!(p.is_test_file("tests/a/b/c_x.py"));
}

#[test]
fn question_mark_and_brackets_match() {
    let p = ini("python_files = t?_[!a]_*.py\n");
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
    let p = ini_with_files(
        "testpaths = tests unit/*\n",
        &[
            "tests/test_a.py",
            "tests/deep/test_a.py",
            "unit/one/test_a.py",
            "src/test_a.py",
            "testsX/test_a.py",
        ],
    );
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("tests/deep/test_a.py"));
    assert!(p.is_test_file("unit/one/test_a.py"));
    assert!(!p.is_test_file("src/test_a.py"));
    assert!(!p.is_test_file("testsX/test_a.py"));
}

#[test]
fn testpaths_are_relative_to_the_config_directory() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\npython_files = none_*.py\n"),
        (
            "pkg/pytest.ini",
            "[pytest]\npython_files = check_*.py\ntestpaths = tests\n",
        ),
        ("pkg/tests/check_a.py", ""),
        ("pkg/src/check_a.py", ""),
    ]);
    assert!(p.is_test_file("pkg/tests/check_a.py"));
    assert!(!p.is_test_file("pkg/src/check_a.py"));
}

#[test]
fn double_star_in_testpaths_matches_zero_or_more_directories() {
    let p = ini_with_files(
        "testpaths = **/tests\n",
        &[
            "tests/test_a.py",
            "pkg/b/tests/test_b.py",
            "src/test_s.py",
            ".hidden/tests/test_h.py",
        ],
    );
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("pkg/b/tests/test_b.py"));
    assert!(!p.is_test_file("src/test_s.py"));
    assert!(!p.is_test_file(".hidden/tests/test_h.py"));
}

#[test]
fn a_testpaths_entry_can_be_a_file() {
    let p = ini_with_files(
        "testpaths = tests/check_suite.py\n",
        &["tests/check_suite.py", "tests/test_x.py"],
    );
    assert!(p.is_test_file("tests/check_suite.py"));
    assert!(!p.is_test_file("tests/test_x.py"));
}

#[test]
fn a_testpaths_entry_with_a_doctest_suffix_is_a_doctest_item() {
    let p = ini_with_files(
        "testpaths = docs/notes.txt docs/page.rst\n",
        &["docs/notes.txt", "docs/page.rst", "docs/other.txt"],
    );
    assert!(p.is_test_file("docs/notes.txt"));
    assert!(p.is_test_file("docs/page.rst"));
    assert!(!p.is_test_file("docs/other.txt"));
}

#[test]
fn testpaths_without_a_match_fall_back_to_the_whole_directory() {
    let p = ini_with_files("testpaths = tests\n", &["src/test_s.py"]);
    assert!(p.is_test_file("src/test_s.py"));
}

#[test]
fn norecursedirs_does_not_apply_to_a_testpaths_entry() {
    let p = ini_with_files(
        "testpaths = build/tests\n",
        &["build/tests/test_b.py", "build/test_b.py"],
    );
    assert!(p.is_test_file("build/tests/test_b.py"));
    assert!(!p.is_test_file("build/test_b.py"));
}

#[test]
fn norecursedirs_applies_below_a_testpaths_entry() {
    let p = ini_with_files(
        "testpaths = build\n",
        &[
            "build/test_b.py",
            "build/ok/test_o.py",
            "build/dist/test_d.py",
        ],
    );
    assert!(p.is_test_file("build/test_b.py"));
    assert!(p.is_test_file("build/ok/test_o.py"));
    assert!(!p.is_test_file("build/dist/test_d.py"));
}

#[test]
fn a_virtualenv_as_a_testpaths_entry_is_collected() {
    let p = ini_with_files(
        "testpaths = env1\n",
        &[
            "env1/pyvenv.cfg",
            "env1/test_v.py",
            "env1/lib/test_w.py",
            "env1/sub/pyvenv.cfg",
            "env1/sub/test_x.py",
        ],
    );
    assert!(p.is_test_file("env1/test_v.py"));
    assert!(p.is_test_file("env1/lib/test_w.py"));
    assert!(!p.is_test_file("env1/sub/test_x.py"));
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
        "--mypy-report-style no-path",
    ] {
        let p = ini(&format!("addopts = {flag}\n"));
        assert!(p.is_test_file("pkg/helpers.py"), "{flag}");
        assert!(!p.is_test_file("pkg/data.json"), "{flag}");
        assert!(!p.is_test_file("node_modules/x.py"), "{flag}");
    }
}

#[test]
fn checker_flags_make_stub_files_test_files() {
    for flag in ["--mypy", "--mypy-config-file=mypy.ini", "--black"] {
        let p = ini(&format!("addopts = {flag}\n"));
        assert!(p.is_test_file("pkg/types.pyi"), "{flag}");
    }
    assert!(!ini("").is_test_file("pkg/types.pyi"));
}

#[test]
fn flake8_collects_the_suffixes_of_flake8_extensions() {
    let p = ini("addopts = --flake8\nflake8-extensions = .py .pyx\n");
    assert!(p.is_test_file("pkg/mod.pyx"));
    assert!(p.is_test_file("pkg/mod.py"));
    assert!(!p.is_test_file("pkg/data.json"));
    let without_flag = ini("flake8-extensions = .py .pyx\n");
    assert!(!without_flag.is_test_file("pkg/mod.pyx"));
}

#[test]
fn an_override_in_addopts_replaces_python_files_and_keeps_the_base_value() {
    for flag in [
        "-o python_files=check_*.py",
        "-opython_files=check_*.py",
        "-o=python_files=check_*.py",
        "--override-ini python_files=check_*.py",
        "--override-ini=python_files=check_*.py",
    ] {
        let p = ini_with_files(
            &format!("addopts = {flag}\n"),
            &["pkg/check_a.py", "pkg/test_b.py", "pkg/other.py"],
        );
        assert!(p.is_test_file("pkg/check_a.py"), "{flag}");
        assert!(p.is_test_file("pkg/test_b.py"), "{flag}");
        assert!(!p.is_test_file("pkg/other.py"), "{flag}");
    }
}

#[test]
fn the_last_override_of_a_key_wins() {
    let p = ini_with_files(
        "addopts = -o python_files=a_*.py -o python_files=b_*.py\n",
        &["pkg/a_x.py", "pkg/b_x.py"],
    );
    assert!(p.is_test_file("pkg/b_x.py"));
    assert!(!p.is_test_file("pkg/a_x.py"));
}

#[test]
fn an_override_of_testpaths_in_addopts_adds_its_directory() {
    let p = projects(&[
        (
            "pyproject.toml",
            "[tool.pytest.ini_options]\naddopts = [\"--override-ini=testpaths=other\"]\ntestpaths = [\"tests\"]\n",
        ),
        ("other/test_o.py", ""),
        ("tests/test_t.py", ""),
        ("src/test_s.py", ""),
    ]);
    assert!(p.is_test_file("other/test_o.py"));
    assert!(p.is_test_file("tests/test_t.py"));
    assert!(!p.is_test_file("src/test_s.py"));
}

#[test]
fn an_override_of_norecursedirs_in_addopts_replaces_the_default_exclusions() {
    let p = ini_with_files(
        "addopts = -o norecursedirs=skipme\n",
        &["build/test_a.py", "skipme/test_b.py"],
    );
    assert!(p.is_test_file("build/test_a.py"));
}

#[test]
fn an_override_of_addopts_in_addopts_has_no_effect() {
    let p = ini_with_files(
        "addopts = -o addopts=--doctest-modules -o python_files=lib.py\n",
        &["pkg/lib.py", "pkg/other.py"],
    );
    assert!(p.is_test_file("pkg/lib.py"));
    assert!(!p.is_test_file("pkg/other.py"));
}

#[test]
fn pyargs_resolves_testpaths_as_module_names() {
    let p = ini_with_files(
        "addopts = --pyargs\npythonpath = src\ntestpaths = tests mypkg\n",
        &[
            "tests/test_a.py",
            "src/mypkg/__init__.py",
            "src/mypkg/test_inner.py",
        ],
    );
    assert!(p.is_test_file("src/mypkg/test_inner.py"));
}

#[test]
fn an_option_file_in_addopts_makes_every_file_a_test() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = @pytest-args.txt\n"),
        ("pytest-args.txt", "--doctest-modules\n"),
        ("pkg/lib.py", ""),
    ]);
    assert!(p.is_test_file("pkg/lib.py"));
    assert!(!p.config_for("pkg/lib.py").unwrap().parsed);
    assert!(p.diagnostics()[0].reason.contains("@pytest-args.txt"));
}

#[test]
fn collect_in_virtualenv_walks_virtualenv_directories() {
    let p = ini_with_files(
        "addopts = --collect-in-virtualenv\n",
        &[
            "env1/pyvenv.cfg",
            "env1/test_v.py",
            "env2/conda-meta/history",
            "env2/test_w.py",
            "venv/test_x.py",
        ],
    );
    assert!(p.is_test_file("env1/test_v.py"));
    assert!(p.is_test_file("env2/test_w.py"));
    assert!(!p.is_test_file("venv/test_x.py"));
}

#[test]
fn question_mark_can_match_the_slash_before_the_relative_path() {
    let p = ini("python_files = */unit?check.py\n");
    assert!(p.is_test_file("check.py"));
}

#[test]
fn a_bracket_expression_can_match_the_slash_before_the_relative_path() {
    assert!(ini("python_files = */unit[/x]check.py\n").is_test_file("check.py"));
    assert!(ini("python_files = */unit[!a]check.py\n").is_test_file("check.py"));
    assert!(!ini("python_files = */unit[a]check.py\n").is_test_file("check.py"));
}

#[test]
fn a_config_directory_with_glob_characters_is_a_literal_prefix_of_testpaths() {
    let literal_directory_file = "pkg[1]/tests/test_a.py";
    let file_that_an_unescaped_pattern_would_select = "pkg1/tests/test_c.py";
    let p = projects(&[
        ("pytest.ini", "[pytest]\npython_files = check_*.py\n"),
        ("pkg[1]/pytest.ini", "[pytest]\ntestpaths = tests\n"),
        (literal_directory_file, ""),
        (file_that_an_unescaped_pattern_would_select, ""),
    ]);
    assert!(p.is_test_file(literal_directory_file));
    assert!(!p.is_test_file(file_that_an_unescaped_pattern_would_select));
}

#[test]
fn python_files_may_match_without_case() {
    assert!(ini_with_files("", &["tests/Test_login.py"]).is_test_file("tests/Test_login.py"));
    let p = ini_with_files(
        "python_files = Check_*.py\n",
        &["pkg/check_a.py", "pkg/CHECK_b.py"],
    );
    assert!(p.is_test_file("pkg/check_a.py"));
    assert!(p.is_test_file("pkg/CHECK_b.py"));
}

#[test]
fn a_pattern_with_a_slash_may_match_without_case() {
    let p = ini_with_files("python_files = Tests/check_a.py\n", &["tests/check_a.py"]);
    assert!(p.is_test_file("tests/check_a.py"));
}

#[test]
fn a_doctest_glob_may_match_without_case() {
    let p = ini("addopts = --doctest-glob=*.RST\n");
    assert!(p.is_test_file("docs/a.rst"));
}

#[test]
fn a_testpaths_literal_that_matches_only_without_case_keeps_the_whole_directory() {
    let p = ini_with_files("testpaths = Tests\n", &["tests/test_a.py", "src/test_s.py"]);
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("src/test_s.py"));
}

#[test]
fn a_testpaths_wildcard_that_matches_only_without_case_keeps_the_whole_directory() {
    let p = ini_with_files("testpaths = Te*\n", &["tests/test_a.py", "src/test_s.py"]);
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("src/test_s.py"));
}

#[test]
fn a_testpaths_entry_that_matches_with_case_prevents_the_fallback() {
    let p = ini_with_files(
        "testpaths = Tests docs\n",
        &["tests/test_a.py", "docs/test_d.py", "src/test_s.py"],
    );
    assert!(p.is_test_file("tests/test_a.py"));
    assert!(p.is_test_file("docs/test_d.py"));
    assert!(!p.is_test_file("src/test_s.py"));
}

#[test]
fn norecursedirs_stays_case_sensitive() {
    let p = ini_with_files("norecursedirs = Skip\n", &["skip/test_a.py"]);
    assert!(p.is_test_file("skip/test_a.py"));
}

#[test]
fn a_bracket_with_a_reversed_range_follows_cpython() {
    assert!(ini("python_files = test[?-/!].py\n").is_test_file("pkg/testa.py"));
}

#[test]
fn testpaths_may_point_outside_the_config_directory() {
    let p = projects(&[
        (
            "proj/pytest.ini",
            "[pytest]\ntestpaths = ../shared/tests\npython_files = check_*.py\n",
        ),
        ("shared/tests/check_x.py", ""),
        ("shared/check_y.py", ""),
    ]);
    assert!(p.is_test_file("shared/tests/check_x.py"));
    assert!(!p.is_test_file("shared/check_y.py"));
}

#[test]
fn doctest_glob_file_with_an_unread_suffix_is_reported() {
    let p = ini_with_files(
        "addopts = --doctest-glob=*.doctest\n",
        &["docs/usage.doctest", "docs/usage.rst"],
    );

    let reports: Vec<(&str, &str)> = p
        .diagnostics()
        .iter()
        .map(|d| (d.file.as_str(), d.reason.as_str()))
        .collect();
    assert_eq!(
        reports,
        [(
            "pytest.ini",
            "--doctest-glob: soll reads doctest examples only in .txt, .rst and .md files, \
             so it cannot see the imports of docs/usage.doctest"
        )]
    );
}

#[test]
fn doctest_glob_file_with_a_read_suffix_is_not_reported() {
    let p = ini_with_files(
        "addopts = --doctest-glob=*.rst --doctest-glob=*.md\n",
        &["docs/usage.rst", "docs/notes.md", "docs/test_a.txt"],
    );

    assert!(p.diagnostics().is_empty());
}
