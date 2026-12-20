//! Paths from loop targets over literal lists, tuples and sets.

mod python_support;

use python_support::{parse, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PythonSiteClass};

fn reads(parsed: &Parsed) -> Vec<String> {
    let mut paths: Vec<String> = parsed
        .path_refs()
        .into_iter()
        .filter(|(kind, anchor, _)| {
            *kind == PythonPathKind::FileRead && *anchor == PythonPathAnchor::FileDir
        })
        .map(|(_, _, path)| path)
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn unbounded(parsed: &Parsed) -> usize {
    parsed
        .sites()
        .into_iter()
        .filter(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
        .count()
}

const ROOT: &str = "from pathlib import Path\nROOT = Path(__file__).parent\n";

#[test]
fn loop_over_a_literal_tuple_gives_a_record_for_each_element() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for name in (\"a.toml\", \"b.toml\"):\n        (ROOT / name).read_text()\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn loop_over_a_literal_list_at_module_level_gives_a_record_for_each_element() {
    let parsed = parse(&format!(
        "{ROOT}for name in [\"a.toml\", \"b.toml\"]:\n    open(ROOT / name)\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn loop_over_a_literal_set_of_paths_gives_a_record_for_each_element() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for path in {{ROOT / \"a.toml\", ROOT / \"b.toml\"}}:\n        path.read_text()\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn tuple_target_unpacks_tuple_elements() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for folder, name in ((\"x\", \"a.toml\"), (\"y\", \"b.toml\")):\n        (ROOT / folder / name).read_text()\n"
    ));
    assert_eq!(reads(&parsed), vec!["x/a.toml", "y/b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn comprehension_over_a_literal_tuple_gives_a_record_for_each_element() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    texts = [(ROOT / name).read_text() for name in (\"a.toml\", \"b.toml\")]\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn two_loops_with_the_same_target_give_records_for_each_loop() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for name in (\"a.toml\",):\n        open(ROOT / name)\n    for name in (\"b.toml\",):\n        open(ROOT / name)\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn name_bound_from_the_target_in_the_body_gives_a_record_for_each_element() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for name in (\"a.toml\", \"b.toml\"):\n        path = ROOT / name\n        path.read_text()\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn name_bound_from_the_target_at_module_level_gives_a_record_for_each_element() {
    let parsed = parse(&format!(
        "{ROOT}for name in (\"a.toml\", \"b.toml\"):\n    path = ROOT / name\n    open(path)\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn name_read_twice_in_the_body_keeps_a_record_for_each_element() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for name in (\"a.toml\", \"b.toml\"):\n        path = ROOT / name\n        path.read_text()\n        open(path)\n"
    ));
    assert_eq!(reads(&parsed), vec!["a.toml", "b.toml"]);
    assert_eq!(unbounded(&parsed), 0, "{:?}", parsed.sites());
}

#[test]
fn element_from_the_environment_stays_unbounded() {
    let parsed = parse(&format!(
        "import os\n{ROOT}def test_x():\n    for name in (\"a.toml\", os.environ[\"NAME\"]):\n        (ROOT / name).read_text()\n"
    ));
    assert!(unbounded(&parsed) >= 1, "{:?}", parsed.sites());
}

#[test]
fn target_rebound_in_the_body_stays_unbounded() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for name in (\"a.toml\", \"b.toml\"):\n        name = compute(name)\n        (ROOT / name).read_text()\n"
    ));
    assert!(unbounded(&parsed) >= 1, "{:?}", parsed.sites());
}

#[test]
fn loop_over_a_name_that_is_not_a_literal_sequence_stays_unbounded() {
    let parsed = parse(&format!(
        "{ROOT}def test_x(names):\n    for name in names:\n        (ROOT / name).read_text()\n"
    ));
    assert!(!parsed.sites().is_empty(), "{:?}", parsed.sites());
    assert!(reads(&parsed).is_empty());
}

#[test]
fn tuple_target_over_elements_of_another_shape_stays_unbounded() {
    let parsed = parse(&format!(
        "{ROOT}def test_x():\n    for folder, name in (\"ab\", \"cd\"):\n        (ROOT / folder / name).read_text()\n"
    ));
    assert!(unbounded(&parsed) >= 1, "{:?}", parsed.sites());
}
