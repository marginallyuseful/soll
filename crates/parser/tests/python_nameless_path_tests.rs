//! A string that names no file or directory is not a path read and not a path literal.

mod python_support;

use python_support::{parse, parse_at, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PYTHON_TEST_LITERALS};

const TEST_FILE: &str = "tests/test_a.py";

fn is_nameless(path: &str) -> bool {
    path.split('/')
        .all(|segment| matches!(segment, "" | "." | ".."))
}

fn nameless_reads(parsed: &Parsed) -> Vec<String> {
    parsed
        .path_refs()
        .into_iter()
        .filter(|(kind, _, path)| *kind == PythonPathKind::FileRead && is_nameless(path))
        .map(|(_, _, path)| path)
        .collect()
}

fn literals(source: &str) -> Vec<String> {
    parse_at(TEST_FILE, source)
        .file
        .annotations
        .get(&PYTHON_TEST_LITERALS)
        .unwrap_or_default()
        .into_iter()
        .map(|literal| literal.value)
        .collect()
}

fn nameless_literals(source: &str) -> Vec<String> {
    literals(source)
        .into_iter()
        .filter(|value| is_nameless(value) && !value.is_empty())
        .collect()
}

mod call_arguments {
    use super::*;

    #[test]
    fn removeprefix_of_a_dot_slash_prefix_is_no_path_read() {
        let parsed = parse("def f(path):\n    return path.removeprefix(\"./\")\n");

        assert_eq!(nameless_reads(&parsed), Vec::<String>::new());
        assert_eq!(parsed.path_refs(), vec![]);
    }

    #[test]
    fn every_nameless_form_is_no_path_read() {
        for argument in ["./", "../", "../..", "./.", "a/..", "../x/..", "./a/../.."] {
            let parsed = parse(&format!(
                "def f(path):\n    return path.strip(\"{argument}\")\n"
            ));

            assert_eq!(parsed.path_refs(), vec![], "{argument}");
        }
    }

    fn working_directory_read() -> (PythonPathKind, PythonPathAnchor, String) {
        (
            PythonPathKind::FileRead,
            PythonPathAnchor::Cwd,
            ".".to_string(),
        )
    }

    #[test]
    fn dot_word_of_a_subprocess_command_reads_the_working_directory() {
        for command in [
            "[\"flake8\", \".\"]",
            "[\"black\", \"--check\", \".\"]",
            "[\"tar\", \"-cf\", \"x.tar\", \".\"]",
            "[\"git\", \"add\", \"./\"]",
            "[\"tool\", \"--path=.\"]",
        ] {
            let parsed = parse(&format!(
                "import subprocess\n\n\ndef f():\n    subprocess.run({command}, check=True)\n"
            ));

            assert!(
                parsed.path_refs().contains(&working_directory_read()),
                "{command}: {:?}",
                parsed.path_refs()
            );
        }
    }

    #[test]
    fn dot_word_with_a_known_cwd_reads_that_directory() {
        let parsed = parse(
            "import subprocess\n\n\ndef f():\n    subprocess.run([\"flake8\", \".\"], cwd=\"tools\")\n",
        );

        assert_eq!(
            parsed.path_refs(),
            vec![(
                PythonPathKind::FileRead,
                PythonPathAnchor::Cwd,
                "tools".to_string()
            )]
        );
    }

    #[test]
    fn dot_word_with_a_temporary_cwd_reads_no_repository_directory() {
        let parsed = parse(
            "import subprocess\n\n\ndef f(tmp_path):\n    subprocess.run([\"flake8\", \".\"], cwd=tmp_path)\n",
        );

        assert_eq!(parsed.path_refs(), vec![]);
    }

    #[test]
    fn cwd_of_the_working_directory_is_read_for_a_tool() {
        for cwd in [".", "./"] {
            let parsed = parse(&format!(
                "import subprocess\n\n\ndef f():\n    subprocess.run([\"flake8\"], cwd=\"{cwd}\")\n"
            ));

            assert_eq!(parsed.path_refs(), vec![working_directory_read()], "{cwd}");
        }
    }

    #[test]
    fn temporary_cwd_reads_no_repository_directory_for_a_tool() {
        let parsed = parse(
            "import subprocess\n\n\ndef f(tmp_path):\n    subprocess.run([\"flake8\"], cwd=tmp_path)\n",
        );

        assert_eq!(parsed.path_refs(), vec![]);
    }

    #[test]
    fn subprocess_without_a_dot_reads_no_directory() {
        let parsed = parse(
            "import subprocess\n\n\ndef f():\n    subprocess.run([\"flake8\", \"--version\"])\n",
        );

        assert_eq!(parsed.path_refs(), vec![]);
    }

    #[test]
    fn program_word_with_a_cwd_of_the_working_directory_keeps_its_record() {
        for cwd in [".", "./"] {
            let parsed = parse(&format!(
                "import subprocess\n\n\ndef f():\n    subprocess.run([\"tools/run.sh\"], cwd=\"{cwd}\")\n"
            ));

            assert!(
                parsed.path_refs().contains(&(
                    PythonPathKind::Subprocess,
                    PythonPathAnchor::Cwd,
                    "tools/run.sh".to_string()
                )),
                "{cwd}: {:?}",
                parsed.path_refs()
            );
        }
    }

    #[test]
    fn dot_slash_file_argument_keeps_its_read() {
        let parsed = parse("def f():\n    load(\"./data/x.txt\")\n");

        assert_eq!(
            parsed.path_refs(),
            vec![(
                PythonPathKind::FileRead,
                PythonPathAnchor::Cwd,
                "data/x.txt".to_string()
            )]
        );
    }

    #[test]
    fn parent_directory_file_argument_keeps_its_read() {
        let parsed = parse("def f():\n    load(\"../data/x.txt\")\n");

        assert_eq!(
            parsed.path_refs(),
            vec![(
                PythonPathKind::FileRead,
                PythonPathAnchor::Cwd,
                "../data/x.txt".to_string()
            )]
        );
    }

    #[test]
    fn directory_scan_of_a_dot_keeps_its_read() {
        for scan in [
            "os.listdir(\".\")",
            "os.walk(\".\")",
            "glob.glob(\"*.cfg\")",
            "list(Path(\".\").glob(\"*.cfg\"))",
            "list(Path(\".\").rglob(\"*.cfg\"))",
            "list(Path(\".\").iterdir())",
        ] {
            let parsed = parse(&format!(
                "import glob\nimport os\nfrom pathlib import Path\n\n\ndef f():\n    return {scan}\n"
            ));

            assert!(
                parsed.path_refs().contains(&(
                    PythonPathKind::FileRead,
                    PythonPathAnchor::Cwd,
                    ".".to_string()
                )),
                "{scan}: {:?}",
                parsed.path_refs()
            );
        }
    }
}

mod test_literals {
    use super::*;

    #[test]
    fn replace_of_a_dot_gives_no_literal() {
        let source = "def test_a(tag):\n    assert tag.replace(\".\", \"\") == \"v1\"\n";

        assert_eq!(nameless_literals(source), Vec::<String>::new());
    }

    #[test]
    fn dot_in_a_dict_value_gives_no_literal() {
        let source = "def test_a():\n    options = {\"cwd\": \".\"}\n    assert options\n";

        assert_eq!(nameless_literals(source), Vec::<String>::new());
        assert_eq!(literals(source), vec!["cwd"]);
    }

    #[test]
    fn dot_in_a_command_gives_no_literal() {
        let source =
            "import subprocess\n\n\ndef test_a():\n    subprocess.run([\"git\", \"add\", \".\"])\n";

        assert_eq!(nameless_literals(source), Vec::<String>::new());
        assert_eq!(literals(source), vec!["git", "add"]);
    }

    #[test]
    fn every_nameless_form_gives_no_literal() {
        for value in [
            ".",
            "./",
            "..",
            "../",
            "../..",
            "./.",
            "a/..",
            "../x/..",
            "./a/../..",
        ] {
            let source = format!("def test_a():\n    check(\"{value}\")\n");

            assert_eq!(literals(&source), Vec::<String>::new(), "{value}");
        }
    }

    #[test]
    fn dot_slash_file_keeps_its_literal() {
        let source = "def test_a():\n    check(\"./data/x.txt\")\n";

        assert_eq!(literals(source), vec!["./data/x.txt"]);
    }

    #[test]
    fn parent_directory_file_keeps_its_literal() {
        let source = "def test_a():\n    check(\"../data/x.txt\")\n";

        assert_eq!(literals(source), vec!["../data/x.txt"]);
    }

    #[test]
    fn plain_directory_name_keeps_its_literal() {
        let source = "def test_a():\n    check(\"data\")\n";

        assert_eq!(literals(source), vec!["data"]);
    }
}
