//! Each computed part of a shell command string gives a path record or an Unbounded site.

mod python_support;

use python_support::{parse, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PythonSiteClass, PythonSiteKind};

use PythonPathAnchor::{Cwd, FileDir};
use PythonPathKind::Subprocess;

type PathRef = (PythonPathKind, PythonPathAnchor, String);

const SETUP: &str = "import os, subprocess\nfrom pathlib import Path\nHERE = os.path.dirname(os.path.abspath(__file__))\nDATA = os.path.join(HERE, \"golden.txt\")\nSCRIPT = os.path.join(HERE, \"scripts\", \"x.py\")\nROOT = Path(__file__).parent\nNAME = \"case\"\n";

fn path(kind: PythonPathKind, anchor: PythonPathAnchor, file: &str) -> PathRef {
    (kind, anchor, file.to_string())
}

fn run(command: &str) -> Parsed {
    parse(&format!("{SETUP}subprocess.run({command}, shell=True)\n"))
}

fn assert_records(command: &str, expected: &[PathRef]) {
    let records = run(command).path_refs();
    for record in expected {
        assert!(
            records.contains(record),
            "{command}: {record:?} missing in {records:?}"
        );
    }
}

fn has_unbounded_site(parsed: &Parsed) -> bool {
    parsed.sites().contains(&(
        PythonSiteKind::SubprocessUnresolved,
        Some(PythonSiteClass::Unbounded),
    ))
}

fn golden() -> PathRef {
    path(Subprocess, FileDir, "golden.txt")
}

fn script() -> PathRef {
    path(Subprocess, FileDir, "scripts/x.py")
}

mod a_redirection_operator_before_an_interpolation {
    use super::*;

    #[test]
    fn reads_the_script_from_stdin() {
        assert_records("f\"python -<{SCRIPT}\"", &[script()]);
        assert_records("f\"cd examples && python -<{SCRIPT}\"", &[script()]);
    }

    #[test]
    fn records_the_input_file() {
        assert_records("f\"python {SCRIPT}<{DATA}\"", &[script(), golden()]);
        assert_records("f\"python scripts/r.py <{DATA}\"", &[golden()]);
        assert_records("f\"python scripts/r.py 0<{DATA}\"", &[golden()]);
        assert_records("f\"python scripts/r.py <{ROOT}/golden.txt\"", &[golden()]);
        assert_records("f'python scripts/r.py <\"{DATA}\"'", &[golden()]);
    }
}

mod a_substitution_with_an_interpolation {
    use super::*;

    #[test]
    fn runs_the_script_of_a_body_that_spans_an_interpolation() {
        assert_records(
            "f\"out=$(python scripts/x.py --in {NAME}); echo $out\"",
            &[path(Subprocess, Cwd, "scripts/x.py")],
        );
        assert_records("f\"echo $(python {SCRIPT})\"", &[script()]);
        assert_records("f\"echo `python {SCRIPT}`\"", &[script()]);
        assert_records(
            "f\"cd examples && echo $(python run.py {NAME})\"",
            &[path(Subprocess, Cwd, "examples/run.py")],
        );
        assert_records("f\"python scripts/x.py $(cat {DATA})\"", &[golden()]);
    }

    #[test]
    fn keeps_the_quote_state_across_pieces() {
        for command in [
            "f\"echo '{NAME}' $(python scripts/x.py)\"",
            "f\"echo '{NAME}' `python scripts/x.py`\"",
            "f\"echo \\\"{NAME}'s\\\" $(python scripts/x.py)\"",
            "f\"echo \\\"x\\\"'{NAME}' $(python scripts/x.py)\"",
            "\"echo 'a\\\\' $(python scripts/x.py)\"",
        ] {
            assert_records(command, &[path(Subprocess, Cwd, "scripts/x.py")]);
        }
    }
}

mod an_escape_in_an_f_string {
    use super::*;

    #[test]
    fn is_decoded_before_the_shell_reads_it() {
        assert_records(
            "f\"cd examples\\npython run.py {DATA}\"",
            &[path(Subprocess, Cwd, "examples/run.py")],
        );
        assert_records("f\"python scripts/r.py < \\\"{DATA}\\\"\"", &[golden()]);
        assert_records(
            "f\"python scripts/x.py \\\"{ROOT}/golden.txt\\\"\"",
            &[golden()],
        );
        assert_records("f\"python \\\"{SCRIPT}\\\"\"", &[script()]);
    }
}

mod a_concatenation_with_a_computed_operand {
    use super::*;

    #[test]
    fn records_the_operand() {
        assert_records("\"python scripts/x.py \" + DATA", &[golden()]);
        assert_records("\"python scripts/r.py < \" + DATA", &[golden()]);
        assert_records("\"python - < \" + SCRIPT", &[script()]);
    }

    #[test]
    fn with_an_unknown_operand_gives_an_unbounded_site_after_the_script() {
        let parsed = parse(&format!(
            "{SETUP}def f(arg):\n    subprocess.run(\"python scripts/x.py \" + arg.name, shell=True)\n"
        ));
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }
}

mod an_argv_list_with_shell {
    use super::*;

    #[test]
    fn runs_the_first_element_through_the_shell() {
        assert_records(
            "[\"cd examples && python run.py\"]",
            &[path(Subprocess, Cwd, "examples/run.py")],
        );
        assert_records(
            "[\"python scripts/x.py\"]",
            &[path(Subprocess, Cwd, "scripts/x.py")],
        );
    }
}

const POSITIONS: &[&str] = &[
    "python scripts/r.py <@",
    "python scripts/r.py < @",
    "python scripts/r.py 2>@",
    "echo $(python @)",
    "echo `cat @`",
    "python scripts/r.py \"@\"",
    "python scripts/r.py '@'",
    "cd @ && python run.py",
    "cd examples && python run.py @",
];

const PARTS: &[&str] = &["DATA", "arg.name"];

fn python_text(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn spellings(position: &str, part: &str) -> Vec<String> {
    let (before, after) = position.split_once('@').unwrap_or((position, ""));
    let braces = |text: &str| text.replace('{', "{{").replace('}', "}}");
    vec![
        format!(
            "f{}",
            python_text(&format!("{}{{{part}}}{}", braces(before), braces(after)))
        ),
        format!("{} + {part} + {}", python_text(before), python_text(after)),
        format!(
            "{} % {part}",
            python_text(&position.replace('%', "%%").replace('@', "%s"))
        ),
        format!(
            "{}.format({part})",
            python_text(&braces(position).replace('@', "{}"))
        ),
        format!(
            "\"\".join([{}, {part}, {}])",
            python_text(before),
            python_text(after)
        ),
    ]
}

#[test]
fn each_computed_part_gives_a_record_or_an_unbounded_site() {
    let mut missing = Vec::new();
    for position in POSITIONS {
        for part in PARTS {
            for command in spellings(position, part) {
                let parsed = parse(&format!(
                    "{SETUP}def f(arg):\n    subprocess.run({command}, shell=True)\n"
                ));
                let recorded = *part == "DATA" && parsed.path_refs().contains(&golden());
                if !recorded && !has_unbounded_site(&parsed) {
                    missing.push(format!(
                        "{command}: {:?} {:?}",
                        parsed.path_refs(),
                        parsed.sites()
                    ));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

fn shell_wrapped(position: &str) -> String {
    match position.contains('\'') {
        true => format!("sh -c \"{}\"", position.replace('"', "\\\"")),
        false => format!("sh -c '{position}'"),
    }
}

fn word_spellings(position: &str) -> Vec<(String, &'static str)> {
    vec![
        (position.replace('@', "@.bak"), "golden.txt.bak"),
        (position.replace('@', "@x"), "golden.txtx"),
        (shell_wrapped(position), "golden.txt"),
        (
            shell_wrapped(&position.replace('@', "@.bak")),
            "golden.txt.bak",
        ),
    ]
}

fn f_string_of(spelling: &str, part: &str) -> String {
    let braces = spelling.replace('{', "{{").replace('}', "}}");
    format!(
        "f{}",
        python_text(&braces.replace('@', &format!("{{{part}}}")))
    )
}

#[test]
fn each_word_with_a_computed_part_gives_its_path_or_an_unbounded_site() {
    let mut missing = Vec::new();
    for position in POSITIONS {
        for (spelling, word) in word_spellings(position) {
            for part in PARTS {
                let command = f_string_of(&spelling, part);
                let parsed = parse(&format!(
                    "{SETUP}def f(arg):\n    subprocess.run({command}, shell=True)\n"
                ));
                let recorded = *part == "DATA"
                    && parsed.path_refs().iter().any(|(kind, anchor, file)| {
                        *kind == Subprocess
                            && *anchor == FileDir
                            && (file == word || file.starts_with(&format!("{word}/")))
                    });
                if !recorded && !has_unbounded_site(&parsed) {
                    missing.push(format!(
                        "{command}: {:?} {:?}",
                        parsed.path_refs(),
                        parsed.sites()
                    ));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
