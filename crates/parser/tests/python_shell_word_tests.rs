//! A shell word is a list of pieces, and each consumer evaluates the whole word.

mod python_support;

use python_support::{parse, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PythonSiteClass, PythonSiteKind};

use PythonPathAnchor::{Cwd, FileDir};
use PythonPathKind::Subprocess;

type PathRef = (PythonPathKind, PythonPathAnchor, String);

const SETUP: &str = "import os, subprocess\nfrom os.path import join\nfrom pathlib import Path\nHERE = os.path.dirname(os.path.abspath(__file__))\nDATA = os.path.join(HERE, \"golden.txt\")\nBASE = join(HERE, \"golden\")\nEXT = \".txt\"\nSCRIPT = os.path.join(HERE, \"scripts\", \"x.py\")\nROOT = Path(__file__).parent\nNAME = \"case\"\n";

fn path(anchor: PythonPathAnchor, file: &str) -> PathRef {
    (Subprocess, anchor, file.to_string())
}

fn parse_body(body: &str) -> Parsed {
    parse(&format!("{SETUP}{body}\n"))
}

fn shell(command: &str) -> Parsed {
    parse_body(&format!("subprocess.run({command}, shell=True)"))
}

fn has_unbounded_site(parsed: &Parsed) -> bool {
    parsed.sites().contains(&(
        PythonSiteKind::SubprocessUnresolved,
        Some(PythonSiteClass::Unbounded),
    ))
}

fn assert_records(parsed: &Parsed, source: &str, expected: &[PathRef]) {
    let records = parsed.path_refs();
    for record in expected {
        assert!(
            records.contains(record),
            "{source}: {record:?} missing in {records:?} {:?}",
            parsed.sites()
        );
    }
}

fn assert_shell_records(command: &str, expected: &[PathRef]) {
    assert_records(&shell(command), command, expected);
}

fn assert_unbounded(body: &str) {
    let parsed = parse_body(body);
    assert!(
        has_unbounded_site(&parsed),
        "{body}: no Unbounded site in {:?} {:?}",
        parsed.sites(),
        parsed.path_refs()
    );
}

mod a_shell_command_flag_with_an_interpolated_script {
    use super::*;

    #[test]
    fn scans_the_pieces_of_the_script_word() {
        assert_shell_records(
            r#"f"sh -c 'python {SCRIPT}'""#,
            &[path(FileDir, "scripts/x.py")],
        );
        assert_shell_records(
            r#"f"bash -c \"python {SCRIPT}\"""#,
            &[path(FileDir, "scripts/x.py")],
        );
        assert_shell_records(
            r#"f"sh -c 'cd examples && python run.py {NAME}'""#,
            &[path(Cwd, "examples/run.py")],
        );
        assert_shell_records(r#"f"sh -c 'python {NAME}'""#, &[path(Cwd, "case")]);
    }

    #[test]
    fn scans_a_nested_shell_script() {
        assert_shell_records(
            r#"f"sh -c \"bash -c 'python {SCRIPT}'\"""#,
            &[path(FileDir, "scripts/x.py")],
        );
    }
}

mod a_word_with_a_computed_part_and_a_suffix {
    use super::*;

    #[test]
    fn records_the_path_of_the_whole_word() {
        assert_shell_records(
            r#"f"python scripts/r.py {DATA}.bak""#,
            &[path(FileDir, "golden.txt.bak")],
        );
        assert_shell_records(
            r#"f"python scripts/r.py < {BASE}.txt""#,
            &[path(FileDir, "golden.txt")],
        );
        assert_shell_records(
            r#"f"cat {BASE}.txt | python scripts/r.py""#,
            &[path(FileDir, "golden.txt")],
        );
        assert_shell_records(
            r#"f"python scripts/r.py {BASE}{EXT}""#,
            &[path(FileDir, "golden.txt")],
        );
        assert_shell_records(
            r#"f"python scripts/r.py {ROOT / 'golden'}.txt""#,
            &[path(FileDir, "golden.txt")],
        );
    }

    #[test]
    fn records_the_whole_word_of_an_argv_element() {
        let parsed = parse_body(r#"subprocess.run(["python", "scripts/r.py", f"{DATA}.bak"])"#);
        assert_records(&parsed, "argv", &[path(FileDir, "golden.txt.bak")]);
    }

    #[test]
    fn gives_an_unbounded_site_when_the_word_does_not_evaluate() {
        assert_unbounded(
            "def f(arg):\n    subprocess.run(f\"python scripts/r.py x{arg.name}.bak\", shell=True)",
        );
        assert_unbounded(
            "def f(arg):\n    subprocess.run(f\"python scripts/r.py < {DATA}{arg.name}\", shell=True)",
        );
    }
}

mod a_param_site_on_the_call {
    use super::*;

    #[test]
    fn does_not_hide_an_unbounded_part() {
        assert_unbounded(
            "def f(d):\n    subprocess.run(f\"cd {d} && python scripts/r.py < {os.environ['IN']}\", shell=True)",
        );
        assert_unbounded(
            "def f(d):\n    subprocess.run(f\"python scripts/r.py {os.environ['IN']}\", shell=True, cwd=d)",
        );
    }
}

mod a_shell_argv_list_in_a_variable {
    use super::*;

    #[test]
    fn runs_the_first_element_through_the_shell() {
        let parsed =
            parse_body("CMD = [\"cd examples && python run.py\"]\nsubprocess.run(CMD, shell=True)");
        assert_records(&parsed, "CMD", &[path(Cwd, "examples/run.py")]);
    }
}

mod a_python_escape {
    use super::*;

    #[test]
    fn is_decoded_in_a_command_string() {
        for command in [
            r#""python scripts/\x78.py""#,
            r#""python scripts/\170.py""#,
            r#""python scripts/\u0078.py""#,
            r#""python scripts/\U00000078.py""#,
            r#"f"python scripts/\x78.py {NAME}""#,
        ] {
            assert_shell_records(command, &[path(Cwd, "scripts/x.py")]);
        }
    }

    #[test]
    fn separates_commands_after_decoding() {
        assert_shell_records(
            r#"f"cd examples\x3b python run.py {NAME}""#,
            &[path(Cwd, "examples/run.py")],
        );
    }

    #[test]
    fn with_a_name_gives_an_unbounded_site() {
        assert_unbounded(
            r#"subprocess.run("python scripts/\N{LATIN SMALL LETTER X}.py", shell=True)"#,
        );
        assert_unbounded(
            r#"subprocess.run(f"python scripts/\N{LATIN SMALL LETTER X}.py {NAME}", shell=True)"#,
        );
    }
}
