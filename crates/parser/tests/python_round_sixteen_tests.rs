//! Each write of a text into a temporary file, and literal concatenations in path parts.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::{PythonFixtureValue, PythonSiteClass, PYTHON_FIXTURES};

const HEADER: &str = "import functools, json, os, subprocess, sys\nfrom pathlib import Path\nimport pytest\nimport helpers\nROOT = Path(__file__).parent.parent\n";

const COMPUTED_TARGET: &str = "    target = ROOT / (\"scr\" + \"ipts\") / (\"zqt\" + \"ool\" + \".py\")\n    script = tmp_path / \"run.sh\"\n";

const UNKNOWN_TARGET: &str =
    "    target = ROOT / helpers.name()\n    script = tmp_path / \"run.sh\"\n";

const RUN: &str = "    subprocess.run([\"sh\", str(script)], check=True)\n";

fn parse_test(target: &str, write: &str) -> Parsed {
    parse_at(
        "tests/test_a.py",
        &format!("{HEADER}def test_a(tmp_path):\n{target}{write}{RUN}"),
    )
}

fn has_unbounded_site(parsed: &Parsed) -> bool {
    parsed
        .sites()
        .iter()
        .any(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
}

fn assert_unbounded(write: &str) {
    let parsed = parse_test(COMPUTED_TARGET, write);
    assert!(has_unbounded_site(&parsed), "{write}: {:?}", parsed.sites());
}

fn assert_no_site(write: &str) {
    let parsed = parse_test(COMPUTED_TARGET, write);
    assert!(parsed.sites().is_empty(), "{write}: {:?}", parsed.sites());
}

mod a_computed_repository_path_in_a_temporary_write {
    use super::*;

    #[test]
    fn open_write_gives_an_unbounded_site() {
        assert_unbounded("    open(script, \"w\").write(f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn an_alias_of_write_text_gives_an_unbounded_site() {
        assert_unbounded("    write = script.write_text\n    write(f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn print_to_a_file_gives_an_unbounded_site() {
        assert_unbounded(
            "    with open(script, \"w\") as f:\n        print(f\"python3 {target}\", file=f)\n",
        );
    }

    #[test]
    fn write_text_gives_an_unbounded_site() {
        assert_unbounded("    script.write_text(f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn writelines_gives_an_unbounded_site() {
        assert_unbounded(
            "    with open(script, \"w\") as f:\n        f.writelines([f\"python3 {target}\\n\"])\n",
        );
    }

    #[test]
    fn a_partial_of_write_text_gives_an_unbounded_site() {
        assert_unbounded(
            "    write = functools.partial(script.write_text, encoding=\"utf-8\")\n    write(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn a_with_open_as_target_in_append_mode_gives_an_unbounded_site() {
        assert_unbounded(
            "    with open(script, \"a\") as handle:\n        handle.write(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn an_assigned_open_file_gives_an_unbounded_site() {
        assert_unbounded(
            "    handle = open(script, \"w\")\n    handle.write(f\"python3 {target}\\n\")\n    handle.close()\n",
        );
    }

    #[test]
    fn a_target_from_a_join_with_an_unknown_operand_gives_an_unbounded_site() {
        let parsed = parse_test(
            UNKNOWN_TARGET,
            "    script.write_text(f\"python3 {target}\\n\")\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }

    #[test]
    fn an_unknown_target_in_open_write_gives_an_unbounded_site() {
        let parsed = parse_test(
            UNKNOWN_TARGET,
            "    open(script, \"w\").write(f\"python3 {target}\\n\")\n",
        );
        assert!(has_unbounded_site(&parsed), "{:?}", parsed.sites());
    }
}

mod a_harmless_temporary_write {
    use super::*;

    #[test]
    fn a_literal_text_gives_no_site() {
        assert_no_site("    script.write_text(\"echo hi\\n\")\n");
    }

    #[test]
    fn a_literal_text_in_open_write_gives_no_site() {
        assert_no_site("    with open(script, \"w\") as f:\n        f.write(\"echo hi\\n\")\n");
    }

    #[test]
    fn json_of_literals_gives_no_site() {
        assert_no_site("    script.write_text(json.dumps({\"a\": 1, \"b\": \"c\"}))\n");
    }

    #[test]
    fn a_text_with_only_a_temporary_path_gives_no_site() {
        assert_no_site("    script.write_text(f\"cat {tmp_path / 'x.txt'}\\n\")\n");
    }

    #[test]
    fn a_variable_with_a_literal_gives_no_site() {
        assert_no_site("    text = \"echo hi\\n\"\n    print(text, file=open(script, \"w\"))\n");
    }
}

mod a_fixture_with_a_temporary_write {
    use super::*;

    fn values(source: &str, name: &str) -> Vec<PythonFixtureValue> {
        parse_at("tests/conftest.py", &format!("{HEADER}{source}"))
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
    fn an_unknown_path_in_the_text_gives_other() {
        let values = values(
            "@pytest.fixture\ndef run(tmp_path):\n    target = ROOT / helpers.name()\n    (tmp_path / \"run.sh\").write_text(f\"python3 {target}\")\n    return tmp_path\n",
            "run",
        );
        assert_eq!(values, vec![PythonFixtureValue::Other]);
    }
}

mod a_literal_concatenation_in_path_parts {
    use super::*;

    #[test]
    fn a_direct_use_gives_the_record() {
        let parsed = parse_at(
            "tests/test_a.py",
            &format!("{HEADER}def test_a():\n    target = ROOT / (\"scr\" + \"ipts\") / (\"zqt\" + \"ool\" + \".py\")\n    subprocess.run([\"python3\", str(target)])\n"),
        );
        let paths: Vec<String> = parsed
            .path_refs()
            .into_iter()
            .map(|(_, _, path)| path)
            .collect();
        assert!(
            paths.iter().any(|path| path == "../scripts/zqtool.py"),
            "{paths:?} {:?}",
            parsed.sites()
        );
    }

    #[test]
    fn a_literal_f_string_part_gives_the_record() {
        let parsed = parse_at(
            "tests/test_a.py",
            &format!("{HEADER}def test_a():\n    open(ROOT / f\"scripts\" / \"zqtool.py\")\n"),
        );
        let paths: Vec<String> = parsed
            .path_refs()
            .into_iter()
            .map(|(_, _, path)| path)
            .collect();
        assert!(
            paths.iter().any(|path| path == "../scripts/zqtool.py"),
            "{paths:?}"
        );
    }
}
