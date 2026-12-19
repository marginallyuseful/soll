//! Temporary paths and parameter paths that flow through local helpers and tuple unpacking.

mod python_support;

use python_support::parse;
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PythonSiteClass};

fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Param {
        function: function.to_string(),
        parameter: parameter.to_string(),
        prefix: None,
    })
}

const FAKE_TOOL: &str = "def fake_tool(root):\n    marker = root / \"called\"\n    env = {\"MARKER\": str(marker)}\n    return env, marker\n";

#[test]
fn tuple_return_of_a_helper_with_a_tmp_path_is_neither_reference_nor_site() {
    let parsed = parse(&format!(
        "{FAKE_TOOL}def test_x(tmp_path):\n    env, marker = fake_tool(tmp_path)\n    marker.read_text()\n"
    ));
    let read_sites: Vec<_> = parsed
        .sites()
        .into_iter()
        .filter(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
        .collect();
    assert!(read_sites.is_empty(), "{read_sites:?}");
    assert!(parsed.path_refs().is_empty());
}

#[test]
fn helper_return_value_with_a_tempfile_directory_is_neither_reference_nor_site() {
    let parsed = parse(
        "import tempfile\ndef scratch(base):\n    return base / \"out.txt\"\ndef test_x():\n    d = Path(tempfile.mkdtemp())\n    open(scratch(d))\n",
    );
    assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
}

#[test]
fn tuple_unpacking_of_a_mkstemp_result_is_neither_reference_nor_site() {
    let parsed = parse("import tempfile\nfd, name = tempfile.mkstemp()\nopen(name)\n");
    assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
}

#[test]
fn tuple_return_of_a_helper_with_an_environment_path_stays_unbounded() {
    let parsed = parse(&format!(
        "import os\n{FAKE_TOOL}def test_x():\n    env, marker = fake_tool(Path(os.environ[\"DATA\"]))\n    marker.read_text()\n"
    ));
    assert!(parsed
        .sites()
        .iter()
        .any(|(_, class)| *class == Some(PythonSiteClass::Unbounded)));
}

#[test]
fn helper_return_value_with_a_module_level_environment_path_stays_unbounded() {
    let parsed = parse(
        "import os\nDATA = Path(os.environ[\"DATA\"])\ndef data_file(name):\n    return DATA / name\ndef test_x():\n    open(data_file(\"x\"))\n",
    );
    assert!(parsed
        .sites()
        .iter()
        .any(|(_, class)| *class == Some(PythonSiteClass::Unbounded)));
}

#[test]
fn helper_return_value_with_a_repository_path_is_a_reference() {
    let parsed = parse(
        "HERE = Path(__file__).parent\ndef data_file(name):\n    return HERE / name\ndef test_x():\n    open(data_file(\"data.json\"))\n",
    );
    assert!(parsed.path_refs().contains(&(
        PythonPathKind::FileRead,
        PythonPathAnchor::FileDir,
        "data.json".to_string()
    )));
}

#[test]
fn copy_of_a_repository_file_into_a_tmp_path_keeps_the_source_record() {
    let parsed = parse(
        "import shutil\nREPO_FILE = Path(__file__).parent / \"seed.db\"\ndef test_x(tmp_path):\n    target = tmp_path / \"seed.db\"\n    shutil.copy(REPO_FILE, target)\n    open(target)\n",
    );
    assert!(parsed
        .path_refs()
        .iter()
        .any(|(_, anchor, path)| *anchor == PythonPathAnchor::FileDir && path == "seed.db"));
}

#[test]
fn parameter_path_through_a_tuple_return_is_param() {
    let parsed = parse(
        "def split(root):\n    return root / \"a\", root / \"b\"\ndef load(base):\n    first, second = split(base)\n    open(second)\n",
    );
    assert_eq!(
        parsed
            .sites()
            .into_iter()
            .map(|(_, class)| class)
            .collect::<Vec<_>>(),
        vec![param("load", "base")]
    );
}

#[test]
fn parameter_path_through_a_tuple_literal_is_param() {
    let parsed = parse(
        "def load(base):\n    first, second = base / \"a\", base / \"b\"\n    open(second)\n",
    );
    assert_eq!(
        parsed
            .sites()
            .into_iter()
            .map(|(_, class)| class)
            .collect::<Vec<_>>(),
        vec![param("load", "base")]
    );
}

#[test]
fn environment_path_through_a_tuple_literal_stays_unbounded() {
    let parsed = parse(
        "import os\ndef load():\n    first, second = \"a\", Path(os.environ[\"DATA\"]) / \"x\"\n    open(second)\n",
    );
    assert_eq!(
        parsed
            .sites()
            .into_iter()
            .map(|(_, class)| class)
            .collect::<Vec<_>>(),
        vec![Some(PythonSiteClass::Unbounded)]
    );
}
