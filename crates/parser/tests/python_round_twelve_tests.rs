//! Re-anchoring of proven relative values only, unknown join operands, helper parameters and module namespace calls.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{
    PythonPathAnchor, PythonPathKind, PythonSiteClass, PYTHON_COMPUTED_FIXTURE_NAMES,
};

use PythonPathAnchor::{Cwd, FileDir};
use PythonPathKind::{FileRead, Subprocess};

const HEADER: &str = "import os, subprocess, sys\nfrom pathlib import Path\nimport pytest\nROOT = Path(__file__).parent\nHERE = os.path.dirname(__file__)\n";

fn parse_test(body: &str) -> Parsed {
    parse_at("tests/test_a.py", &format!("{HEADER}{body}"))
}

fn path(
    kind: PythonPathKind,
    anchor: PythonPathAnchor,
    path: &str,
) -> (PythonPathKind, PythonPathAnchor, String) {
    (kind, anchor, path.to_string())
}

fn assert_records(parsed: &Parsed, expected: (PythonPathKind, PythonPathAnchor, String)) {
    assert!(
        parsed.path_refs().contains(&expected),
        "{:?} {:?}",
        parsed.path_refs(),
        parsed.sites()
    );
}

fn param_classes(parsed: &Parsed) -> Vec<(String, String)> {
    parsed
        .sites()
        .into_iter()
        .filter_map(|(_, class)| match class {
            Some(PythonSiteClass::Param {
                function,
                parameter,
                ..
            }) => Some((function, parameter)),
            _ => None,
        })
        .collect()
}

fn has_unbounded_site(parsed: &Parsed) -> bool {
    parsed
        .sites()
        .iter()
        .any(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
}

mod an_absolute_value_with_a_cwd_keyword {
    use super::*;

    #[test]
    fn keeps_path_cwd_below_a_temporary_cwd() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, Path.cwd() / \"scripts/x.py\"], cwd=tmp_path)\n",
        );
        assert_records(&parsed, path(Subprocess, Cwd, "scripts/x.py"));
    }

    #[test]
    fn keeps_getcwd_in_a_join_below_a_temporary_cwd() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, os.path.join(os.getcwd(), \"scripts/x.py\")], cwd=tmp_path)\n",
        );
        assert_records(&parsed, path(Subprocess, Cwd, "scripts/x.py"));
    }

    #[test]
    fn keeps_a_data_argument_below_a_temporary_cwd() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([\"diff\", Path.cwd() / \"golden.txt\", \"-\"], cwd=tmp_path)\n",
        );
        assert_records(&parsed, path(FileRead, Cwd, "golden.txt"));
    }

    #[test]
    fn keeps_path_cwd_below_a_repository_cwd() {
        let parsed = parse_test(
            "def test_a():\n    subprocess.run([sys.executable, Path.cwd() / \"scripts/x.py\"], cwd=os.path.join(HERE, \"sub\"))\n",
        );
        assert_records(&parsed, path(Subprocess, Cwd, "scripts/x.py"));
        assert!(
            !parsed
                .path_refs()
                .contains(&path(Subprocess, FileDir, "sub/scripts/x.py")),
            "{:?}",
            parsed.path_refs()
        );
    }
}

mod an_absolute_value_after_a_temporary_base {
    use super::*;

    #[test]
    fn keeps_path_absolute() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path / Path(\"scripts/x.py\").absolute()])\n",
        );
        assert_records(&parsed, path(Subprocess, Cwd, "scripts/x.py"));
    }

    #[test]
    fn keeps_an_absolute_directory_with_a_later_part() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path / Path(\".\").absolute() / \"scripts/x.py\"])\n",
        );
        assert_records(&parsed, path(Subprocess, Cwd, "scripts/x.py"));
    }

    #[test]
    fn keeps_path_absolute_in_an_open_call() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    open(tmp_path / Path(\"golden.txt\").absolute())\n",
        );
        assert_records(&parsed, path(FileRead, Cwd, "golden.txt"));
    }

    #[test]
    fn reads_realpath_as_a_subprocess_record() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path / os.path.realpath(\"scripts/x.py\")])\n",
        );
        assert_records(&parsed, path(Subprocess, Cwd, "scripts/x.py"));
    }

    #[test]
    fn gives_an_unknown_formatted_operand_an_unbounded_site() {
        let parsed = parse_test(
            "X = os.path.abspath(\"scripts\")\ndef test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path / f\"{X}/x.py\"])\n",
        );
        assert_eq!(param_classes(&parsed), vec![]);
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn gives_an_unknown_parameter_operand_its_own_parameter() {
        let parsed = parse_test(
            "def test_a(tmp_path, s=os.path.abspath(\"scripts/x.py\")):\n    subprocess.run([sys.executable, tmp_path / s])\n",
        );
        assert_eq!(
            param_classes(&parsed),
            vec![("test_a".to_string(), "s".to_string())]
        );
    }
}

mod a_helper_parameter_named_like_a_temporary_fixture {
    use super::*;

    #[test]
    fn gives_param_of_the_helper() {
        let parsed = parse_test(
            "def helper(tmp_path):\n    subprocess.run([sys.executable, tmp_path / \"scripts/x.py\"])\ndef test_a():\n    helper(ROOT)\n",
        );
        assert_eq!(
            param_classes(&parsed),
            vec![("helper".to_string(), "tmp_path".to_string())]
        );
    }

    #[test]
    fn stays_temporary_in_a_test_function() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path / \"scripts/x.py\"])\n",
        );
        assert_eq!(
            (parsed.path_refs(), param_classes(&parsed)),
            (vec![], vec![])
        );
    }
}

mod a_module_namespace_call {
    use super::*;

    fn computed_names(source: &str) -> bool {
        parse_at("tests/conftest.py", source)
            .file
            .annotations
            .get(&PYTHON_COMPUTED_FIXTURE_NAMES)
            .unwrap_or_default()
    }

    #[test]
    fn vars_update_sets_the_flag() {
        assert!(computed_names(
            "import helpers\nvars().update({\"tmp_path\": helpers.fx})\n"
        ));
    }

    #[test]
    fn locals_update_sets_the_flag() {
        assert!(computed_names(
            "import helpers\nlocals().update({\"tmp_path\": helpers.fx})\n"
        ));
    }

    #[test]
    fn globals_update_sets_the_flag() {
        assert!(computed_names(
            "import helpers\nglobals().update({\"tmp_path\": helpers.fx})\n"
        ));
    }

    #[test]
    fn a_call_in_a_function_body_keeps_the_flag_unset() {
        assert!(!computed_names("def f():\n    return vars()\n"));
    }
}

mod a_process_call_that_returns_the_argv_list {
    use super::*;

    #[test]
    fn popen_args_append_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a():\n    cmd = [sys.executable, \"-u\"]\n    cmd += [\"-B\"]\n    p = subprocess.Popen(cmd)\n    p.args.append(os.environ[\"S\"])\n    subprocess.run(cmd)\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn run_args_alias_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a():\n    cmd = [sys.executable, \"-u\"]\n    cmd += [\"-B\"]\n    other = subprocess.run(cmd).args\n    other.append(os.environ[\"S\"])\n    subprocess.run(cmd)\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn a_returncode_read_keeps_the_list_words() {
        let parsed = parse_test(
            "def test_a():\n    cmd = [sys.executable, \"-u\"]\n    cmd += [\"scripts/x.py\"]\n    p = subprocess.Popen(cmd)\n    p.wait()\n    assert subprocess.run(cmd).returncode == 0\n",
        );
        assert_records(&parsed, path(Subprocess, Cwd, "scripts/x.py"));
    }
}

mod a_fixture_that_calls_a_function {
    use super::*;
    use soll_parser::python::{PythonFixtureValue, PYTHON_FIXTURES};

    fn linked_values(body: &str) -> Vec<PythonFixtureValue> {
        parse_at("tests/conftest.py", &format!("{HEADER}{body}"))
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
    fn is_other_when_a_helper_of_the_file_creates_a_link() {
        assert_eq!(
            linked_values(
                "def make_link(base):\n    link = base / \"link\"\n    link.symlink_to(ROOT / \"plugins\")\n    return link\n@pytest.fixture\ndef linked(tmp_path):\n    return make_link(tmp_path)\n",
            ),
            vec![PythonFixtureValue::Other]
        );
    }

    #[test]
    fn is_other_when_a_nested_function_creates_a_link() {
        assert_eq!(
            linked_values(
                "@pytest.fixture\ndef linked(tmp_path):\n    link = tmp_path / \"link\"\n    def mk():\n        link.symlink_to(ROOT / \"plugins\")\n    mk()\n    return link\n",
            ),
            vec![PythonFixtureValue::Other]
        );
    }

    #[test]
    fn is_other_after_a_call_to_an_imported_function() {
        assert_eq!(
            linked_values(
                "from helpers import prepare\n@pytest.fixture\ndef linked(tmp_path):\n    prepare(tmp_path)\n    return tmp_path\n",
            ),
            vec![PythonFixtureValue::Other]
        );
    }

    #[test]
    fn stays_temporary_after_os_makedirs_and_a_helper_without_a_link() {
        assert_eq!(
            linked_values(
                "def make_dir(base):\n    os.makedirs(base / \"d\")\n    return base / \"d\"\n@pytest.fixture\ndef linked(tmp_path):\n    return make_dir(tmp_path)\n",
            ),
            vec![PythonFixtureValue::Temporary]
        );
    }
}

mod the_loop_pass_budget {
    use super::*;

    fn unrelated_loops(count: usize) -> String {
        (0..count)
            .map(|index| format!("for v in [\"a{index}\", \"b{index}\", \"c{index}\", \"d{index}\", \"e{index}\", \"f{index}\", \"g{index}\", \"h{index}\", \"i{index}\", \"j{index}\"]:\n    print(v)\n"))
            .collect()
    }

    #[test]
    fn applies_to_each_loop_nest() {
        let source = format!(
            "{}{}for name in {{\"a\": \"a.toml\", \"b\": \"b.toml\"}}.values():\n    open(ROOT / name)\n",
            HEADER,
            unrelated_loops(101)
        );
        let parsed = parse_at("pkg/mod.py", &source);
        assert_records(&parsed, path(FileRead, FileDir, "a.toml"));
        assert!(!has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }
}
