//! A free temporary name, a repository interpreter in an argv list, and a cwd-anchored shell word.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonPathKind, PythonSiteClass};

const HEADER: &str = "import subprocess, sys\nfrom pathlib import Path\nROOT = Path(__file__).parent.parent\nDATA = \"data\"\n";

fn parse_module(before: &str, test: &str) -> Parsed {
    parse_at("tests/test_a.py", &format!("{HEADER}{before}{test}"))
}

fn paths_named(parsed: &Parsed, file: &str) -> Vec<PythonPathKind> {
    parsed
        .path_refs()
        .into_iter()
        .filter(|(_, _, path)| path == file)
        .map(|(kind, _, _)| kind)
        .collect()
}

fn has_record(parsed: &Parsed, file: &str) -> bool {
    !paths_named(parsed, file).is_empty()
}

mod d4_a_free_temporary_name {
    use super::*;

    const STAR: &str = "from helpers import *\n";

    fn read_through(signature: &str) -> Parsed {
        parse_module(
            STAR,
            &format!("def {signature}:\n    (tmp_path / \"x\").write_text(\"a\")\n    (ROOT / \"data\").read_text()\n    (tmp_path / \"x\").read_text()\n"),
        )
    }

    #[test]
    fn a_star_imported_tmp_path_gives_a_site() {
        let parsed = read_through("test_a()");
        let classes: Vec<Option<PythonSiteClass>> =
            parsed.sites().into_iter().map(|(_, class)| class).collect();
        assert!(
            classes.iter().any(|class| matches!(
                class,
                Some(PythonSiteClass::Unbounded | PythonSiteClass::Param { .. })
            )),
            "{:?}",
            parsed.sites()
        );
    }

    #[test]
    fn a_tmp_path_fixture_parameter_gives_no_site() {
        let parsed = read_through("test_a(tmp_path)");
        assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    }
}

mod d5_a_repository_interpreter_in_an_argv_list {
    use super::*;

    fn run(program: &str) -> Parsed {
        parse_module(
            "",
            &format!(
                "def test_a():\n    subprocess.run([{program}, \"tools/gen.py\"], check=True)\n"
            ),
        )
    }

    #[test]
    fn a_venv_interpreter_gives_the_script_record() {
        let expected = paths_named(&run("\"python3\""), "tools/gen.py");
        let parsed = run("ROOT / \".venv/bin/python\"");
        assert!(!expected.is_empty());
        assert_eq!(
            paths_named(&parsed, "tools/gen.py"),
            expected,
            "{:?}",
            parsed.path_refs()
        );
    }

    #[test]
    fn a_python3_word_gives_the_script_record() {
        assert!(has_record(&run("\"python3\""), "tools/gen.py"));
    }

    #[test]
    fn sys_executable_gives_the_script_record() {
        assert!(has_record(&run("sys.executable"), "tools/gen.py"));
    }
}

mod d6_a_cwd_anchored_shell_word {
    use super::*;

    fn shell(command: &str, signature: &str) -> Parsed {
        parse_module(
            "",
            &format!("def {signature}:\n    subprocess.run(f\"{command}\", shell=True)\n"),
        )
    }

    #[test]
    fn a_data_word_gives_the_file_read_record() {
        let parsed = shell("tool {DATA}/x.txt", "test_a()");
        assert_eq!(
            paths_named(&parsed, "data/x.txt"),
            vec![PythonPathKind::FileRead],
            "{:?}",
            parsed.path_refs()
        );
    }

    #[test]
    fn the_list_form_gives_the_same_record() {
        let parsed = parse_module(
            "",
            "def test_a():\n    subprocess.run([\"tool\", \"data/x.txt\"])\n",
        );
        assert_eq!(
            paths_named(&parsed, "data/x.txt"),
            vec![PythonPathKind::FileRead]
        );
    }

    #[test]
    fn a_literal_repository_word_gives_the_file_read_record() {
        let parsed = shell("tool data/x.txt", "test_a()");
        assert_eq!(
            paths_named(&parsed, "data/x.txt"),
            vec![PythonPathKind::FileRead]
        );
    }

    #[test]
    fn a_temporary_word_gives_no_record_and_no_site() {
        let parsed = shell("tool {tmp_path}/x.txt", "test_a(tmp_path)");
        assert!(parsed.path_refs().is_empty(), "{:?}", parsed.path_refs());
        assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    }
}
