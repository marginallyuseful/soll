//! A call with a temporary target and a path text, a text to a process, and texts with only temporary parts.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::PythonSiteClass;

const HEADER: &str = "import codecs, io, json, os, shutil, subprocess, sys, tempfile\nfrom pathlib import Path\nimport helpers\nROOT = Path(__file__).parent.parent\n";

const TARGET: &str = "    target = ROOT / (\"scr\" + \"ipts\") / (\"zqt\" + \"ool\" + \".py\")\n    script = tmp_path / \"run.sh\"\n";

const RUN: &str = "    subprocess.run([\"sh\", str(script)], check=True)\n";

fn parse_module(before: &str, body: &str) -> Parsed {
    parse_at(
        "tests/test_a.py",
        &format!("{HEADER}{before}def test_a(tmp_path):\n{TARGET}{body}{RUN}"),
    )
}

fn unbounded_sites(parsed: &Parsed) -> usize {
    parsed
        .sites()
        .iter()
        .filter(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
        .count()
}

fn assert_unbounded_with(before: &str, body: &str) {
    let parsed = parse_module(before, body);
    assert!(unbounded_sites(&parsed) > 0, "{body}: {:?}", parsed.sites());
}

fn assert_unbounded(body: &str) {
    assert_unbounded_with("", body);
}

fn assert_no_site_with(before: &str, body: &str) {
    let parsed = parse_module(before, body);
    assert!(parsed.sites().is_empty(), "{body}: {:?}", parsed.sites());
}

fn assert_no_site(body: &str) {
    assert_no_site_with("", body);
}

mod m1_an_open_function_with_a_module_name {
    use super::*;

    #[test]
    fn io_open_gives_an_unbounded_site() {
        assert_unbounded(
            "    with io.open(script, \"w\") as f:\n        f.write(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn codecs_open_gives_an_unbounded_site() {
        assert_unbounded(
            "    with codecs.open(script, \"w\", \"utf-8\") as f:\n        f.write(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn io_open_in_read_mode_gives_no_site() {
        assert_no_site(
            "    script.touch()\n    with io.open(script, \"r\") as f:\n        f.read()\n",
        );
    }
}

mod m2_a_call_with_a_temporary_target {
    use super::*;

    const PUT: &str = "def put(path, text):\n    path.write_text(text)\n";

    #[test]
    fn os_write_to_a_descriptor_gives_an_unbounded_site() {
        assert_unbounded(
            "    fd = os.open(script, os.O_WRONLY | os.O_CREAT)\n    os.write(fd, f\"python3 {target}\\n\".encode())\n    os.close(fd)\n",
        );
    }

    #[test]
    fn getattr_of_write_text_gives_an_unbounded_site() {
        assert_unbounded("    getattr(script, \"write_text\")(f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn a_helper_in_the_same_file_gives_an_unbounded_site() {
        assert_unbounded_with(PUT, "    put(script, f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn a_helper_from_another_module_gives_an_unbounded_site() {
        assert_unbounded("    helpers.put(script, f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn an_unbound_write_text_gives_an_unbounded_site() {
        assert_unbounded("    Path.write_text(script, f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn fdopen_of_mkstemp_gives_an_unbounded_site() {
        assert_unbounded(
            "    fd, name = tempfile.mkstemp()\n    os.fdopen(fd, \"w\").write(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn a_keyword_text_gives_an_unbounded_site() {
        assert_unbounded_with(PUT, "    put(path=script, text=f\"python3 {target}\\n\")\n");
    }

    #[test]
    fn a_temporary_path_from_a_tuple_gives_an_unbounded_site() {
        assert_unbounded(
            "    out, base = tmp_path / \"out.sh\", ROOT\n    out.write_text(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn os_write_of_a_literal_gives_no_site() {
        assert_no_site(
            "    fd = os.open(script, os.O_WRONLY | os.O_CREAT)\n    os.write(fd, b\"echo hi\\n\")\n    os.close(fd)\n",
        );
    }

    #[test]
    fn a_helper_with_a_literal_gives_no_site() {
        assert_no_site_with(PUT, "    put(script, \"echo hi\\n\")\n");
    }

    #[test]
    fn a_helper_with_only_a_temporary_path_gives_no_site() {
        assert_no_site_with(PUT, "    put(script, f\"cat {tmp_path / 'x.txt'}\\n\")\n");
    }

    #[test]
    fn a_repository_path_as_a_process_argument_keeps_its_result() {
        let parsed = parse_at(
            "tests/test_a.py",
            &format!("{HEADER}DATA = ROOT / \"data.txt\"\ndef test_a(tmp_path):\n    script = tmp_path / \"run.py\"\n    subprocess.run([sys.executable, str(script), str(DATA)])\n"),
        );
        assert_eq!(unbounded_sites(&parsed), 0, "{:?}", parsed.sites());
    }

    #[test]
    fn a_copy_of_a_repository_file_keeps_its_result() {
        let parsed = parse_at(
            "tests/test_a.py",
            &format!("{HEADER}REPO_FILE = ROOT / \"data.txt\"\ndef test_a(tmp_path):\n    shutil.copy(REPO_FILE, tmp_path)\n    shutil.copyfile(REPO_FILE, tmp_path / \"data.txt\")\n"),
        );
        assert_eq!(unbounded_sites(&parsed), 0, "{:?}", parsed.sites());
    }
}

mod m3_a_text_to_a_process {
    use super::*;

    #[test]
    fn an_input_text_gives_an_unbounded_site() {
        assert_unbounded(
            "    subprocess.run([\"sh\"], input=f\"python3 {target}\\n\", text=True)\n",
        );
    }

    #[test]
    fn an_env_value_gives_an_unbounded_site() {
        assert_unbounded(
            "    subprocess.run([\"sh\", \"-c\", \"$CMD\"], env={\"CMD\": f\"python3 {target}\"})\n",
        );
    }

    #[test]
    fn a_communicate_text_gives_an_unbounded_site() {
        assert_unbounded(
            "    process = subprocess.Popen([\"sh\"], stdin=subprocess.PIPE, text=True)\n    process.communicate(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn a_stdin_write_gives_an_unbounded_site() {
        assert_unbounded(
            "    process = subprocess.Popen([\"sh\"], stdin=subprocess.PIPE, text=True)\n    process.stdin.write(f\"python3 {target}\\n\")\n",
        );
    }

    #[test]
    fn a_literal_input_gives_no_site() {
        assert_no_site("    subprocess.run([\"sh\"], input=\"echo hi\\n\", text=True)\n");
    }

    #[test]
    fn a_temporary_env_value_gives_no_site() {
        assert_no_site(
            "    subprocess.run([\"sh\", str(script)], env={\"HOME\": str(tmp_path)})\n",
        );
    }
}

mod f1_a_text_with_only_temporary_parts {
    use super::*;

    #[test]
    fn the_name_of_a_temporary_path_gives_an_unbounded_site() {
        assert_unbounded(
            "    name = (tmp_path / \"x\").name\n    script.write_text(f\"echo {name}\\n\")\n",
        );
    }

    #[test]
    fn a_json_load_of_a_temporary_file_gives_no_site() {
        assert_no_site(
            "    value = json.load(open(tmp_path / \"c.json\"))[\"k\"]\n    script.write_text(value)\n",
        );
    }

    #[test]
    fn the_name_of_a_repository_path_gives_an_unbounded_site() {
        assert_unbounded(
            "    name = (ROOT / \"scripts\").name\n    script.write_text(f\"python3 {name}/zqtool.py\\n\")\n",
        );
    }
}
