//! A relative literal program word with a slash gets a record anchored at the working directory when the call has no cwd=.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PythonSiteKind};

fn parse_helper(body: &str) -> Parsed {
    parse_at(
        "helpers/run.py",
        &format!("import subprocess\n\ndef run():\n    {body}\n"),
    )
}

fn subprocess_records(parsed: &Parsed) -> Vec<(PythonPathAnchor, String)> {
    parsed
        .path_refs()
        .into_iter()
        .filter(|(kind, _, _)| *kind == PythonPathKind::Subprocess)
        .map(|(_, anchor, path)| (anchor, path))
        .collect()
}

fn cwd_record(path: &str) -> (PythonPathAnchor, String) {
    (PythonPathAnchor::Cwd, path.to_string())
}

#[test]
fn dot_slash_program_word_gets_a_record() {
    let parsed = parse_helper("subprocess.run([\"./tools/run.sh\"])");
    assert_eq!(subprocess_records(&parsed), [cwd_record("tools/run.sh")]);
}

#[test]
fn program_word_with_a_slash_gets_a_record() {
    let parsed = parse_helper("subprocess.run([\"tools/run.sh\"])");
    assert_eq!(subprocess_records(&parsed), [cwd_record("tools/run.sh")]);
}

#[test]
fn program_word_with_arguments_gets_a_record() {
    let parsed = parse_helper("subprocess.run([\"tools/run.sh\", \"--fast\"])");
    assert!(subprocess_records(&parsed).contains(&cwd_record("tools/run.sh")));
}

#[test]
fn wrapper_word_with_a_slash_gets_a_record() {
    let parsed = parse_helper(
        "subprocess.run([\"conda\", \"run\", \"-p\", \"./envs/x\", \"python\", \"tools/gen.py\"])",
    );
    let records = subprocess_records(&parsed);
    assert!(records.contains(&cwd_record("envs/x")), "{records:?}");
}

#[test]
fn program_name_without_a_slash_gets_no_record() {
    let parsed = parse_helper("subprocess.run([\"git\", \"status\"])");
    assert!(
        subprocess_records(&parsed).is_empty(),
        "{:?}",
        parsed.path_refs()
    );
}

#[test]
fn program_with_a_plain_argument_gets_no_record() {
    let parsed = parse_helper("subprocess.run([\"cat\", \"x\"])");
    assert!(
        subprocess_records(&parsed).is_empty(),
        "{:?}",
        parsed.path_refs()
    );
}

#[test]
fn absolute_program_word_gets_no_record() {
    let parsed = parse_helper("subprocess.run([\"/usr/local/bin/run.sh\"])");
    assert!(
        subprocess_records(&parsed).is_empty(),
        "{:?}",
        parsed.path_refs()
    );
}

#[test]
fn home_program_word_gets_no_record() {
    let parsed = parse_helper("subprocess.run([\"~/bin/run.sh\"])");
    assert!(
        subprocess_records(&parsed).is_empty(),
        "{:?}",
        parsed.path_refs()
    );
}

#[test]
fn program_word_with_a_dollar_gets_no_record() {
    let parsed = parse_helper("subprocess.run([\"tools/$NAME.sh\"])");
    assert!(
        subprocess_records(&parsed).is_empty(),
        "{:?}",
        parsed.path_refs()
    );
}

#[test]
fn program_word_with_a_backquote_gets_no_record() {
    let parsed = parse_helper("subprocess.run([\"tools/`name`.sh\"])");
    assert!(
        subprocess_records(&parsed).is_empty(),
        "{:?}",
        parsed.path_refs()
    );
}

#[test]
fn program_word_with_a_literal_cwd_stays_below_that_directory() {
    let parsed = parse_helper("subprocess.run([\"tools/run.sh\"], cwd=\"sub\")");
    assert_eq!(
        subprocess_records(&parsed),
        [cwd_record("sub/tools/run.sh")]
    );
}

#[test]
fn program_word_gives_no_site() {
    let parsed = parse_helper("subprocess.run([\"./tools/run.sh\"])");
    assert!(
        !parsed
            .site_kinds()
            .contains(&PythonSiteKind::SubprocessUnresolved),
        "{:?}",
        parsed.sites()
    );
}
