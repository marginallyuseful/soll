//! Each module binding of a fixture name, aliased parametrize calls, temporary parameter uses,
//! cwd-anchored data arguments and the cap on argv steps.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{
    PythonFixtureValue, PythonPathAnchor, PythonPathKind, PythonSiteKind, PYTHON_FIXTURES,
    PYTHON_PARAMETRIZED, PYTHON_TEMP_PARAM_USES,
};

fn fixture_values(parsed: &Parsed, name: &str) -> Vec<PythonFixtureValue> {
    parsed
        .file
        .annotations
        .get(&PYTHON_FIXTURES)
        .unwrap_or_default()
        .remove(name)
        .unwrap_or_default()
        .iter()
        .map(|value| PythonFixtureValue::decode(value))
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

fn temp_param_uses(parsed: &Parsed) -> Vec<String> {
    parsed
        .file
        .annotations
        .get(&PYTHON_TEMP_PARAM_USES)
        .unwrap_or_default()
}

#[test]
fn an_import_alias_in_a_test_module_is_a_pseudo_definition() {
    let parsed = parse_at(
        "tests/test_a.py",
        "from helpers import repo_dir as X\n\n\ndef test_a(X):\n    assert X\n",
    );
    assert_eq!(fixture_values(&parsed, "X"), [PythonFixtureValue::Other]);
}

#[test]
fn a_module_assignment_def_and_class_in_a_conftest_are_pseudo_definitions() {
    let parsed = parse_at(
        "tests/conftest.py",
        "import pytest\n\ntmp_path = 1\n\n\ndef helper():\n    return 1\n\n\nclass Box:\n    pass\n\n\n@pytest.fixture\ndef real(tmp_path):\n    return tmp_path\n",
    );
    for name in ["pytest", "tmp_path", "helper", "Box"] {
        assert_eq!(
            fixture_values(&parsed, name),
            [PythonFixtureValue::Other],
            "{name}"
        );
    }
    assert_eq!(
        fixture_values(&parsed, "real"),
        [PythonFixtureValue::Parameter("tmp_path".to_string())]
    );
}

#[test]
fn a_module_binding_outside_test_modules_is_no_definition() {
    let parsed = parse_at(
        "pkg/helpers.py",
        "from os import sep as X\n\n\ndef helper():\n    return 1\n",
    );
    assert!(fixture_values(&parsed, "X").is_empty());
    assert!(fixture_values(&parsed, "helper").is_empty());
}

#[test]
fn an_assigned_parametrize_alias_gives_the_names() {
    let parsed = parse_at(
        "tests/test_a.py",
        "import pytest\n\nP = pytest.mark.parametrize\n\n\n@P(\"X\", [\"lib2\"])\ndef test_a(X):\n    assert X\n",
    );
    assert_eq!(parametrized(&parsed), ["X"]);
}

#[test]
fn an_imported_mark_alias_gives_the_names() {
    let parsed = parse_at(
        "tests/test_a.py",
        "from pytest import mark as m\n\n\n@m.parametrize(\"X, Y\", [(1, 2)])\ndef test_a(X, Y):\n    assert X\n",
    );
    assert_eq!(parametrized(&parsed), ["X", "Y"]);
}

#[test]
fn a_builtin_temporary_parameter_is_a_temp_param_use() {
    let parsed = parse_at(
        "tests/conftest.py",
        "import pytest\n\n\n@pytest.fixture\ndef lib(tmp_path):\n    rv = tmp_path / \"lib\"\n    return rv\n",
    );
    assert_eq!(temp_param_uses(&parsed), ["tmp_path"]);
}

#[test]
fn a_file_without_temporary_parameters_has_no_temp_param_use() {
    let parsed = parse_at(
        "tests/conftest.py",
        "import pytest\n\n\n@pytest.fixture\ndef lib(other):\n    return other / \"lib\"\n",
    );
    assert!(temp_param_uses(&parsed).is_empty());
}

#[test]
fn a_cwd_anchored_data_argument_is_a_read() {
    let parsed = parse_at(
        "tests/test_a.py",
        "import subprocess\nfrom pathlib import Path\n\n\ndef test_a():\n    subprocess.run([\"tool\", Path(\"data/x.txt\")])\n",
    );
    let reads: Vec<String> = parsed
        .path_refs()
        .into_iter()
        .filter(|(kind, anchor, _)| {
            *kind == PythonPathKind::FileRead && *anchor == PythonPathAnchor::Cwd
        })
        .map(|(_, _, path)| path)
        .collect();
    assert_eq!(reads, ["data/x.txt"]);
}

fn plus_equals_steps(count: usize) -> String {
    let mut body =
        String::from("import subprocess, sys\n\n\ndef test_steps():\n    cmd = [sys.executable]\n");
    for index in 0..count {
        body.push_str(&format!("    cmd += [\"-X{index}\"]\n"));
    }
    body.push_str("    subprocess.run(cmd)\n");
    body
}

fn subprocess_sites(parsed: &Parsed) -> usize {
    parsed
        .sites()
        .into_iter()
        .filter(|(kind, _)| *kind == PythonSiteKind::SubprocessUnresolved)
        .count()
}

#[test]
fn more_than_256_plus_equals_steps_keep_the_site() {
    let parsed = parse_at("tests/test_a.py", &plus_equals_steps(257));
    assert!(subprocess_sites(&parsed) > 0, "{:?}", parsed.sites());
}

#[test]
fn fixture_output_is_equal_between_runs() {
    let mut source = String::from("import pytest\n");
    for index in 0..20 {
        source.push_str(&format!(
            "\n\n@pytest.fixture\ndef f{index}(tmp_path):\n    return tmp_path\n"
        ));
    }
    let first = parse_at("tests/conftest.py", &source);
    let second = parse_at("tests/conftest.py", &source);
    assert_eq!(
        format!("{:?}", first.file.annotations.raw_entries()),
        format!("{:?}", second.file.annotations.raw_entries())
    );
}
