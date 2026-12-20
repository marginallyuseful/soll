//! Fixture definitions, parametrize names and sites whose path comes from a fixture parameter.

mod python_support;

use std::collections::HashMap;

use python_support::{parse, parse_at, Parsed};
use soll_parser::python::{
    PythonFixtureValue, PythonSiteClass, PythonSiteKind, PYTHON_COMPUTED_FIXTURE_NAMES,
    PYTHON_FIXTURES, PYTHON_PARAMETRIZED,
};

const FLASK_LIKE: &str = "import os\nimport pytest\n\n@pytest.fixture\ndef modules_tmp_path(tmp_path, monkeypatch):\n    rv = tmp_path / \"modules_tmp\"\n    rv.mkdir()\n    return rv\n\n@pytest.fixture\ndef modules_tmp_path_prefix(modules_tmp_path, monkeypatch):\n    return modules_tmp_path\n\n@pytest.fixture\ndef site_packages(modules_tmp_path, monkeypatch):\n    py_dir = \"python3\"\n    rv = modules_tmp_path / \"lib\" / py_dir / \"site-packages\"\n    rv.mkdir(parents=True)\n    monkeypatch.syspath_prepend(os.fspath(rv))\n    return rv\n";

const CONFTEST: &str = "tests/conftest.py";

fn fixtures(parsed: &Parsed) -> HashMap<String, Vec<PythonFixtureValue>> {
    parsed
        .file
        .annotations
        .get(&PYTHON_FIXTURES)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, values)| {
            let values = values.iter().map(|value| PythonFixtureValue::decode(value));
            (name, values.collect())
        })
        .collect()
}

fn parametrized(parsed: &Parsed) -> Vec<String> {
    let mut names = parsed
        .file
        .annotations
        .get(&PYTHON_PARAMETRIZED)
        .unwrap_or_default();
    names.sort();
    names
}

fn computed_names(parsed: &Parsed) -> bool {
    parsed
        .file
        .annotations
        .get(&PYTHON_COMPUTED_FIXTURE_NAMES)
        .unwrap_or_default()
}

fn sys_path_classes(parsed: &Parsed) -> Vec<Option<PythonSiteClass>> {
    parsed
        .sites()
        .into_iter()
        .filter(|(kind, _)| *kind == PythonSiteKind::SysPathEdit)
        .map(|(_, class)| class)
        .collect()
}

fn fixture_param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::FixtureParam {
        function: function.to_string(),
        parameter: parameter.to_string(),
    })
}

mod definitions {
    use super::*;

    #[test]
    fn fixture_values_are_temporary_parameters_or_other() {
        let found = fixtures(&parse(FLASK_LIKE));
        assert_eq!(
            found["modules_tmp_path"],
            vec![PythonFixtureValue::Temporary]
        );
        assert_eq!(
            found["modules_tmp_path_prefix"],
            vec![PythonFixtureValue::Parameter(
                "modules_tmp_path".to_string()
            )]
        );
        assert_eq!(found["site_packages"], vec![PythonFixtureValue::Other]);
    }

    #[test]
    fn fixture_name_argument_names_the_fixture() {
        let found = fixtures(&parse(
            "import pytest\n@pytest.fixture(name=\"data\")\ndef make_data(tmp_path):\n    yield tmp_path / \"d\"\n",
        ));
        assert_eq!(found["data"], vec![PythonFixtureValue::Temporary]);
        assert!(!found.contains_key("make_data"));
    }

    #[test]
    fn fixture_with_a_repository_return_is_other() {
        let found = fixtures(&parse(
            "import pytest\nfrom pathlib import Path\n@pytest.fixture\ndef data():\n    return Path(__file__).parent / \"data\"\n",
        ));
        assert_eq!(found["data"], vec![PythonFixtureValue::Other]);
    }

    #[test]
    fn fixture_with_one_repository_return_is_other() {
        let found = fixtures(&parse(
            "import pytest\nfrom pathlib import Path\n@pytest.fixture\ndef data(tmp_path, flag):\n    if flag:\n        return tmp_path\n    return Path(__file__).parent\n",
        ));
        assert_eq!(found["data"], vec![PythonFixtureValue::Other]);
    }

    #[test]
    fn computed_fixture_name_sets_the_flag() {
        let parsed = parse(
            "import pytest\nNAME = compute()\n@pytest.fixture(name=NAME)\ndef data(tmp_path):\n    return tmp_path\n",
        );
        assert!(computed_names(&parsed));
    }

    #[test]
    fn fixture_call_outside_a_decorator_sets_the_flag() {
        let parsed = parse(
            "import pytest\ndef make(tmp_path):\n    return tmp_path\nmodules_tmp_path = pytest.fixture(make)\n",
        );
        assert!(computed_names(&parsed));
    }

    #[test]
    fn plain_helper_is_no_fixture() {
        let found = fixtures(&parse("def data(tmp_path):\n    return tmp_path\n"));
        assert!(found.is_empty());
    }
}

mod parametrize {
    use super::*;

    #[test]
    fn mark_and_metafunc_names_are_recorded() {
        let parsed = parse(
            "import pytest\n@pytest.mark.parametrize(\"a, b\", [(1, 2)])\ndef test_x(a, b):\n    pass\ndef pytest_generate_tests(metafunc):\n    metafunc.parametrize([\"c\"], [1])\npytestmark = pytest.mark.parametrize(argnames=(\"d\",), argvalues=[1])\n",
        );
        assert_eq!(parametrized(&parsed), vec!["a", "b", "c", "d"]);
        assert!(!computed_names(&parsed));
    }

    #[test]
    fn computed_argnames_set_the_flag() {
        let parsed =
            parse("def pytest_generate_tests(metafunc):\n    metafunc.parametrize(names(), [1])\n");
        assert!(computed_names(&parsed));
    }
}

mod sites {
    use super::*;

    #[test]
    fn sys_path_edit_from_a_temporary_fixture_parameter_keeps_the_names() {
        let parsed = parse_at(CONFTEST, FLASK_LIKE);
        assert_eq!(
            sys_path_classes(&parsed),
            vec![fixture_param("site_packages", "modules_tmp_path")]
        );
    }

    #[test]
    fn sys_path_edit_without_a_fixture_definition_in_the_module_stays() {
        let parsed = parse_at(
            CONFTEST,
            "import os, pytest\n@pytest.fixture\ndef site_packages(modules_tmp_path, monkeypatch):\n    monkeypatch.syspath_prepend(os.fspath(modules_tmp_path / \"lib\"))\n",
        );
        assert_eq!(sys_path_classes(&parsed), vec![None]);
    }

    #[test]
    fn sys_path_edit_in_a_plain_helper_stays() {
        let parsed = parse_at(CONFTEST, &format!(
            "{FLASK_LIKE}def helper(modules_tmp_path):\n    import sys\n    sys.path.insert(0, str(modules_tmp_path))\n"
        ));
        assert_eq!(
            sys_path_classes(&parsed),
            vec![fixture_param("site_packages", "modules_tmp_path"), None]
        );
    }

    #[test]
    fn sys_path_edit_from_a_parameter_with_a_default_stays() {
        let parsed = parse_at(CONFTEST, &format!(
            "{FLASK_LIKE}@pytest.fixture\ndef other(monkeypatch, modules_tmp_path=None):\n    monkeypatch.syspath_prepend(str(modules_tmp_path))\n"
        ));
        assert_eq!(
            sys_path_classes(&parsed),
            vec![fixture_param("site_packages", "modules_tmp_path"), None]
        );
    }

    #[test]
    fn sys_path_edit_from_an_environment_path_in_a_fixture_stays() {
        let parsed = parse_at(CONFTEST, &format!(
            "{FLASK_LIKE}@pytest.fixture\ndef other(monkeypatch, modules_tmp_path):\n    monkeypatch.syspath_prepend(os.environ[\"LIB\"])\n"
        ));
        assert_eq!(
            sys_path_classes(&parsed),
            vec![fixture_param("site_packages", "modules_tmp_path"), None]
        );
    }

    #[test]
    fn sys_path_edit_in_a_plugin_module_stays() {
        let parsed = parse_at("tests/fixtures.py", FLASK_LIKE);
        assert_eq!(sys_path_classes(&parsed), vec![None]);
    }

    #[test]
    fn sys_path_edit_in_a_conftest_and_a_test_module_keeps_the_names() {
        for path in [
            "tests/conftest.py",
            "tests/test_site.py",
            "tests/site_test.py",
        ] {
            let parsed = parse_at(path, FLASK_LIKE);
            assert_eq!(
                sys_path_classes(&parsed),
                vec![fixture_param("site_packages", "modules_tmp_path")],
                "{path}"
            );
        }
    }
}
