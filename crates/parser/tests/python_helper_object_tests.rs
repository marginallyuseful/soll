//! Varargs parameters, splats of displays and objects built by helpers of the same file.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonPathKind, PythonSiteClass};

const HEADER: &str = "import os, shutil, subprocess, sys\nfrom dataclasses import dataclass\nfrom pathlib import Path\nfrom types import SimpleNamespace\nfrom typing import NamedTuple\nROOT = Path(__file__).parent\n";

fn parse_module(body: &str) -> Parsed {
    parse_at("pkg/tool.py", &format!("{HEADER}{body}"))
}

fn parse_test(body: &str) -> Parsed {
    parse_at("tests/test_a.py", &format!("{HEADER}{body}"))
}

fn classes(parsed: &Parsed) -> Vec<Option<PythonSiteClass>> {
    parsed.sites().into_iter().map(|(_, class)| class).collect()
}

fn is_param(class: &Option<PythonSiteClass>, expected: &str) -> bool {
    matches!(class, Some(PythonSiteClass::Param { parameter, .. }) if parameter == expected)
}

fn assert_only_params(parsed: &Parsed, parameter: &str) {
    let classes = classes(parsed);
    assert!(
        !classes.is_empty() && classes.iter().all(|class| is_param(class, parameter)),
        "{classes:?}"
    );
}

fn assert_no_sites(parsed: &Parsed) {
    assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
}

fn assert_keeps_site(parsed: &Parsed) {
    assert!(
        parsed
            .sites()
            .iter()
            .any(|(_, class)| !matches!(class, Some(PythonSiteClass::Param { .. }))),
        "{:?} {:?}",
        parsed.sites(),
        parsed.path_refs()
    );
}

fn has_record(parsed: &Parsed, kind: PythonPathKind, path: &str) -> bool {
    parsed
        .path_refs()
        .iter()
        .any(|(found, _, value)| *found == kind && value == path)
}

mod a_varargs_parameter {
    use super::*;

    #[test]
    fn gives_param_to_a_whole_varargs_command() {
        let parsed = parse_module("def run(*command):\n    subprocess.run(command, check=True)\n");
        assert_only_params(&parsed, "command");
    }

    #[test]
    fn gives_param_to_a_comprehension_over_varargs() {
        let parsed = parse_module(
            "def run_concurrently(*commands):\n    processes = [subprocess.Popen(command) for command in commands]\n    return processes\n",
        );
        assert_only_params(&parsed, "commands");
    }

    #[test]
    fn gives_param_to_a_loop_over_varargs() {
        let parsed = parse_module(
            "def run_all(*commands):\n    for command in commands:\n        subprocess.run(command)\n",
        );
        assert_only_params(&parsed, "commands");
    }

    #[test]
    fn gives_param_to_a_list_with_a_varargs_splat() {
        let parsed = parse_module(
            "def outer(kube_bin, work, port):\n    def kubectl(*arguments, stdin=None):\n        command = [str(kube_bin), \"--kubeconfig\", str(work / \"kubeconfig\")]\n        command += [\"--server\", f\"https://127.0.0.1:{port}\"]\n        return subprocess.run([*command, *arguments], input=stdin)\n    return kubectl\n",
        );
        assert!(
            classes(&parsed)
                .iter()
                .all(|class| matches!(class, Some(PythonSiteClass::Param { .. }))),
            "{:?}",
            parsed.sites()
        );
    }

    #[test]
    fn gives_param_to_a_keyword_only_parameter() {
        let parsed = parse_module("def run(*, command):\n    subprocess.run(command)\n");
        assert_only_params(&parsed, "command");
    }

    #[test]
    fn gives_param_to_a_kwargs_item() {
        let parsed =
            parse_module("def run(**options):\n    subprocess.run(options[\"command\"])\n");
        assert_only_params(&parsed, "options");
    }
}

mod a_splat_of_a_display {
    use super::*;

    #[test]
    fn reads_the_words_of_a_tuple_display_splat() {
        let parsed = parse_module(
            "def start(kube_bin, work, etcd):\n    commands = {\"etcd\": [*(str(kube_bin), \"--data-dir\", str(work / \"etcd\")), *(\"--listen-client-urls\", etcd)]}\n    processes = {}\n    for name, command in commands.items():\n        processes[name] = subprocess.Popen(command)\n    return processes\n",
        );
        assert!(
            classes(&parsed)
                .iter()
                .all(|class| matches!(class, Some(PythonSiteClass::Param { .. }))),
            "{:?}",
            parsed.sites()
        );
    }

    #[test]
    fn gives_a_joined_parameter_program_the_param_class() {
        let parsed = parse_module(
            "def start(kube_bin):\n    subprocess.Popen([*(str(kube_bin / \"etcd\"), \"--data-dir\")])\n",
        );
        assert_eq!(
            classes(&parsed),
            vec![Some(PythonSiteClass::Param {
                function: "start".to_string(),
                parameter: "kube_bin".to_string(),
                prefix: None,
            })]
        );
    }

    #[test]
    fn reads_a_module_tuple_splat_with_a_param_program() {
        let parsed = parse_module(
            "_RULES = (\"--a\", \"--b\")\ndef lint(binary, root, src, tests):\n    args = [str(binary), *_RULES, str(root)]\n    os.execv(binary, [*args, str(src), str(tests)])\n",
        );
        assert_only_params(&parsed, "binary");
    }

    #[test]
    fn records_a_repository_script_in_a_tuple_splat() {
        let parsed = parse_test(
            "def test_a():\n    subprocess.run([*(sys.executable, str(ROOT / \"x.py\"))])\n",
        );
        assert!(
            has_record(&parsed, PythonPathKind::Subprocess, "x.py"),
            "{:?} {:?}",
            parsed.path_refs(),
            parsed.sites()
        );
    }
}

mod a_helper_object {
    use super::*;

    const DATACLASS: &str = "@dataclass\nclass Workspace:\n    studio: Path\n    copy: Path\n";

    #[test]
    fn drops_the_site_of_a_dataclass_field_from_tmp_path() {
        let parsed = parse_test(&format!(
            "{DATACLASS}def workspace(root, placed):\n    return Workspace(studio=root / \"studio\", copy=root / \"copy\")\ndef test_a(tmp_path):\n    ws = workspace(tmp_path, 1)\n    assert (ws.studio / \"CODEOWNERS\").read_text()\n    assert (ws.copy / \"app/main.py\").read_text()\n"
        ));
        assert_no_sites(&parsed);
    }

    #[test]
    fn drops_the_site_of_a_named_tuple_field() {
        let parsed = parse_test(
            "class Result(NamedTuple):\n    output_file: Path\ndef build(root):\n    return Result(root / \"out.txt\")\ndef test_a(tmp_path):\n    result = build(tmp_path)\n    output = result.output_file\n    assert output.read_text()\n",
        );
        assert_no_sites(&parsed);
    }

    #[test]
    fn drops_the_site_of_a_simple_namespace_field() {
        let parsed = parse_test(
            "def workspace(root):\n    return SimpleNamespace(studio=root / \"studio\")\ndef test_a(tmp_path):\n    ws = workspace(tmp_path)\n    assert (ws.studio / \"x\").read_text()\n",
        );
        assert_no_sites(&parsed);
    }

    #[test]
    fn drops_the_site_of_a_plain_class_with_parameter_fields() {
        let parsed = parse_test(
            "class Workspace:\n    def __init__(self, studio):\n        self.studio = studio\ndef test_a(tmp_path):\n    ws = Workspace(tmp_path / \"studio\")\n    assert (ws.studio / \"x\").read_text()\n",
        );
        assert_no_sites(&parsed);
    }

    #[test]
    fn keeps_the_site_of_a_repository_path_argument() {
        let parsed = parse_test(&format!(
            "{DATACLASS}def test_a(tmp_path):\n    ws = Workspace(studio=ROOT / \"x\", copy=tmp_path)\n    assert (ws.copy / \"y\").read_text()\n"
        ));
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_a_class_that_stores_a_repository_root() {
        let parsed = parse_test(
            "REPO_ROOT = ROOT.parent\nclass Workspace:\n    def __init__(self, studio):\n        self.studio = studio\n        self.root = REPO_ROOT\ndef test_a(tmp_path):\n    ws = Workspace(tmp_path)\n    assert (ws.studio / \"x\").read_text()\n",
        );
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_a_class_with_a_property() {
        let parsed = parse_test(
            "class Workspace:\n    def __init__(self, studio):\n        self.studio = studio\n    @property\n    def copy(self):\n        return ROOT / \"copy\"\ndef test_a(tmp_path):\n    ws = Workspace(tmp_path)\n    assert (ws.copy / \"x\").read_text()\n",
        );
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_a_class_with_getattr() {
        let parsed = parse_test(
            "class Workspace:\n    def __init__(self, studio):\n        self.studio = studio\n    def __getattr__(self, name):\n        return ROOT / name\ndef test_a(tmp_path):\n    ws = Workspace(tmp_path)\n    assert (ws.copy / \"x\").read_text()\n",
        );
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_a_dataclass_field_default() {
        let parsed = parse_test(
            "@dataclass\nclass Workspace:\n    studio: Path\n    copy: Path = ROOT / \"copy\"\ndef test_a(tmp_path):\n    ws = Workspace(tmp_path)\n    assert (ws.copy / \"x\").read_text()\n",
        );
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_a_method_call() {
        let parsed = parse_test(&format!(
            "{DATACLASS}def test_a(tmp_path):\n    ws = Workspace(studio=tmp_path, copy=tmp_path)\n    assert (ws.method() / \"x\").read_text()\n"
        ));
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_an_imported_helper_object() {
        let parsed = parse_test(
            "from support import workspace\ndef test_a(tmp_path):\n    ws = workspace(tmp_path)\n    assert (ws.studio / \"x\").read_text()\n",
        );
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_an_object_passed_to_a_call() {
        let parsed = parse_test(&format!(
            "{DATACLASS}def test_a(tmp_path):\n    ws = Workspace(studio=tmp_path, copy=tmp_path)\n    prepare(ws)\n    assert (ws.copy / \"y\").read_text()\n"
        ));
        assert_keeps_site(&parsed);
    }

    #[test]
    fn keeps_the_site_of_an_assigned_field() {
        let parsed = parse_test(&format!(
            "{DATACLASS}def test_a(tmp_path):\n    ws = Workspace(studio=tmp_path, copy=tmp_path)\n    ws.copy = ROOT\n    assert (ws.copy / \"y\").read_text()\n"
        ));
        assert_keeps_site(&parsed);
    }

    #[test]
    fn drops_the_site_of_a_record_unpacked_from_a_helper() {
        let parsed = parse_test(&format!(
            "{DATACLASS}def pair(root):\n    return Workspace(studio=root, copy=root), 1\ndef test_a(tmp_path):\n    ws, count = pair(tmp_path)\n    assert (ws.copy / \"y\").read_text()\n"
        ));
        assert_no_sites(&parsed);
    }
}
