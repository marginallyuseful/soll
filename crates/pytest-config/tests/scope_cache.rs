mod support;

use soll_pytest_config::PytestProjects;
use support::projects;

const PATHS_OF_ONE_DIRECTORY: [&str; 4] = [
    "shared/test_top.py",
    "shared/test_other.py",
    "shared/conftest.py",
    "shared/helper.py",
];

fn project_with_one_outside_test_file() -> PytestProjects {
    projects(&[
        (
            "proj/pytest.ini",
            "[pytest]\naddopts = ../shared/test_top.py tests\n",
        ),
        ("proj/tests/test_a.py", ""),
        ("shared/test_top.py", ""),
        ("shared/test_other.py", ""),
        ("shared/conftest.py", ""),
        ("shared/helper.py", ""),
        ("shared/pytest.ini", "[pytest]\n"),
    ])
}

#[test]
fn scope_cache_gives_the_answers_of_the_projects_for_each_path_of_one_directory() {
    let projects = project_with_one_outside_test_file();
    let cached = projects.with_scope_cache();

    for path in PATHS_OF_ONE_DIRECTORY {
        assert_eq!(
            cached.is_test_file(path),
            projects.is_test_file(path),
            "{path}"
        );
        assert_eq!(
            cached.session_conftests(path),
            projects.session_conftests(path),
            "{path}"
        );
        assert_eq!(
            cached.config_files(path),
            projects.config_files(path),
            "{path}"
        );
    }
}

#[test]
fn two_paths_of_one_directory_without_an_outside_session_have_equal_scopes() {
    let projects = project_with_one_outside_test_file();
    let cached = projects.with_scope_cache();

    assert_eq!(
        cached.config_files("shared/test_other.py"),
        cached.config_files("shared/helper.py")
    );
    assert_eq!(
        projects.config_files("shared/test_other.py"),
        projects.config_files("shared/helper.py")
    );
}

#[test]
fn an_outside_session_gives_one_path_of_a_directory_other_scopes() {
    let projects = project_with_one_outside_test_file();

    assert_ne!(
        projects.config_files("shared/test_top.py"),
        projects.config_files("shared/test_other.py")
    );
}
