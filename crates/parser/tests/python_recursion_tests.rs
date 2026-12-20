//! A name that a call binds to a value of itself must not make a walk recurse without end.
//! Each input runs in a thread with a small stack, so an unbounded walk aborts the test run.

mod python_support;

use python_support::{parse_at, parse_test_module};
use soll_parser::python::{PythonSiteClass, PythonSiteKind};

type Sites = Vec<(PythonSiteKind, Option<PythonSiteClass>)>;

const SMALL_STACK: usize = 512 * 1024;

const TEST_HEADER: &str =
    "import functools, subprocess\nfrom pathlib import Path\nROOT = Path(__file__).parent.parent\n";

const TEST_SETUP: &str = "def test_a(tmp_path):\n    target = ROOT / \"scripts\" / \"tool.py\"\n    script = tmp_path / \"run.sh\"\n";

const TEST_RUN: &str = "    subprocess.run([\"sh\", str(script)], check=True)\n";

const SELF_BOUND_MODULE_LINES: &[&str] = &[
    "x = str(x)\n",
    "x = g(x)\n",
    "import functools\nprint = functools.partial(print, flush=True)\n",
    "from pkgutil import extend_path\n__path__ = extend_path(__path__, __name__)\n",
    "def f(x):\n    x = g(x)\n",
    "a = f(b)\nb = f(a)\n",
];

fn sites_with_a_small_stack(path: &'static str, source: String) -> Sites {
    std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(move || parse_at(path, &source).sites())
        .expect("spawn a parse thread")
        .join()
        .expect("the parse thread ends")
}

fn test_function_sites(body: &str) -> Sites {
    sites_with_a_small_stack(
        "tests/test_a.py",
        format!("{TEST_HEADER}{TEST_SETUP}{body}{TEST_RUN}"),
    )
}

fn assert_unbounded_site(body: &str) {
    let sites = test_function_sites(body);
    assert!(
        sites
            .iter()
            .any(|(_, class)| *class == Some(PythonSiteClass::Unbounded)),
        "{body}: {sites:?}"
    );
}

#[test]
fn a_module_file_with_a_self_bound_name_finishes() {
    for line in SELF_BOUND_MODULE_LINES {
        sites_with_a_small_stack("pkg/mod.py", line.to_string());
    }
}

#[test]
fn a_test_file_with_a_self_bound_name_finishes() {
    for line in SELF_BOUND_MODULE_LINES {
        sites_with_a_small_stack("tests/test_x.py", line.to_string());
    }
}

#[test]
fn the_namespace_package_form_in_an_init_file_finishes() {
    let source = "from pkgutil import extend_path\n__path__ = extend_path(__path__, __name__)\n";
    sites_with_a_small_stack("pkg/__init__.py", source.to_string());
}

#[test]
fn the_support_parsers_finish_on_a_self_bound_name_with_a_small_stack() {
    let parsed_sites = std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(|| parse_test_module("x = str(x)\nopen(x)\n").sites())
        .expect("spawn a parse thread")
        .join();
    assert!(parsed_sites.is_ok());
}

#[test]
fn a_self_bound_text_without_a_path_written_to_a_temporary_file_finishes() {
    test_function_sites("    x = str(x)\n    script.write_text(x)\n");
    test_function_sites("    x = g(x)\n    script.write_text(x)\n");
}

#[test]
fn a_self_bound_text_with_a_repository_path_written_to_a_temporary_file_gives_a_site() {
    assert_unbounded_site("    x = g(x, f\"python3 {target}\\n\")\n    script.write_text(x)\n");
}

#[test]
fn a_mutually_bound_text_with_a_repository_path_written_to_a_temporary_file_gives_a_site() {
    assert_unbounded_site(
        "    a = g(b, f\"python3 {target}\\n\")\n    b = g(a)\n    script.write_text(b)\n",
    );
}

#[test]
fn a_self_bound_print_partial_that_writes_a_repository_path_gives_a_site() {
    assert_unbounded_site(
        "    print = functools.partial(print, flush=True)\n    print(f\"python3 {target}\", file=open(script, \"w\"))\n",
    );
}

#[test]
fn a_rebound_parameter_written_to_a_temporary_file_finishes() {
    test_function_sites(
        "    def f(x):\n        x = g(x)\n        script.write_text(x)\n    f(f\"python3 {target}\\n\")\n",
    );
}
