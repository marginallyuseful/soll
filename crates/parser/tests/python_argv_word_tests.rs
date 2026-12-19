//! An argv list that code builds in steps gives one result for each word.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonSiteClass, PythonSiteKind};

const HEADER: &str = "import os, secrets, subprocess, sys, tempfile\n";

fn parse_module(body: &str) -> Parsed {
    parse_at("pkg/cluster.py", &format!("{HEADER}{body}"))
}

fn parse_test(body: &str) -> Parsed {
    parse_at("tests/test_cluster.py", &format!("{HEADER}{body}"))
}

fn class_name(class: Option<PythonSiteClass>) -> String {
    match class {
        Some(PythonSiteClass::Param { parameter, .. }) => format!("param {parameter}"),
        Some(PythonSiteClass::Unbounded) => "unbounded".to_string(),
        other => format!("{other:?}"),
    }
}

fn sites_of(parsed: &Parsed, wanted: PythonSiteKind) -> Vec<String> {
    let mut classes: Vec<String> = parsed
        .sites()
        .into_iter()
        .filter(|(kind, _)| *kind == wanted)
        .map(|(_, class)| class_name(class))
        .collect();
    classes.sort();
    classes.dedup();
    classes
}

fn subprocess_sites(parsed: &Parsed) -> Vec<String> {
    sites_of(parsed, PythonSiteKind::SubprocessUnresolved)
}

fn reader_sites(parsed: &Parsed) -> Vec<String> {
    sites_of(parsed, PythonSiteKind::ReaderUnresolved)
}

const KUBECTL: &str = "def start(tools, work, arguments):
    port = free_port()
    token = secrets.token_hex(16)
    command = [str(tools / \"kubectl\"), \"--kubeconfig\", str(work / \"cfg\")]
    command += [\"--server\", f\"https://127.0.0.1:{port}\", \"--token\", token]
    subprocess.run([*command, *arguments])
";

#[test]
fn a_list_extended_with_plus_equals_gives_a_site_for_the_program_word_only() {
    let parsed = parse_module(KUBECTL);
    assert_eq!(
        subprocess_sites(&parsed),
        ["param tools"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn the_data_words_of_a_list_extended_with_plus_equals_are_reader_sites() {
    let parsed = parse_module(&KUBECTL.replace("str(tools / \"kubectl\")", "\"kubectl\""));
    assert_eq!(
        reader_sites(&parsed),
        ["param arguments", "param work", "unbounded"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_list_built_with_plus_gives_a_site_for_the_program_word_only() {
    let parsed = parse_module(
        "def start(tools):
    base = [str(tools / \"kubectl\"), \"get\"]
    command = base + [\"pods\", \"--output\", \"json\"]
    subprocess.run([*command])
",
    );
    assert_eq!(
        subprocess_sites(&parsed),
        ["param tools"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_splat_of_a_local_literal_list_gives_no_site() {
    let parsed = parse_module(
        "def scan(folder):
    rules = os.path.join(tempfile.mkdtemp(), \"rules.toml\")
    report = os.path.join(tempfile.mkdtemp(), \"report.json\")
    command = [\"gitleaks\", \"dir\", \"--config\", rules]
    subprocess.run([*command, \"--report-path\", report, folder])
",
    );
    assert!(subprocess_sites(&parsed).is_empty(), "{:?}", parsed.sites());
    assert_eq!(
        reader_sites(&parsed),
        ["param folder"],
        "{:?}",
        parsed.sites()
    );
}

const SERVICES: &str = "def serve(tools, work):
    port = free_port()
    commands = {
        \"etcd\": [str(tools / \"etcd\"), \"--data-dir\", str(work / \"etcd\")],
        \"apiserver\": [str(tools / \"kube-apiserver\"), \"--port\", str(port)],
    }
";

#[test]
fn a_loop_over_the_items_of_a_literal_dict_reads_each_list() {
    let parsed = parse_module(&format!(
        "{SERVICES}    for name, command in commands.items():\n        subprocess.Popen(command)\n"
    ));
    assert_eq!(
        subprocess_sites(&parsed),
        ["param tools"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_loop_over_the_values_of_a_literal_dict_reads_each_list() {
    let parsed = parse_module(&format!(
        "{SERVICES}    for command in commands.values():\n        subprocess.Popen(command)\n"
    ));
    assert_eq!(
        subprocess_sites(&parsed),
        ["param tools"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_loop_over_the_keys_of_a_literal_dict_reads_each_key() {
    let parsed = parse_module(&format!(
        "{SERVICES}    for name in commands.keys():\n        subprocess.run([name, \"--version\"])\n"
    ));
    assert!(subprocess_sites(&parsed).is_empty(), "{:?}", parsed.sites());
}

#[test]
fn a_loop_over_a_literal_tuple_of_lists_reads_each_list() {
    let parsed = parse_module(
        "def serve(tools):
    for command in ([str(tools / \"etcd\"), \"--data-dir\", \"etcd\"], [str(tools / \"kube-apiserver\")]):
        subprocess.Popen(command)
",
    );
    assert_eq!(
        subprocess_sites(&parsed),
        ["param tools"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn os_execvp_reads_a_list_extended_with_plus_equals() {
    let parsed = parse_module(
        "def replace(tools):
    command = [str(tools / \"kubectl\")]
    command += [\"get\", \"pods\"]
    os.execvp(command[0], command)
",
    );
    assert_eq!(
        subprocess_sites(&parsed),
        ["param tools"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn os_spawnv_reads_a_splat_of_a_local_literal_list() {
    let parsed = parse_module(
        "def spawn(tools):
    command = [str(tools / \"kubectl\"), \"get\"]
    os.spawnv(os.P_WAIT, str(tools / \"kubectl\"), [*command, \"pods\"])
",
    );
    assert_eq!(
        subprocess_sites(&parsed),
        ["param tools"],
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_program_word_from_the_environment_keeps_an_unbounded_site() {
    let parsed = parse_module(
        "def start():
    command = [os.environ[\"TOOL\"], \"get\"]
    command += [\"pods\"]
    subprocess.run([*command])
",
    );
    assert!(
        subprocess_sites(&parsed).contains(&"unbounded".to_string()),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn an_interpreter_with_a_computed_script_keeps_a_site() {
    for interpreter in ["\"python\"", "sys.executable"] {
        let parsed = parse_module(&format!(
            "def start():
    command = [{interpreter}]
    command += [script_of(), \"--fast\"]
    subprocess.run(command)
"
        ));
        assert!(
            subprocess_sites(&parsed).contains(&"unbounded".to_string()),
            "{:?}",
            parsed.sites()
        );
    }
}

#[test]
fn an_inserted_word_keeps_a_site() {
    let parsed = parse_module(
        "def start():
    command = [\"status\", \"--short\"]
    command += [\"--branch\"]
    command.insert(0, tool_of())
    subprocess.run(command)
",
    );
    assert!(
        subprocess_sites(&parsed).contains(&"unbounded".to_string()),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_list_from_a_call_keeps_a_site() {
    let parsed = parse_module(
        "def start():
    command = build()
    subprocess.run([*command, \"--fast\"])
",
    );
    assert!(
        subprocess_sites(&parsed).contains(&"unbounded".to_string()),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn plus_equals_with_a_call_result_keeps_a_site() {
    let parsed = parse_module(
        "def start():
    command = [\"git\", \"status\"]
    command += extra()
    subprocess.run(command)
",
    );
    assert!(
        subprocess_sites(&parsed).contains(&"unbounded".to_string()),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn plus_equals_with_a_string_keeps_a_site() {
    let parsed = parse_module(
        "def start(name):
    command = []
    command += name
    command += [\"--version\"]
    subprocess.run(command)
",
    );
    assert!(
        subprocess_sites(&parsed).contains(&"param name".to_string()),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_view_of_a_computed_dict_keeps_a_site() {
    let parsed = parse_module(
        "def start():
    for command in load().values():
        subprocess.run(command)
",
    );
    assert!(
        subprocess_sites(&parsed).contains(&"unbounded".to_string()),
        "{:?}",
        parsed.sites()
    );
}

#[test]
fn a_computed_data_word_in_a_test_file_keeps_a_site() {
    let parsed = parse_test(
        "def test_diff():
    command = [\"diff\", \"golden.txt\"]
    command += [os.environ[\"ACTUAL\"]]
    subprocess.run(command)
",
    );
    assert_eq!(reader_sites(&parsed), ["unbounded"], "{:?}", parsed.sites());
}

#[test]
fn a_computed_data_word_in_a_module_is_a_reader_site() {
    let parsed = parse_module(
        "def diff():
    command = [\"diff\", \"golden.txt\"]
    command += [os.environ[\"ACTUAL\"]]
    subprocess.run(command)
",
    );
    assert!(subprocess_sites(&parsed).is_empty(), "{:?}", parsed.sites());
    assert_eq!(reader_sites(&parsed), ["unbounded"], "{:?}", parsed.sites());
}

#[test]
fn a_conditional_extension_keeps_a_site() {
    let parsed = parse_module(
        "def start(tool):
    command = []
    if verbose():
        command += [tool]
    command += [\"status\"]
    subprocess.run(command)
",
    );
    assert!(
        subprocess_sites(&parsed).contains(&"unbounded".to_string()),
        "{:?}",
        parsed.sites()
    );
}
