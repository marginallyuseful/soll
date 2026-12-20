//! Parameter annotations must not change the class of a site or any record of a module.

mod python_support;

use python_support::{parse, parse_at, parse_test_module, Parsed};
use soll_parser::python::{PythonSiteClass, PythonSiteKind, PYTHON_PROGRAMS};

fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Param {
        function: function.to_string(),
        parameter: parameter.to_string(),
        prefix: None,
    })
}

fn annotated_parameter(parameter: &str) -> String {
    let parameter = parameter.trim();
    let keeps_form =
        parameter.is_empty() || parameter == "*" || parameter == "/" || parameter.contains(':');
    if keeps_form {
        return parameter.to_string();
    }
    match parameter.split_once('=') {
        Some((name, default)) => format!("{}: int = {}", name.trim(), default.trim()),
        None => format!("{parameter}: str"),
    }
}

fn top_level_parts(list: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut depth = 0usize;
    for character in list.chars() {
        match character {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().expect("one part").push(character);
    }
    parts
}

fn closing_parenthesis(source: &str, open: usize) -> usize {
    let mut depth = 0usize;
    for (offset, character) in source[open..].char_indices() {
        match character {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return open + offset;
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced parameter list in {source}");
}

fn annotate(source: &str) -> String {
    let mut annotated = String::new();
    let mut rest = source;
    while let Some(start) = rest.find("def ") {
        let open = start + rest[start..].find('(').expect("parameter list");
        let close = closing_parenthesis(rest, open);
        let parameters: Vec<String> = top_level_parts(&rest[open + 1..close])
            .iter()
            .map(|parameter| annotated_parameter(parameter))
            .collect();
        annotated.push_str(&rest[..=open]);
        annotated.push_str(&parameters.join(", "));
        rest = &rest[close..];
    }
    annotated.push_str(rest);
    annotated
}

#[derive(Debug, PartialEq)]
struct Records {
    sites: Vec<(PythonSiteKind, Option<PythonSiteClass>)>,
    path_refs: Vec<String>,
    string_targets: Vec<(String, String)>,
    main_modules: Vec<(String, String)>,
    session_plugins: Vec<(String, String)>,
    imports: usize,
    hooks: Option<Vec<String>>,
    script_marker: Option<bool>,
    programs: Vec<String>,
    errors: usize,
}

fn records(parsed: &Parsed) -> Records {
    Records {
        sites: parsed.sites(),
        path_refs: parsed
            .path_refs()
            .into_iter()
            .map(|(kind, anchor, path)| format!("{kind:?} {anchor:?} {path}"))
            .collect(),
        string_targets: parsed.string_targets(),
        main_modules: parsed.main_modules(),
        session_plugins: parsed.session_plugins(),
        imports: parsed.imports().len(),
        hooks: parsed.hooks(),
        script_marker: parsed.script_marker(),
        programs: parsed
            .file
            .annotations
            .get(&PYTHON_PROGRAMS)
            .unwrap_or_default()
            .into_iter()
            .map(|word| word.value)
            .collect(),
        errors: parsed.error_count(),
    }
}

const PRODUCTION_PATH: &str = "pkg/mod.py";
const TEST_PATH: &str = "tests/test_x.py";

const ROWS: &[(&str, &str, &str)] = &[
    (
        "varargs command",
        PRODUCTION_PATH,
        "import subprocess\n\ndef a1(*command):\n    subprocess.run(command, check=True)\n",
    ),
    (
        "varargs commands in a comprehension",
        PRODUCTION_PATH,
        "import subprocess\n\ndef a2(*commands):\n    processes = [subprocess.Popen(command) for command in commands]\n    for process in processes:\n        process.wait()\n",
    ),
    (
        "argv built in steps for execv",
        PRODUCTION_PATH,
        "import os\n\ndef a3(binary, root):\n    args = [str(binary), \"--x\"]\n    args += [\"--y\", str(root)]\n    os.execv(binary, [*args, \"z\"])\n",
    ),
    (
        "nested function with varargs and outer parameters",
        PRODUCTION_PATH,
        "import subprocess\n\ndef a4(kube_bin, work, port):\n    def kubectl(*arguments, stdin=None):\n        command = [str(kube_bin / \"kubectl\"), \"--kubeconfig\", str(work / \"kubeconfig\")]\n        command += [\"--server\", f\"https://127.0.0.1:{port}\"]\n        return subprocess.run([*command, *arguments], input=stdin, check=True)\n\n    return kubectl\n",
    ),
    (
        "plain command parameter",
        PRODUCTION_PATH,
        "import subprocess\n\ndef a5(command):\n    subprocess.run(command, check=True)\n",
    ),
    (
        "dict of argv lists in a loop",
        PRODUCTION_PATH,
        "import subprocess\n\ndef a6(kube_bin, etcd):\n    commands = {\"etcd\": [*(str(kube_bin / \"etcd\"), \"--data-dir\", \"d\"), *(\"--listen\", etcd)]}\n    for name, command in commands.items():\n        subprocess.Popen(command)\n",
    ),
    (
        "module tuple splat in execv argv",
        PRODUCTION_PATH,
        "import os\n\n_RULES = (\"--a\", \"--b\")\n\ndef run(binary, root, src, tests):\n    args = [str(binary), *_RULES, str(root)]\n    os.execv(binary, [*args, str(src), str(tests)])\n",
    ),
    (
        "os.system with a parameter",
        PRODUCTION_PATH,
        "import os\n\ndef run(line):\n    os.system(line)\n",
    ),
    (
        "open of a parameter",
        PRODUCTION_PATH,
        "def read(path):\n    with open(path) as handle:\n        return handle.read()\n",
    ),
    (
        "Path.read_text of a parameter",
        PRODUCTION_PATH,
        "from pathlib import Path\n\ndef read(name):\n    return Path(name).read_text()\n",
    ),
    (
        "subprocess argv built in steps",
        PRODUCTION_PATH,
        "import subprocess\n\ndef run(target, verbose=False):\n    argv = [\"tool\"]\n    argv.append(target)\n    argv += [\"--verbose\"]\n    subprocess.run(argv, check=True)\n",
    ),
    (
        "join of a parameter and a literal",
        PRODUCTION_PATH,
        "import os\n\ndef read(root):\n    return open(os.path.join(root, \"data.txt\")).read()\n",
    ),
    (
        "lambda with a default",
        PRODUCTION_PATH,
        "def reader(root):\n    load = lambda path=root: open(path).read()\n    return load\n",
    ),
    (
        "method with self",
        PRODUCTION_PATH,
        "import subprocess\n\nclass Runner:\n    def run(self, command, *extra):\n        subprocess.run([command, *extra])\n",
    ),
    (
        "classmethod with cls",
        PRODUCTION_PATH,
        "class Store:\n    @classmethod\n    def load(cls, path):\n        return open(path).read()\n",
    ),
    (
        "nested function that closes over an outer parameter",
        PRODUCTION_PATH,
        "def outer(root):\n    def inner():\n        return open(root).read()\n    return inner\n",
    ),
    (
        "keyword-only parameters",
        PRODUCTION_PATH,
        "import subprocess\n\ndef run(*, command, check=True):\n    subprocess.run(command, check=check)\n",
    ),
    (
        "positional-only parameters",
        PRODUCTION_PATH,
        "import subprocess\n\ndef run(command, /, cwd=None):\n    subprocess.run(command, cwd=cwd)\n",
    ),
    (
        "keyword arguments splat",
        PRODUCTION_PATH,
        "import subprocess\n\ndef run(command, **options):\n    subprocess.run(command, **options)\n",
    ),
    (
        "helper called with tmp_path in a test",
        TEST_PATH,
        "def write(base):\n    return open(base / \"out.txt\", \"w\")\n\ndef test_write(tmp_path):\n    write(tmp_path)\n",
    ),
    (
        "test that reads a file below tmp_path",
        TEST_PATH,
        "def test_read(tmp_path, monkeypatch):\n    path = tmp_path / \"in.txt\"\n    path.write_text(\"x\")\n    assert open(path).read() == \"x\"\n",
    ),
];

mod annotation_helper {
    use super::*;

    #[test]
    fn helper_annotates_each_parameter_form() {
        assert_eq!(
            annotate("def f(a, *b, c=1, **d):\n    pass\n"),
            "def f(a: str, *b: str, c: int = 1, **d: str):\n    pass\n"
        );
        assert_eq!(
            annotate("def g(self, x, /, *, y=(1, 2)):\n    pass\n"),
            "def g(self: str, x: str, /, *, y: int = (1, 2)):\n    pass\n"
        );
    }
}

mod class_rule {
    use super::*;

    #[test]
    fn annotations_never_change_sites_or_records() {
        let mut mismatches = Vec::new();
        for (name, path, source) in ROWS {
            let annotated = annotate(source);
            assert_ne!(
                &annotated, source,
                "row {name} has no parameter to annotate"
            );
            let plain = records(&parse_at(path, source));
            let typed = records(&parse_at(path, &annotated));
            assert_eq!(plain.errors, 0, "row {name} does not parse");
            if plain != typed {
                mismatches.push(format!("{name}:\n  plain {plain:?}\n  typed {typed:?}"));
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn table_has_at_least_fifteen_rows_with_sites() {
        let rows_with_sites = ROWS
            .iter()
            .filter(|(_, path, source)| !parse_at(path, source).sites().is_empty())
            .count();
        assert!(
            rows_with_sites >= 15,
            "only {rows_with_sites} rows give sites"
        );
    }
}

mod probe {
    use super::*;

    #[test]
    fn typed_varargs_command_is_a_parameter_site() {
        let parsed = parse(
            "import subprocess\n\ndef a1(*command: str) -> None:\n    subprocess.run(command, check=True)\n",
        );
        assert_eq!(
            parsed.site_class(PythonSiteKind::SubprocessUnresolved),
            param("a1", "command")
        );
    }

    #[test]
    fn typed_varargs_commands_in_a_comprehension_is_a_parameter_site() {
        let parsed = parse(
            "import subprocess\n\ndef a2(*commands: list[str]) -> None:\n    processes = [subprocess.Popen(command) for command in commands]\n    for process in processes:\n        process.wait()\n",
        );
        assert_eq!(
            parsed.site_class(PythonSiteKind::SubprocessUnresolved),
            param("a2", "commands")
        );
    }

    #[test]
    fn typed_keyword_splat_is_a_parameter_site() {
        let parsed = parse(
            "import subprocess\n\ndef run(**options: str) -> None:\n    subprocess.run(options[\"argv\"])\n",
        );
        let plain = parse(
            "import subprocess\n\ndef run(**options) -> None:\n    subprocess.run(options[\"argv\"])\n",
        );
        assert_eq!(parsed.sites(), plain.sites());
    }

    #[test]
    fn typed_varargs_in_a_test_module_matches_the_plain_form() {
        let typed = parse_test_module(
            "import subprocess\n\ndef helper(*argv: str):\n    subprocess.run(argv)\n\ndef test_x(tmp_path):\n    helper(\"tool\", str(tmp_path))\n",
        );
        let plain = parse_test_module(
            "import subprocess\n\ndef helper(*argv):\n    subprocess.run(argv)\n\ndef test_x(tmp_path):\n    helper(\"tool\", str(tmp_path))\n",
        );
        assert_eq!(records(&typed), records(&plain));
    }
}
