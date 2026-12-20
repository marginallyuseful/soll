//! Absolute join operands, fixtures that create links, fixture order and fixture chain cost.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonFixtureValue, PythonPathAnchor, PythonPathKind, PYTHON_FIXTURES};

use PythonPathAnchor::Cwd;
use PythonPathKind::{FileRead, Subprocess};

const CONFTEST: &str = "tests/conftest.py";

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

fn fixture_values(parsed: &Parsed, name: &str) -> Vec<PythonFixtureValue> {
    parsed
        .file
        .annotations
        .get(&PYTHON_FIXTURES)
        .unwrap_or_default()
        .remove(name)
        .unwrap_or_default()
        .iter()
        .map(|value| PythonFixtureValue::decode(value))
        .collect()
}

const HEADER: &str = "import os, subprocess, sys\nfrom pathlib import Path\nimport pytest\nROOT = Path(__file__).parent\n";

fn with_header(body: &str) -> String {
    format!("{HEADER}{body}")
}

mod an_absolute_cwd_operand {
    use super::*;

    fn assert_records(body: &str, expected: (PythonPathKind, PythonPathAnchor, String)) {
        let parsed = parse_test(&with_header(body));
        assert!(
            parsed.path_refs().contains(&expected),
            "{:?} {:?}",
            parsed.path_refs(),
            parsed.sites()
        );
    }

    #[test]
    fn keeps_abspath_after_the_division_operator() {
        assert_records(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path / os.path.abspath(\"scripts/x.py\")])\n",
            path(Subprocess, Cwd, "scripts/x.py"),
        );
    }

    #[test]
    fn keeps_resolve_after_the_division_operator() {
        assert_records(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, tmp_path / Path(\"scripts/x.py\").resolve()])\n",
            path(Subprocess, Cwd, "scripts/x.py"),
        );
    }

    #[test]
    fn keeps_resolve_in_an_open_call() {
        assert_records(
            "def test_a(tmp_path):\n    open(tmp_path / Path(\"golden.txt\").resolve())\n",
            path(FileRead, Cwd, "golden.txt"),
        );
    }

    #[test]
    fn keeps_abspath_in_a_join() {
        assert_records(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, os.path.join(tmp_path, os.path.abspath(\"scripts/x.py\"))])\n",
            path(Subprocess, Cwd, "scripts/x.py"),
        );
    }

    #[test]
    fn keeps_getcwd_in_a_join() {
        assert_records(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, os.path.join(tmp_path, os.getcwd(), \"scripts\", \"x.py\")])\n",
            path(Subprocess, Cwd, "scripts/x.py"),
        );
    }

    #[test]
    fn keeps_path_cwd_after_the_division_operator() {
        assert_records(
            "def test_a(tmp_path):\n    open(tmp_path / Path.cwd() / \"golden.txt\")\n",
            path(FileRead, Cwd, "golden.txt"),
        );
    }

    #[test]
    fn reads_the_working_directory_as_the_cwd_anchor() {
        let parsed = parse_test(&with_header(
            "def test_a():\n    open(os.path.join(os.getcwd(), \"golden.txt\"))\n",
        ));
        assert_eq!(
            (parsed.path_refs(), parsed.sites()),
            (vec![path(FileRead, Cwd, "golden.txt")], vec![])
        );
    }

    #[test]
    fn keeps_a_relative_operand_below_the_temporary_directory() {
        let parsed = parse_test(&with_header(
            "def test_a(tmp_path):\n    open(tmp_path / Path(\"golden.txt\"))\n",
        ));
        assert!(
            !parsed
                .path_refs()
                .contains(&path(FileRead, Cwd, "golden.txt")),
            "{:?}",
            parsed.path_refs()
        );
    }
}

mod a_fixture_that_creates_a_link {
    use super::*;

    fn assert_other(body: &str) {
        let parsed = parse_at(CONFTEST, &with_header(body));
        assert_eq!(
            fixture_values(&parsed, "linked"),
            vec![PythonFixtureValue::Other]
        );
    }

    #[test]
    fn is_other_after_symlink_to() {
        assert_other(
            "@pytest.fixture\ndef linked(tmp_path):\n    link = tmp_path / \"link\"\n    link.symlink_to(ROOT / \"plugins\")\n    return link\n",
        );
    }

    #[test]
    fn is_other_after_hardlink_to() {
        assert_other(
            "@pytest.fixture\ndef linked(tmp_path):\n    link = tmp_path / \"link\"\n    link.hardlink_to(ROOT / \"plugins\" / \"plugmod.py\")\n    return link\n",
        );
    }

    #[test]
    fn is_other_after_os_symlink() {
        assert_other(
            "@pytest.fixture\ndef linked(tmp_path):\n    os.symlink(ROOT / \"plugins\", tmp_path / \"link\")\n    return tmp_path / \"link\"\n",
        );
    }

    #[test]
    fn is_other_after_os_link() {
        assert_other(
            "@pytest.fixture\ndef linked(tmp_path):\n    os.link(ROOT / \"plugmod.py\", tmp_path / \"plugmod.py\")\n    return tmp_path\n",
        );
    }

    #[test]
    fn is_other_when_the_temporary_value_is_the_link_target() {
        assert_other(
            "@pytest.fixture\ndef linked(tmp_path):\n    (ROOT / \"plugins\").symlink_to(tmp_path)\n    yield tmp_path\n",
        );
    }

    #[test]
    fn stays_temporary_without_a_link() {
        let parsed = parse_at(
            CONFTEST,
            &with_header(
                "@pytest.fixture\ndef linked(tmp_path):\n    link = tmp_path / \"link\"\n    link.mkdir()\n    return link\n",
            ),
        );
        assert_eq!(
            fixture_values(&parsed, "linked"),
            vec![PythonFixtureValue::Temporary]
        );
    }
}

mod fixture_order {
    use super::*;

    #[test]
    fn lists_the_definitions_of_one_name_in_source_order() {
        let parsed = parse_at(
            CONFTEST,
            &with_header(
                "@pytest.fixture\ndef linked(tmp_path):\n    return tmp_path\nclass TestA:\n    @pytest.fixture\n    def linked(self):\n        return ROOT\n",
            ),
        );
        assert_eq!(
            fixture_values(&parsed, "linked"),
            vec![
                PythonFixtureValue::Parameter("tmp_path".to_string()),
                PythonFixtureValue::Other,
            ]
        );
    }
}

mod a_fixture_chain {
    use super::*;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    const TIME_LIMIT: Duration = Duration::from_secs(5);

    fn chain_source(length: usize) -> String {
        let mut source = String::from(
            "import sys\nimport pytest\n@pytest.fixture\ndef f0(tmp_path):\n    return tmp_path\n",
        );
        for index in 1..=length {
            source.push_str(&format!(
                "@pytest.fixture\ndef f{index}(f{previous}, monkeypatch):\n    p = f{previous} / 'x'\n    sys.path.insert(0, str(p))\n    return p\n",
                previous = index - 1
            ));
        }
        source
    }

    #[test]
    fn parses_in_linear_time() {
        let source = chain_source(1000);
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let _ = sender.send(parse_at(CONFTEST, &source).sites().len());
        });
        let sites = receiver
            .recv_timeout(TIME_LIMIT)
            .expect("a chain of 1000 fixtures parses within the limit");
        assert_eq!(sites, 1000);
    }
}
