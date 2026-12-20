//! Cost of the object rule, hidden record writes, relative values, fixture arguments and working directory aliases.

mod python_support;

use std::time::{Duration, Instant};

use python_support::{parse_at, Parsed};
use soll_parser::python::{
    PythonFixtureValue, PythonSiteClass, PYTHON_AUTOUSE_OTHER, PYTHON_COMPUTED_FIXTURE_NAMES,
    PYTHON_FIXTURES,
};

const HEADER: &str = "import os, subprocess, sys\nfrom dataclasses import dataclass\nfrom pathlib import Path\nimport pytest\nimport helpers\nROOT = Path(__file__).parent\nHERE = os.path.dirname(__file__)\n";

const COST_LIMIT: Duration = Duration::from_secs(3);

fn parse_test(body: &str) -> Parsed {
    parse_at("tests/test_a.py", &format!("{HEADER}{body}"))
}

fn parse_conftest(body: &str) -> Parsed {
    parse_at("tests/conftest.py", &format!("{HEADER}{body}"))
}

fn has_unbounded_site(parsed: &Parsed) -> bool {
    parsed
        .sites()
        .iter()
        .any(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
}

fn has_record_or_site(parsed: &Parsed) -> bool {
    !parsed.sites().is_empty() || !parsed.path_refs().is_empty()
}

fn assert_parses_in_time(source: &str) {
    let started = Instant::now();
    parse_at("tests/test_a.py", source);
    let elapsed = started.elapsed();
    assert!(elapsed < COST_LIMIT, "{elapsed:?}");
}

mod the_cost_of_the_object_rule {
    use super::*;

    #[test]
    fn many_tests_that_read_a_module_object_parse_in_time() {
        let mut source = format!("{HEADER}cfg = helpers.Config()\n");
        for test in 0..300 {
            source.push_str(&format!("def test_{test}():\n"));
            for read in 0..10 {
                source.push_str(&format!("    open(cfg.base / \"f{read}.txt\")\n"));
            }
        }
        assert_parses_in_time(&source);
    }

    #[test]
    fn many_reads_of_one_record_parse_in_time() {
        let mut source = format!(
            "{HEADER}class Workspace:\n    def __init__(self, s):\n        self.s = s\ndef test_a(tmp_path):\n    ws = Workspace(tmp_path)\n"
        );
        for read in 0..3000 {
            source.push_str(&format!("    open(ws.s / \"f{read}.txt\")\n"));
        }
        assert_parses_in_time(&source);
    }

    #[test]
    fn many_records_from_a_helper_parse_in_time() {
        let mut source = format!(
            "{HEADER}class Workspace:\n    def __init__(self, s):\n        self.s = s\ndef make(root):\n    return Workspace(root)\ndef test_a(tmp_path):\n"
        );
        for record in 0..3000 {
            source.push_str(&format!(
                "    ws{record} = make(tmp_path)\n    open(ws{record}.s / \"f.txt\")\n"
            ));
        }
        assert_parses_in_time(&source);
    }
}

mod a_hidden_record_write {
    use super::*;

    const PLAIN: &str =
        "class Workspace:\n    def __init__(self, studio):\n        self.studio = studio\n";

    const RUN: &str = "    subprocess.run([sys.executable, ws.studio / \"scripts/x.py\"])\n";

    fn parse_write(class: &str, module: &str, write: &str) -> Parsed {
        parse_test(&format!(
            "{class}{module}def test_a(tmp_path):\n    ws = Workspace(tmp_path)\n{write}{RUN}"
        ))
    }

    fn assert_keeps_site(parsed: &Parsed) {
        assert!(has_record_or_site(parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn keeps_the_site_of_a_dict_update() {
        assert_keeps_site(&parse_write(
            PLAIN,
            "",
            "    ws.__dict__.update(studio=ROOT)\n",
        ));
    }

    #[test]
    fn keeps_the_site_of_a_dict_item_write() {
        assert_keeps_site(&parse_write(
            PLAIN,
            "",
            "    ws.__dict__[\"studio\"] = ROOT\n",
        ));
    }

    #[test]
    fn keeps_the_site_of_a_setattr_method_call() {
        assert_keeps_site(&parse_write(
            PLAIN,
            "",
            "    ws.__setattr__(\"studio\", ROOT)\n",
        ));
    }

    #[test]
    fn keeps_the_site_of_a_dict_in_a_list() {
        assert_keeps_site(&parse_write(
            PLAIN,
            "",
            "    items = [ws.__dict__]\n    items[0][\"studio\"] = ROOT\n",
        ));
    }

    #[test]
    fn keeps_the_site_of_a_second_init_call() {
        assert_keeps_site(&parse_write(PLAIN, "", "    ws.__init__(ROOT)\n"));
    }

    #[test]
    fn keeps_the_site_of_a_method_that_calls_setattr() {
        let class =
            format!("{PLAIN}    def relocate(self):\n        setattr(self, \"studio\", ROOT)\n");
        assert_keeps_site(&parse_write(&class, "", "    ws.relocate()\n"));
    }

    #[test]
    fn keeps_the_site_of_a_method_that_updates_the_dict() {
        let class =
            format!("{PLAIN}    def relocate(self):\n        self.__dict__.update(studio=ROOT)\n");
        assert_keeps_site(&parse_write(&class, "", "    ws.relocate()\n"));
    }

    #[test]
    fn keeps_the_site_of_a_frozen_dataclass_method() {
        let class = "@dataclass(frozen=True)\nclass Workspace:\n    studio: Path\n    def relocate(self):\n        object.__setattr__(self, \"studio\", ROOT)\n";
        assert_keeps_site(&parse_write(class, "", "    ws.relocate()\n"));
    }

    #[test]
    fn keeps_the_site_of_a_replaced_init() {
        assert_keeps_site(&parse_write(
            PLAIN,
            "Workspace.__init__ = lambda self, s: setattr(self, \"studio\", ROOT)\n",
            "",
        ));
    }

    #[test]
    fn drops_the_site_of_a_record_with_only_field_reads() {
        let parsed = parse_write(PLAIN, "", "");
        assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    }
}

mod a_relative_value {
    use super::*;

    #[test]
    fn relative_to_gives_a_record_or_a_site() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    subprocess.run([sys.executable, (tmp_path / \"scripts\" / \"x.py\").relative_to(tmp_path)])\n",
        );
        assert!(has_record_or_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn name_gives_a_record_or_a_site() {
        let parsed =
            parse_test("def test_a(tmp_path):\n    open((tmp_path / \"golden.txt\").name)\n");
        assert!(has_record_or_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn stem_gives_a_record_or_a_site() {
        let parsed = parse_test("def test_a(tmp_path):\n    open((tmp_path / \"golden\").stem)\n");
        assert!(has_record_or_site(&parsed), "{:?}", parsed.sites());
    }
}

mod a_fixture_argument {
    use super::*;

    fn values(parsed: &Parsed, name: &str) -> Vec<PythonFixtureValue> {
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

    #[test]
    fn a_repository_path_in_write_text_gives_an_unbounded_site_in_a_test() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    (tmp_path / \"run.py\").write_text(f\"exec(open({str(ROOT / 'scripts/x.py')!r}).read())\")\n    subprocess.run([sys.executable, tmp_path / \"run.py\"])\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn a_repository_path_in_write_text_gives_other() {
        let parsed = parse_conftest(
            "@pytest.fixture\ndef linked(tmp_path):\n    (tmp_path / \"run.py\").write_text(str(ROOT / \"scripts/x.py\"))\n    return tmp_path\n",
        );
        assert_eq!(values(&parsed, "linked"), vec![PythonFixtureValue::Other]);
    }

    #[test]
    fn a_local_class_method_with_an_allowed_name_gives_other() {
        let parsed = parse_conftest(
            "class Linker:\n    def mkdir(self, path):\n        path.symlink_to(helpers.PLUGINS)\n@pytest.fixture\ndef linked(tmp_path):\n    Linker().mkdir(tmp_path / \"p\")\n    return tmp_path\n",
        );
        assert_eq!(values(&parsed, "linked"), vec![PythonFixtureValue::Other]);
    }

    #[test]
    fn a_requested_fixture_that_is_other_gives_other() {
        let parsed = parse_conftest(
            "@pytest.fixture\ndef linker(tmp_path):\n    (tmp_path / \"p\").symlink_to(helpers.PLUGINS)\n@pytest.fixture\ndef linked(tmp_path, linker):\n    return tmp_path / \"p\"\n",
        );
        assert_eq!(values(&parsed, "linked"), vec![PythonFixtureValue::Other]);
    }

    #[test]
    fn a_requested_temporary_fixture_keeps_the_value() {
        let parsed = parse_conftest(
            "@pytest.fixture\ndef base(tmp_path):\n    return tmp_path / \"b\"\n@pytest.fixture\ndef linked(tmp_path, base, monkeypatch, request):\n    (tmp_path / \"a\").mkdir()\n    return tmp_path / \"p\"\n",
        );
        assert_eq!(
            values(&parsed, "linked"),
            vec![PythonFixtureValue::Temporary]
        );
    }

    #[test]
    fn an_autouse_fixture_that_is_other_sets_the_annotation() {
        let parsed = parse_conftest(
            "@pytest.fixture(autouse=True)\ndef linked(tmp_path):\n    (tmp_path / \"p\").symlink_to(helpers.PLUGINS)\n",
        );
        assert_eq!(
            parsed.file.annotations.get(&PYTHON_AUTOUSE_OTHER),
            Some(true)
        );
    }

    #[test]
    fn a_temporary_autouse_fixture_keeps_the_annotation_unset() {
        let parsed = parse_conftest(
            "@pytest.fixture(autouse=True)\ndef linked(tmp_path):\n    return tmp_path\n",
        );
        assert_eq!(parsed.file.annotations.get(&PYTHON_AUTOUSE_OTHER), None);
    }
}

mod a_working_directory_alias {
    use super::*;

    fn computed_names(source: &str) -> bool {
        parse_at("tests/conftest.py", source)
            .file
            .annotations
            .get(&PYTHON_COMPUTED_FIXTURE_NAMES)
            .unwrap_or_default()
    }

    #[test]
    fn fchdir_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a():\n    fd = os.open(HERE, os.O_RDONLY)\n    os.fchdir(fd)\n    open(\"golden.txt\")\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn a_chdir_alias_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a(monkeypatch):\n    go = monkeypatch.chdir\n    go(HERE)\n    open(\"golden.txt\")\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn a_getattr_chdir_gives_an_unbounded_site() {
        let parsed = parse_test(
            "def test_a():\n    getattr(os, \"chdir\")(HERE)\n    open(\"golden.txt\")\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn a_setattr_on_the_module_object_sets_the_flag() {
        assert!(computed_names(
            "import sys, helpers\nsetattr(sys.modules[__name__], \"tmp_path\", helpers.fx)\n"
        ));
    }

    #[test]
    fn a_module_level_exec_sets_the_flag() {
        assert!(computed_names("import helpers\nexec(helpers.CODE)\n"));
    }
}

mod a_constant_text_write {
    use super::*;

    #[test]
    fn a_text_bound_to_a_name_keeps_the_test_without_a_site() {
        let parsed = parse_test(
            "def test_a(tmp_path):\n    src = '''\\\nrepos:\n-   repo: local\n'''\n    cfg = tmp_path.joinpath(\"cfg.yaml\")\n    cfg.write_text(src)\n",
        );
        assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    }
}
