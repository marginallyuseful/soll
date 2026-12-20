//! Defaults of collected parameters, methods on temporary values, working directory changes and module namespace writes.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{
    PythonPathAnchor, PythonPathKind, PythonSiteClass, PYTHON_COMPUTED_FIXTURE_NAMES,
};

use PythonPathAnchor::FileDir;
use PythonPathKind::{FileRead, Subprocess};

const HEADER: &str = "import os, subprocess, sys\nfrom pathlib import Path\nimport pytest\nimport helpers\nROOT = Path(__file__).parent\nHERE = os.path.dirname(__file__)\n";

fn parse_test(body: &str) -> Parsed {
    parse_at("tests/test_a.py", &format!("{HEADER}{body}"))
}

fn has_record(parsed: &Parsed, kind: PythonPathKind, anchor: PythonPathAnchor, path: &str) -> bool {
    parsed
        .path_refs()
        .contains(&(kind, anchor, path.to_string()))
}

fn has_unbounded_site(parsed: &Parsed) -> bool {
    parsed
        .sites()
        .iter()
        .any(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
}

fn has_no_site(parsed: &Parsed) -> bool {
    parsed.sites().is_empty()
}

mod a_parameter_with_a_default {
    use super::*;

    #[test]
    fn takes_the_default_of_a_temporary_name_in_a_test() {
        let parsed = parse_test(
            "def test_a(tmp_path=ROOT):\n    subprocess.run([sys.executable, tmp_path / \"scripts/x.py\"])\n",
        );
        assert!(
            has_record(&parsed, Subprocess, FileDir, "scripts/x.py"),
            "{:?} {:?}",
            parsed.path_refs(),
            parsed.sites()
        );
    }

    #[test]
    fn takes_the_default_of_a_temporary_name_in_a_fixture() {
        let parsed = parse_test(
            "@pytest.fixture\ndef runner(tmp_path=ROOT):\n    subprocess.run([sys.executable, tmp_path / \"scripts/x.py\"])\n",
        );
        assert!(
            has_record(&parsed, Subprocess, FileDir, "scripts/x.py"),
            "{:?} {:?}",
            parsed.path_refs(),
            parsed.sites()
        );
    }

    #[test]
    fn gives_an_unbounded_site_when_the_default_does_not_evaluate() {
        let parsed = parse_test(
            "def test_a(tmp_path, s=helpers.SCRIPT):\n    subprocess.run([sys.executable, tmp_path / s])\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }
}

mod a_method_on_a_temporary_value {
    use super::*;

    #[test]
    fn with_segments_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path.with_segments(os.getcwd(), \"scripts/x.py\")])\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn cwd_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path.cwd() / \"scripts/x.py\"])\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn home_attribute_gives_an_unbounded_site() {
        let parsed =
            parse_test("def test_a(tmp_path):\n    open(tmp_path.home() / \"golden.txt\")\n");
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn with_suffix_after_joinpath_stays_temporary() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    open(tmp_path.joinpath(\"out\").with_suffix(\".txt\").parent / \"a.txt\")\n",
        );
        assert!(has_no_site(&parsed), "{:?}", parsed.sites());
    }
}

mod a_working_directory_change {
    use super::*;

    #[test]
    fn os_chdir_to_the_file_directory_gives_an_unbounded_site() {
        let parsed = parse_test("def test_a():\n    os.chdir(HERE)\n    open(\"golden.txt\")\n");
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn as_cwd_on_a_repository_value_gives_an_unbounded_site() {
        let parsed = parse_test(
            "import py\nLOCAL = py.path.local(HERE)\ndef test_a():\n    with LOCAL.as_cwd():\n        open(\"golden.txt\")\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn chdir_without_arguments_on_a_repository_value_gives_an_unbounded_site() {
        let parsed = parse_test(
            "import py\nLOCAL = py.path.local(HERE)\ndef test_a():\n    LOCAL.chdir()\n    open(\"golden.txt\")\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn tmpdir_chdir_keeps_the_temporary_class() {
        let parsed = parse_test(
            "def test_a(tmpdir):\n    tmpdir.chdir()\n    with tmpdir.as_cwd():\n        os.chdir(tmpdir)\n",
        );
        assert!(has_no_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn keeps_the_cwd_record_after_a_temporary_chdir() {
        let parsed =
            parse_test("def test_a(tmp_path):\n    os.chdir(tmp_path)\n    open(\"golden.txt\")\n");
        assert!(
            has_record(&parsed, FileRead, PythonPathAnchor::Cwd, "golden.txt"),
            "{:?}",
            parsed.path_refs()
        );
    }
}

mod a_module_namespace_write {
    use super::*;

    fn computed_names(source: &str) -> bool {
        parse_at("tests/conftest.py", source)
            .file
            .annotations
            .get(&PYTHON_COMPUTED_FIXTURE_NAMES)
            .unwrap_or_default()
    }

    #[test]
    fn a_dict_update_on_the_module_object_sets_the_flag() {
        assert!(computed_names(
            "import sys, helpers\nsys.modules[__name__].__dict__.update({\"tmp_path\": helpers.fx})\n"
        ));
    }

    #[test]
    fn a_dict_item_write_sets_the_flag() {
        assert!(computed_names(
            "import sys, helpers\nmodule = sys.modules[__name__]\nmodule.__dict__[\"tmp_path\"] = helpers.fx\n"
        ));
    }

    #[test]
    fn a_call_of_a_vars_alias_sets_the_flag() {
        assert!(computed_names(
            "import helpers\nns = vars\nns().update({\"tmp_path\": helpers.fx})\n"
        ));
    }

    #[test]
    fn a_dict_attribute_in_a_function_body_keeps_the_flag_unset() {
        assert!(!computed_names("def f(o):\n    return o.__dict__\n"));
    }
}

mod a_process_result_read_through_its_namespace {
    use super::*;

    #[test]
    fn a_dict_read_of_popen_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a():\n    cmd = [sys.executable, \"scripts/x.py\"]\n    p = subprocess.Popen(cmd)\n    p.wait()\n    p.__dict__[\"args\"].append(os.environ[\"S\"])\n    subprocess.run(cmd)\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn a_vars_read_of_popen_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a():\n    cmd = [sys.executable, \"scripts/x.py\"]\n    p = subprocess.Popen(cmd)\n    vars(p)[\"args\"].append(os.environ[\"S\"])\n    subprocess.run(cmd)\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }
}

mod a_fixture_that_looks_temporary {
    use super::*;
    use soll_parser::python::PythonFixtureValue;
    use soll_parser::python::PYTHON_FIXTURES;

    fn linked_values(body: &str) -> Vec<PythonFixtureValue> {
        let parsed = parse_at("tests/conftest.py", &format!("{HEADER}{body}"));
        parsed
            .file
            .annotations
            .get(&PYTHON_FIXTURES)
            .unwrap_or_default()
            .remove("linked")
            .unwrap_or_default()
            .iter()
            .map(|value| PythonFixtureValue::decode(value))
            .collect()
    }

    #[test]
    fn an_attribute_call_in_the_body_gives_other() {
        assert_eq!(
            linked_values(
                "@pytest.fixture\ndef linked(tmp_path):\n    helpers.LINKER.mk(tmp_path)\n    return tmp_path\n"
            ),
            vec![PythonFixtureValue::Other]
        );
    }

    #[test]
    fn a_second_decorator_gives_other() {
        assert_eq!(
            linked_values(
                "@pytest.fixture\n@helpers.linking\ndef linked(tmp_path):\n    return tmp_path\n"
            ),
            vec![PythonFixtureValue::Other]
        );
    }

    #[test]
    fn allowed_methods_keep_the_parameter() {
        assert_eq!(
            linked_values(
                "@pytest.fixture(scope=\"function\")\ndef linked(tmp_path):\n    (tmp_path / \"a\").mkdir()\n    (tmp_path / \"a\" / \"b\").write_text(\"x\")\n    os.makedirs(tmp_path / \"c\")\n    return tmp_path\n"
            ),
            vec![PythonFixtureValue::Parameter("tmp_path".to_string())]
        );
    }
}
