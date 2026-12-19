//! Records and sites for a word program, an absolute join operand, a link and a parameter inside a word.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonPathAnchor, PythonPathKind, PythonSiteClass};

use PythonPathAnchor::{Cwd, FileDir};
use PythonPathKind::{FileRead, Subprocess};

fn parse_test(source: &str) -> Parsed {
    parse_at("tests/test_a.py", source)
}

fn path(
    kind: PythonPathKind,
    anchor: PythonPathAnchor,
    path: &str,
) -> (PythonPathKind, PythonPathAnchor, String) {
    (kind, anchor, path.to_string())
}

fn has_unbounded_site(parsed: &Parsed) -> bool {
    parsed
        .sites()
        .iter()
        .any(|(_, class)| matches!(class, None | Some(PythonSiteClass::Unbounded)))
}

fn param_sites(parsed: &Parsed) -> Vec<PythonSiteClass> {
    parsed
        .sites()
        .into_iter()
        .filter_map(|(_, class)| class)
        .filter(|class| matches!(class, PythonSiteClass::Param { .. }))
        .collect()
}

const HEADER: &str = "import os, subprocess, sys\nfrom pathlib import Path\nHERE = os.path.dirname(__file__)\nROOT = Path(__file__).parent\nSCRIPT = os.path.join(HERE, \"scripts\", \"x.py\")\nVENV = os.path.join(HERE, \"venv\")\n";

fn with_header(body: &str) -> String {
    format!("{HEADER}{body}")
}

mod a_join_with_an_absolute_operand {
    use super::*;

    fn assert_records_the_script(body: &str) {
        let parsed = parse_test(&with_header(body));
        assert!(
            parsed
                .path_refs()
                .contains(&path(Subprocess, FileDir, "scripts/x.py")),
            "{:?}",
            parsed.path_refs()
        );
    }

    #[test]
    fn keeps_the_operand_in_a_direct_join() {
        assert_records_the_script(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, os.path.join(tmp_path, SCRIPT)])\n",
        );
    }

    #[test]
    fn keeps_the_operand_in_a_helper_return() {
        assert_records_the_script(
            "def where(tmp_path):\n    return os.path.join(tmp_path, SCRIPT)\ndef test_a(tmp_path):\n    subprocess.run([sys.executable, where(tmp_path)])\n",
        );
    }

    #[test]
    fn keeps_the_operand_in_an_unpacking() {
        assert_records_the_script(
            "def test_a(tmp_path):\n    d, s = tmp_path, os.path.join(tmp_path, SCRIPT)\n    subprocess.run([sys.executable, s])\n",
        );
    }

    #[test]
    fn keeps_the_operand_of_the_division_operator() {
        assert_records_the_script(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, str(tmp_path / ROOT / \"scripts\" / \"x.py\")])\n",
        );
    }

    #[test]
    fn keeps_the_operand_of_joinpath() {
        assert_records_the_script(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, str(tmp_path.joinpath(SCRIPT))])\n",
        );
    }

    #[test]
    fn keeps_the_operand_of_a_path_constructor() {
        assert_records_the_script(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, str(Path(tmp_path, SCRIPT))])\n",
        );
    }

    #[test]
    fn gives_a_site_for_an_unknown_operand() {
        let parsed = parse_test(&with_header(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, os.path.join(tmp_path, os.environ[\"S\"])])\n",
        ));
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn keeps_a_relative_operand_below_the_temporary_directory() {
        let parsed = parse_test(&with_header(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, os.path.join(tmp_path, \"x.py\")])\n",
        ));
        assert!(parsed.path_refs().is_empty(), "{:?}", parsed.path_refs());
        assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    }
}

mod a_link_to_a_repository_file {
    use super::*;

    fn assert_reads_the_source(method: &str) {
        let parsed = parse_test(&with_header(&format!(
            "def copy(tmp_path):\n    dst = tmp_path / \"x.py\"\n    dst.{method}(ROOT / \"scripts\" / \"x.py\")\n    return dst\ndef test_a(tmp_path):\n    subprocess.run([sys.executable, copy(tmp_path)])\n"
        )));
        assert!(
            parsed
                .path_refs()
                .contains(&path(FileRead, FileDir, "scripts/x.py")),
            "{:?}",
            parsed.path_refs()
        );
    }

    #[test]
    fn records_the_source_of_symlink_to() {
        assert_reads_the_source("symlink_to");
    }

    #[test]
    fn records_the_source_of_hardlink_to() {
        assert_reads_the_source("hardlink_to");
    }
}

mod a_word_program {
    use super::*;

    #[test]
    fn scans_the_script_after_an_interpreter_path() {
        let parsed = parse_test(&with_header(
            "def test_a():\n    subprocess.run(f\"{VENV}/bin/python scripts/x.py\", shell=True)\n",
        ));
        assert!(
            parsed
                .path_refs()
                .contains(&path(Subprocess, Cwd, "scripts/x.py")),
            "{:?}",
            parsed.path_refs()
        );
    }

    #[test]
    fn scans_the_module_after_an_interpreter_path() {
        let parsed = parse_test(&with_header(
            "def test_a():\n    subprocess.run(f\"{VENV}/bin/python -m pytest\", shell=True)\n",
        ));
        let modules: Vec<String> = parsed
            .main_modules()
            .into_iter()
            .map(|(module, _)| module)
            .collect();
        assert!(modules.contains(&"pytest".to_string()), "{modules:?}");
    }

    #[test]
    fn gives_a_site_when_the_program_does_not_evaluate() {
        let parsed = parse_test(&with_header(
            "def test_a():\n    subprocess.run(f\"{os.environ['V']}/bin/tool scripts/x.py\", shell=True)\n",
        ));
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }
}

mod a_parameter_inside_a_word {
    use super::*;

    #[test]
    fn gives_an_unbounded_site_after_literal_text() {
        let parsed = parse_test(
            "import subprocess\ndef f(v):\n    subprocess.run(f\"python scripts/r.py < golden{v}\", shell=True)\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
        assert!(param_sites(&parsed).is_empty(), "{:?}", parsed.sites());
    }

    #[test]
    fn gives_an_unbounded_site_before_literal_text() {
        let parsed =
            parse_test("import subprocess\ndef f(v):\n    subprocess.run(f\"python tool{v}.py\", shell=True)\n");
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
        assert!(param_sites(&parsed).is_empty(), "{:?}", parsed.sites());
    }

    #[test]
    fn keeps_the_param_class_for_the_whole_word() {
        let parsed = parse_test(
            "import subprocess\ndef f(v):\n    subprocess.run(f\"python {v}\", shell=True)\n",
        );
        assert!(!param_sites(&parsed).is_empty(), "{:?}", parsed.sites());
    }

    #[test]
    fn keeps_the_param_class_after_a_directory_prefix() {
        let parsed = parse_test(
            "import subprocess\ndef f(v):\n    subprocess.run(f\"python scripts/{v}\", shell=True)\n",
        );
        assert!(!param_sites(&parsed).is_empty(), "{:?}", parsed.sites());
    }
}

mod duplicates {
    use super::*;

    #[test]
    fn records_a_script_once() {
        let parsed = parse_test(&with_header(
            "def test_a():\n    subprocess.run(f\"exec {sys.executable} {SCRIPT}\", shell=True)\n",
        ));
        let script = path(Subprocess, FileDir, "scripts/x.py");
        let count = parsed
            .path_refs()
            .into_iter()
            .filter(|reference| *reference == script)
            .count();
        assert_eq!(count, 1, "{:?}", parsed.path_refs());
    }

    #[test]
    fn gives_one_site_per_class() {
        let parsed = parse_test(
            "import subprocess\ndef f(v):\n    subprocess.run(f\"python tool{v}.py\", shell=True)\n",
        );
        let sites = parsed.sites();
        let distinct: Vec<_> = sites
            .iter()
            .enumerate()
            .filter(|(index, site)| !sites[..*index].contains(site))
            .collect();
        assert_eq!(distinct.len(), sites.len(), "{sites:?}");
    }
}

mod branching_rebindings {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    const TIME_LIMIT: Duration = Duration::from_secs(10);

    fn branching_source(choices: usize, names: usize) -> String {
        let mut source = String::from(
            "from pathlib import Path\ndef test_x(c):\n    a0 = Path(__file__).parent\n",
        );
        for name in 1..=names {
            for choice in 0..choices {
                source.push_str(&format!(
                    "    if c == {choice}:\n        a{name} = a{previous} / 'p{choice}'\n",
                    previous = name - 1
                ));
            }
        }
        source.push_str(&format!("    open(a{names})\n"));
        source
    }

    #[test]
    fn parse_in_linear_time() {
        let source = branching_source(2, 22);
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let _ = sender.send(parse_test(&source).sites());
        });
        let sites = receiver
            .recv_timeout(TIME_LIMIT)
            .expect("22 names with 2 bindings each parse within the limit");
        assert!(
            sites
                .iter()
                .any(|(_, class)| matches!(class, Some(PythonSiteClass::Unbounded))),
            "{sites:?}"
        );
    }
}
