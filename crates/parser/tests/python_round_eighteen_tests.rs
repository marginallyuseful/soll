//! A path text through a local name, and the text parts of a temporary path.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::PythonSiteClass;

const HEADER: &str = "import codecs, functools, io, json, os, shutil, subprocess, sys, tempfile\nfrom pathlib import Path\nimport helpers\nROOT = Path(__file__).parent.parent\n";

const TARGET: &str = "    target = ROOT / (\"scr\" + \"ipts\") / (\"zqt\" + \"ool\" + \".py\")\n    script = tmp_path / \"run.sh\"\n";

const BOUND_TEXT: &str = "    text = f\"python3 {target}\\n\"\n";

const RUN: &str = "    subprocess.run([\"sh\", str(script)], check=True)\n";

const PUT: &str = "def put(path, text):\n    path.write_text(text)\n";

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

fn assert_bound_text_unbounded_with(before: &str, write: &str) {
    assert_unbounded_with(before, &format!("{BOUND_TEXT}{write}"));
}

fn assert_bound_text_unbounded(write: &str) {
    assert_bound_text_unbounded_with("", write);
}

fn assert_no_site(body: &str) {
    let parsed = parse_module("", body);
    assert!(parsed.sites().is_empty(), "{body}: {:?}", parsed.sites());
}

mod b1_a_text_bound_to_a_local_name {
    use super::*;

    #[test]
    fn write_text_gives_an_unbounded_site() {
        assert_bound_text_unbounded("    script.write_text(text)\n");
    }

    #[test]
    fn open_write_gives_an_unbounded_site() {
        assert_bound_text_unbounded("    open(script, \"w\").write(text)\n");
    }

    #[test]
    fn an_alias_of_write_text_gives_an_unbounded_site() {
        assert_bound_text_unbounded("    write = script.write_text\n    write(text)\n");
    }

    #[test]
    fn print_to_a_file_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    with open(script, \"w\") as f:\n        print(text, file=f)\n",
        );
    }

    #[test]
    fn a_partial_of_write_text_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    write = functools.partial(script.write_text, encoding=\"utf-8\")\n    write(text)\n",
        );
    }

    #[test]
    fn writelines_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    with open(script, \"w\") as f:\n        f.writelines([text])\n",
        );
    }

    #[test]
    fn os_write_to_a_descriptor_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    fd = os.open(script, os.O_WRONLY | os.O_CREAT)\n    os.write(fd, text.encode())\n    os.close(fd)\n",
        );
    }

    #[test]
    fn getattr_of_write_text_gives_an_unbounded_site() {
        assert_bound_text_unbounded("    getattr(script, \"write_text\")(text)\n");
    }

    #[test]
    fn a_helper_in_the_same_file_gives_an_unbounded_site() {
        assert_bound_text_unbounded_with(PUT, "    put(script, text)\n");
    }

    #[test]
    fn a_helper_from_another_module_gives_an_unbounded_site() {
        assert_bound_text_unbounded("    helpers.put(script, text)\n");
    }

    #[test]
    fn an_unbound_write_text_gives_an_unbounded_site() {
        assert_bound_text_unbounded("    Path.write_text(script, text)\n");
    }

    #[test]
    fn fdopen_of_mkstemp_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    fd, name = tempfile.mkstemp()\n    os.fdopen(fd, \"w\").write(text)\n",
        );
    }

    #[test]
    fn an_input_text_gives_an_unbounded_site() {
        assert_bound_text_unbounded("    subprocess.run([\"sh\"], input=text, text=True)\n");
    }

    #[test]
    fn an_env_value_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    subprocess.run([\"sh\", \"-c\", \"$CMD\"], env={\"CMD\": text})\n",
        );
    }

    #[test]
    fn a_communicate_text_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    process = subprocess.Popen([\"sh\"], stdin=subprocess.PIPE, text=True)\n    process.communicate(text)\n",
        );
    }

    #[test]
    fn a_stdin_write_gives_an_unbounded_site() {
        assert_bound_text_unbounded(
            "    process = subprocess.Popen([\"sh\"], stdin=subprocess.PIPE, text=True)\n    process.stdin.write(text)\n",
        );
    }

    #[test]
    fn a_concatenated_text_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    text = \"python3 \" f\"{target}\\n\"\n    script.write_text(text)\n",
        );
    }

    #[test]
    fn a_bound_literal_gives_no_site() {
        assert_no_site("    text = \"echo hi\\n\"\n    script.write_text(text)\n");
    }

    #[test]
    fn a_bound_json_dump_of_literals_gives_no_site() {
        assert_no_site("    text = json.dumps({\"a\": [1, 2]})\n    script.write_text(text)\n");
    }

    #[test]
    fn a_bound_text_with_only_a_temporary_path_gives_no_site() {
        assert_no_site(
            "    text = f\"cat {tmp_path / 'x.txt'}\\n\"\n    script.write_text(text)\n",
        );
    }
}

mod b2_a_text_part_of_a_temporary_path {
    use super::*;

    #[test]
    fn f1_name_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    name = (tmp_path / (\"scr\" + \"ipts\")).name\n    script.write_text(f\"python3 {name}/zqtool.py\\n\")\n",
        );
    }

    #[test]
    fn f1_stem_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    stem = (tmp_path / (\"zqt\" + \"ool.py\")).stem\n    script.write_text(f\"python3 scripts/{stem}.py\\n\")\n",
        );
    }

    #[test]
    fn a_suffix_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    suffix = (tmp_path / \"zqtool.py\").suffix\n    script.write_text(f\"python3 scripts/zqtool{suffix}\\n\")\n",
        );
    }

    #[test]
    fn the_name_of_a_parent_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    name = (tmp_path / \"scripts\" / \"x\").parent.name\n    script.write_text(f\"python3 {name}/zqtool.py\\n\")\n",
        );
    }

    #[test]
    fn a_basename_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    name = os.path.basename(tmp_path / \"scripts\")\n    script.write_text(f\"python3 {name}/zqtool.py\\n\")\n",
        );
    }

    #[test]
    fn a_splitext_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    stem = os.path.splitext(tmp_path / \"zqtool.py\")[0]\n    script.write_text(f\"python3 scripts/{os.path.basename(stem)}.py\\n\")\n",
        );
    }

    #[test]
    fn fs_tmpname_gives_an_unbounded_site() {
        assert_unbounded_with(
            "",
            "    name = (tmp_path / \"x\").name\n    script.write_text(f\"echo {name}\\n\")\n",
        );
    }

    #[test]
    fn fs_tmp_gives_no_site() {
        assert_no_site("    script.write_text(f\"cat {tmp_path / 'x.txt'}\\n\")\n");
    }

    #[test]
    fn fs_jsonload_gives_no_site() {
        assert_no_site(
            "    value = json.load(open(tmp_path / \"c.json\"))[\"k\"]\n    script.write_text(value)\n",
        );
    }

    #[test]
    fn fs_lit_gives_no_site() {
        assert_no_site("    script.write_text(\"echo hi\\n\")\n");
    }

    #[test]
    fn fs_json_gives_no_site() {
        assert_no_site("    script.write_text(json.dumps({\"a\": 1}))\n");
    }

    #[test]
    fn fs_data_gives_no_site() {
        assert_no_site("    data = {\"k\": \"v\"}\n    script.write_text(json.dumps(data))\n");
    }

    #[test]
    fn fs_nodename_gives_no_site() {
        assert_no_site("    script.write_text(f\"echo {os.uname().nodename}\\n\")\n");
    }
}
