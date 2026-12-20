mod support;

use soll_pytest_config::UnreadEntryPoints;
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
        ("pytest.ini", "[pytest]\naddopts = --confcutdir=sub\n"),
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
    ]);
    assert_eq!(p.sys_path_roots("pkg/sub/test_x.py"), vec!["."]);
    let p = projects(&[("pytest.ini", "[pytest]\n"), ("loose/test_y.py", "")]);
    assert_eq!(p.sys_path_roots("loose/test_y.py"), vec!["loose", "."]);
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = --import-mode=append\n"),
        ("loose/test_y.py", ""),
    ]);
    assert_eq!(p.sys_path_roots("loose/test_y.py"), vec!["loose", "."]);
}

#[test]
fn sys_path_roots_include_the_directory_of_each_conftest() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\n"),
        ("tests/conftest.py", ""),
        ("tests/helpers.py", ""),
        ("tests/unit/test_a.py", ""),
    ]);
    let roots = p.sys_path_roots("tests/unit/test_a.py");
    assert!(roots.contains(&"tests".to_string()), "{roots:?}");
    assert!(roots.contains(&"tests/unit".to_string()), "{roots:?}");
}

#[test]
fn sys_path_roots_include_the_directories_of_other_collected_files() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\n"),
        ("other/shared.py", ""),
        ("other/test_o.py", ""),
        ("other/conftest.py", ""),
        ("tests/unit/test_z.py", ""),
    ]);
    let roots = p.sys_path_roots("tests/unit/test_z.py");
    assert!(roots.contains(&"other".to_string()), "{roots:?}");
}

#[test]
fn sys_path_roots_skip_directories_that_pytest_does_not_enter() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\n"),
        ("node_modules/pkg/test_n.py", ""),
        ("tests/test_z.py", ""),
    ]);
    assert_eq!(p.sys_path_roots("tests/test_z.py"), vec!["tests", "."]);
}

#[test]
fn importlib_mode_adds_only_the_run_directory() {
    let p = projects(&[
        (
            "pytest.ini",
            "[pytest]\naddopts = --import-mode=importlib\n",
        ),
        ("tests/conftest.py", ""),
        ("other/test_o.py", ""),
        ("tests/test_a.py", ""),
    ]);
    assert_eq!(p.sys_path_roots("tests/test_a.py"), vec!["."]);
}

#[test]
fn session_conftests_list_conftests_of_other_directories() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\n"),
        ("a/conftest.py", ""),
        ("b/conftest.py", ""),
        ("b/test_b.py", ""),
    ]);
    assert_eq!(
        p.session_conftests("b/test_b.py"),
        vec!["a/conftest.py", "b/conftest.py"]
    );
}

#[test]
fn session_conftests_skip_directories_that_pytest_does_not_enter() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\n"),
        ("node_modules/pkg/conftest.py", ""),
        ("b/conftest.py", ""),
        ("b/test_b.py", ""),
    ]);
    assert_eq!(p.session_conftests("b/test_b.py"), vec!["b/conftest.py"]);
}

#[test]
fn session_conftests_follow_testpaths() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\ntestpaths = tests\n"),
        ("conftest.py", ""),
        ("src/conftest.py", ""),
        ("tests/conftest.py", ""),
        ("tests/sub/conftest.py", ""),
        ("tests/test_t.py", ""),
    ]);
    assert_eq!(
        p.session_conftests("tests/test_t.py"),
        vec!["conftest.py", "tests/conftest.py", "tests/sub/conftest.py"]
    );
}

#[test]
fn pythonpath_entries_are_relative_to_the_config_directory() {
    let p = projects(&[
        ("proj/pytest.ini", "[pytest]\npythonpath = src ../shared\n"),
        ("proj/tests/test_x.py", ""),
    ]);
    assert_eq!(
        p.sys_path_roots("proj/tests/test_x.py"),
        vec!["proj/tests", ".", "proj", "proj/src", "shared"]
    );
}

#[test]
fn pythonpath_entries_outside_the_repository_are_dropped() {
    let p = projects(&[("pytest.ini", "[pytest]\npythonpath = ../outside .\n")]);
    assert_eq!(p.sys_path_roots("test_x.py"), vec!["."]);
}

#[test]
fn importlib_mode_uses_only_pythonpath_and_the_run_directory() {
    let p = projects(&[(
        "pytest.ini",
        "[pytest]\naddopts = --import-mode=importlib\npythonpath = src\n",
    )]);
    assert_eq!(p.sys_path_roots("tests/test_x.py"), vec![".", "src"]);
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
fn plugin_modules_come_from_setup_cfg_entry_points() {
    let p = projects(&[
        (
            "setup.cfg",
            "[options.entry_points]\npytest11 =\n    one = pkg.plug\n    two = pkg.other:hook [extra]\n",
        ),
        (
            "tools/setup.cfg",
            "[options.entry_points]\npytest11 = three = tools.plug\n",
        ),
    ]);
    let modules: Vec<&str> = p
        .plugin_modules()
        .iter()
        .map(|m| m.module.as_str())
        .collect();
    assert_eq!(modules, vec!["pkg.other", "pkg.plug", "tools.plug"]);
}

#[test]
fn plugin_modules_come_from_poetry_plugins() {
    let p = projects(&[(
        "pyproject.toml",
        "[tool.poetry.plugins.\"pytest11\"]\npoet = \"poet.plugin:hook\"\n",
    )]);
    assert_eq!(p.plugin_modules()[0].module, "poet.plugin");
    assert_eq!(p.plugin_modules()[0].declared_in, "pyproject.toml");
}

#[test]
fn plugin_modules_come_from_flit_entry_points() {
    let p = projects(&[(
        "pyproject.toml",
        "[tool.flit.entrypoints.pytest11]\nflat = \"flat.plugin\"\n",
    )]);
    assert_eq!(p.plugin_modules()[0].module, "flat.plugin");
    assert!(p.unread_entry_points().is_empty());
}

#[test]
fn entry_points_file_of_setup_cfg_is_unread_with_its_reference() {
    let p = projects(&[(
        "plugins/p/setup.cfg",
        "[options]\nentry_points = file: ep.cfg\n",
    )]);
    let unread = UnreadEntryPoints {
        declared_in: "plugins/p/setup.cfg".to_string(),
        references: vec!["plugins/p/ep.cfg".to_string()],
    };
    assert_eq!(p.unread_entry_points(), [unread]);
    assert!(p.plugin_modules().is_empty());
}

#[test]
fn setup_py_with_entry_points_is_unread() {
    let p = projects(&[("setup.py", "setup(entry_points=ENTRY_POINTS)\n")]);
    assert_eq!(p.unread_entry_points()[0].declared_in, "setup.py");
}

#[test]
fn setup_py_with_pytest11_gives_a_diagnostic() {
    let p = projects(&[(
        "setup.py",
        "setup(entry_points={\"pytest11\": [\"p = pkg.plug\"]})\n",
    )]);
    assert_eq!(p.diagnostics()[0].file, "setup.py");
    assert!(p.diagnostics()[0].reason.contains("pytest11"));
}

#[test]
fn plugin_modules_keep_each_declaring_file() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = -p shared.plugin\n"),
        ("a/pytest.ini", "[pytest]\naddopts = -p shared.plugin\n"),
    ]);
    let declared: Vec<&str> = p
        .plugin_modules()
        .iter()
        .map(|m| m.declared_in.as_str())
        .collect();
    assert_eq!(declared, vec!["a/pytest.ini", "pytest.ini"]);
}

#[test]
fn plugin_modules_are_empty_without_plugins() {
    assert!(ini("").plugin_modules().is_empty());
}

#[test]
fn invalid_entry_point_table_gives_a_diagnostic() {
    let p = projects(&[("pyproject.toml", "[project.entry-points.pytest11]\nx = 3\n")]);
    assert_eq!(p.diagnostics()[0].file, "pyproject.toml");
    assert_eq!(p.unread_entry_points()[0].declared_in, "pyproject.toml");
}

#[test]
fn sys_path_roots_include_the_directory_of_a_run_next_to_a_config_named_file() {
    let p = projects(&[
        ("packages/foo/pyproject.toml", "[project]\nname = \"foo\"\n"),
        ("packages/foo/helper.py", ""),
        ("packages/foo/tests/test_a.py", ""),
    ]);
    let roots = p.sys_path_roots("packages/foo/tests/test_a.py");
    assert!(roots.contains(&"packages/foo".to_string()), "{roots:?}");
}

#[test]
fn session_conftests_include_a_test_directory_that_norecursedirs_skips() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\nnorecursedirs = testdata data\n"),
        ("testdata/conftest.py", ""),
        ("data/conftest.py", ""),
        ("pkg/testdata/conftest.py", ""),
        ("pkg/test_p.py", ""),
        ("tests/test_a.py", ""),
    ]);
    assert_eq!(
        p.session_conftests("tests/test_a.py"),
        vec!["testdata/conftest.py"]
    );
    let roots = p.sys_path_roots("tests/test_a.py");
    assert!(roots.contains(&"testdata".to_string()), "{roots:?}");
    assert!(!roots.contains(&"data".to_string()), "{roots:?}");
    assert!(!roots.contains(&"pkg/testdata".to_string()), "{roots:?}");
}

#[test]
fn session_conftests_include_a_test_directory_below_a_testpaths_entry() {
    let p = projects(&[
        (
            "pytest.ini",
            "[pytest]\nnorecursedirs = testdata data\ntestpaths = tests\n",
        ),
        ("testdata/conftest.py", ""),
        ("data/conftest.py", ""),
        ("tests/testdata/conftest.py", ""),
        ("tests/data/conftest.py", ""),
        ("tests/test_a.py", ""),
    ]);
    assert_eq!(
        p.session_conftests("tests/test_a.py"),
        vec!["tests/testdata/conftest.py"]
    );
}

#[test]
fn pythonpath_can_be_overridden_in_addopts() {
    let p = projects(&[(
        "pytest.ini",
        "[pytest]\naddopts = -o pythonpath=lib\npythonpath = src\n",
    )]);
    let roots = p.sys_path_roots("tests/test_x.py");
    assert!(roots.contains(&"lib".to_string()), "{roots:?}");
    assert!(roots.contains(&"src".to_string()), "{roots:?}");
}

#[test]
fn config_files_list_an_option_file_named_in_addopts() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = @pytest-args.txt\n"),
        ("pytest-args.txt", "--doctest-modules\n"),
        ("pkg/lib.py", ""),
    ]);
    assert_eq!(
        p.config_files("pkg/lib.py"),
        vec!["pytest.ini", "pytest-args.txt"]
    );
}

#[test]
fn checker_config_files_are_config_files() {
    for (flag, names) in [
        ("--flake8", vec![".flake8"]),
        ("--mypy", vec!["mypy.ini", ".mypy.ini"]),
        ("--mypy-config-file=cfg.ini", vec!["mypy.ini", ".mypy.ini"]),
        ("--ruff", vec!["ruff.toml", ".ruff.toml"]),
        (
            "--pylint",
            vec![".pylintrc", "pylintrc", "pylintrc.toml", ".pylintrc.toml"],
        ),
        ("--isort", vec![".isort.cfg", ".editorconfig"]),
        (
            "--pydocstyle",
            vec![
                ".pydocstyle",
                ".pydocstyle.ini",
                ".pydocstylerc",
                ".pydocstylerc.ini",
                ".pep257",
            ],
        ),
    ] {
        let mut files = vec![(
            "pytest.ini".to_string(),
            format!("[pytest]\naddopts = {flag}\n"),
        )];
        files.push(("pkg/a.py".to_string(), String::new()));
        files.extend(names.iter().map(|name| (name.to_string(), String::new())));
        let refs: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let listed = projects(&refs).config_files("pkg/a.py");
        for name in &names {
            assert!(listed.contains(&name.to_string()), "{flag}: {listed:?}");
        }
    }
}

#[test]
fn checker_config_files_need_the_matching_flag() {
    let tracked = [
        (".flake8", ""),
        ("mypy.ini", ""),
        ("ruff.toml", ""),
        (".pylintrc", ""),
        (".isort.cfg", ""),
        ("pkg/a.py", ""),
    ];
    let mut without_flags = vec![("pytest.ini", "[pytest]\n")];
    without_flags.extend(tracked);
    assert_eq!(
        projects(&without_flags).config_files("pkg/a.py"),
        vec!["pytest.ini"]
    );
    let mut flake8_only = vec![("pytest.ini", "[pytest]\naddopts = --flake8\n")];
    flake8_only.extend(tracked);
    assert_eq!(
        projects(&flake8_only).config_files("pkg/a.py"),
        vec!["pytest.ini", ".flake8"]
    );
}

#[test]
fn a_checker_config_file_in_an_ancestor_directory_is_listed() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = --ruff\n"),
        ("pkg/.ruff.toml", ""),
        ("pkg/sub/a.py", ""),
    ]);
    assert!(p
        .config_files("pkg/sub/a.py")
        .contains(&"pkg/.ruff.toml".to_string()));
}

#[test]
fn a_plugin_named_in_an_option_file_is_not_a_plugin_module() {
    let p = projects(&[
        ("pytest.ini", "[pytest]\naddopts = @args.txt\n"),
        ("args.txt", "-p tools.plug\n"),
    ]);
    assert!(p.plugin_modules().is_empty());
    assert!(!p.config_for("x.py").unwrap().parsed);
}

#[test]
fn an_option_file_is_read_from_the_directory_of_the_run() {
    let p = projects(&[
        ("a/pytest.ini", "[pytest]\naddopts = @args.txt\n"),
        ("a/b/tox.ini", "[tox]\n"),
        ("a/b/args.txt", ""),
        ("a/b/test_x.py", ""),
    ]);
    assert!(p
        .config_files("a/b/test_x.py")
        .contains(&"a/b/args.txt".to_string()));
}

#[test]
fn config_files_include_the_config_of_a_session_that_starts_outside_the_path() {
    let p = projects(&[
        (
            "proj/pytest.ini",
            "[pytest]\ntestpaths = ../shared/tests\naddopts = --flake8\n",
        ),
        ("proj/.flake8", ""),
        ("shared/tests/test_x.py", ""),
    ]);
    let listed = p.config_files("shared/tests/test_x.py");
    assert!(
        listed.contains(&"proj/pytest.ini".to_string()),
        "{listed:?}"
    );
    assert!(listed.contains(&"proj/.flake8".to_string()), "{listed:?}");
}

#[test]
fn session_conftests_include_a_conftest_above_a_root_outside_the_config_directory() {
    let p = projects(&[
        (
            "pyproject.toml",
            "[tool.pytest.ini_options]\ntestpaths = [\"app/tests\"]\n",
        ),
        (
            "app/pytest.ini",
            "[pytest]\ntestpaths = tests ../lib/tests\n",
        ),
        ("app/tests/test_a.py", ""),
        ("lib/conftest.py", ""),
        ("lib/tests/test_l.py", ""),
    ]);
    assert!(p
        .session_conftests("app/tests/test_a.py")
        .contains(&"lib/conftest.py".to_string()));
}

#[test]
fn files_with_the_same_sys_path_key_get_the_same_sys_path_roots() {
    let p = projects(&[
        (
            "proj/pytest.ini",
            "[pytest]\ntestpaths = tests ../shared/tests\n",
        ),
        ("proj/tests/test_a.py", ""),
        ("shared/tests/test_b.py", ""),
        ("shared/tests/conftest.py", ""),
        ("shared/conftest.py", ""),
        ("shared/helper.py", ""),
        ("shared/tests/sub/test_c.py", ""),
    ]);
    let paths = [
        "proj/tests/test_a.py",
        "shared/tests/test_b.py",
        "shared/tests/conftest.py",
        "shared/conftest.py",
        "shared/helper.py",
        "shared/tests/sub/test_c.py",
    ];
    for left in paths {
        for right in paths {
            if p.sys_path_key(left) == p.sys_path_key(right) {
                assert_eq!(
                    p.sys_path_roots(left),
                    p.sys_path_roots(right),
                    "{left} {right}"
                );
            }
        }
    }
    assert_ne!(
        p.sys_path_key("shared/conftest.py"),
        p.sys_path_key("shared/helper.py")
    );
}
