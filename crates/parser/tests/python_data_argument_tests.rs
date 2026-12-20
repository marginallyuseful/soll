//! Data arguments of a literal program that is not a shell and not an interpreter are reader arguments.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PythonSiteClass, PythonSiteKind};

use PythonPathAnchor::Cwd;
use PythonPathKind::FileRead;
use PythonSiteKind::ReaderUnresolved;

fn parse_test(body: &str) -> Parsed {
    parse_at(
        "tests/test_a.py",
        &format!("import os, subprocess\nfrom pathlib import Path\n{body}"),
    )
}

fn reads(parsed: &Parsed) -> Vec<String> {
    parsed
        .path_refs()
        .into_iter()
        .filter(|(kind, anchor, _)| *kind == FileRead && *anchor == Cwd)
        .map(|(_, _, path)| path)
        .collect()
}

fn reader_sites(parsed: &Parsed) -> Vec<Option<PythonSiteClass>> {
    parsed
        .sites()
        .into_iter()
        .filter(|(kind, _)| *kind == ReaderUnresolved)
        .map(|(_, class)| class)
        .collect()
}

#[test]
fn a_literal_argument_is_a_read() {
    let parsed =
        parse_test("def test_a(out):\n    subprocess.run([\"diff\", \"golden.txt\", out])\n");
    assert_eq!(reads(&parsed), ["golden.txt"]);
}

#[test]
fn an_option_value_is_a_read() {
    let parsed = parse_test(
        "def test_a():\n    subprocess.run([\"ruff\", \"check\", \"--config=conf/ruff.toml\"])\n",
    );
    assert_eq!(reads(&parsed), ["conf/ruff.toml"]);
}

#[test]
fn a_shell_argument_and_a_redirection_target_are_reads() {
    let parsed = parse_test(
        "def test_a():\n    subprocess.run(\"cat data/in.txt | sort > out/sorted.txt\", shell=True)\n",
    );
    let reads = reads(&parsed);
    assert!(reads.contains(&"data/in.txt".to_string()), "{reads:?}");
    assert!(reads.contains(&"out/sorted.txt".to_string()), "{reads:?}");
}

#[test]
fn a_word_without_a_dot_or_a_slash_is_not_a_read() {
    let parsed =
        parse_test("def test_a():\n    subprocess.run([\"git\", \"status\", \"--short\"])\n");
    assert!(reads(&parsed).is_empty(), "{:?}", parsed.path_refs());
}

#[test]
fn a_computed_argument_gives_a_reader_site() {
    let parsed = parse_test(
        "def test_a(out):\n    subprocess.run([\"diff\", os.environ[\"EXPECTED\"], \"x.txt\"])\n",
    );
    assert_eq!(
        reader_sites(&parsed),
        [Some(PythonSiteClass::Unbounded)],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_parameter_argument_gives_a_param_site() {
    let parsed =
        parse_test("def t(cfg):\n    subprocess.run([\"ruff\", \"check\", \"--config\", cfg])\n");
    assert_eq!(
        reader_sites(&parsed),
        [Some(PythonSiteClass::Param {
            function: "t".to_string(),
            parameter: "cfg".to_string(),
            prefix: None,
        })],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn an_interpreter_argument_is_not_a_data_argument() {
    let parsed = parse_test(
        "def test_a():\n    subprocess.run([\"python\", \"scripts/x.py\", \"in.txt\"])\n",
    );
    assert!(reads(&parsed).is_empty(), "{:?}", parsed.path_refs());
}

#[test]
fn a_splat_argument_gives_a_reader_site() {
    let parsed = parse_test("def test_a(extra):\n    subprocess.run([\"git\", *extra])\n");
    assert_eq!(reader_sites(&parsed).len(), 1, "{:?}", parsed.sites());
}

#[test]
fn a_module_after_a_module_flag_is_not_a_data_argument() {
    let parsed = parse_test("def f(mod):\n    subprocess.run([\"uv\", \"run\", \"-m\", mod])\n");
    assert!(reader_sites(&parsed).is_empty(), "{:?}", parsed.sites());
}

#[test]
fn a_cd_target_is_not_a_read() {
    let parsed = parse_test("def test_a():\n    subprocess.run([\"cd\", \"a/b\"])\n");
    assert!(reads(&parsed).is_empty(), "{:?}", parsed.path_refs());
}
