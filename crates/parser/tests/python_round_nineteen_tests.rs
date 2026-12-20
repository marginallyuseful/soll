//! A path text in a parameter default, and the depth cut of the path-text and temporary-target walks.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::PythonSiteClass;

const HEADER: &str = "import os, subprocess, tempfile\nfrom pathlib import Path\nROOT = Path(__file__).parent.parent\nTARGET = ROOT / \"scripts\" / \"zqtool.py\"\n";

const RUN: &str = "    subprocess.run([\"sh\", str(script)], check=True)\n";

fn parse_test(parameters: &str, body: &str) -> Parsed {
    parse_at(
        "tests/test_a.py",
        &format!("{HEADER}def test_a(tmp_path{parameters}):\n    script = tmp_path / \"run.sh\"\n{body}{RUN}"),
    )
}

fn unbounded_sites(parsed: &Parsed) -> usize {
    parsed
        .sites()
        .iter()
        .filter(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
        .count()
}

fn assert_unbounded(parameters: &str, body: &str) {
    let parsed = parse_test(parameters, body);
    assert!(unbounded_sites(&parsed) > 0, "{body}: {:?}", parsed.sites());
}

fn assert_no_site(parameters: &str, body: &str) {
    let parsed = parse_test(parameters, body);
    assert!(parsed.sites().is_empty(), "{body}: {:?}", parsed.sites());
}

fn text_chain(first: &str, length: usize) -> String {
    let mut lines = format!("    t0 = {first}\n");
    for index in 1..length {
        lines.push_str(&format!("    t{index} = f\"python3 {{t{}}}\"\n", index - 1));
    }
    lines
}

fn alias_chain(first: &str, length: usize) -> String {
    let mut lines = format!("    a0 = {first}\n");
    for index in 1..length {
        lines.push_str(&format!("    a{index} = a{}\n", index - 1));
    }
    lines
}

const LONG_ALIAS_CHAIN: usize = 30;

const PATH_TEXT: &str = "f\"python3 {TARGET}\\n\"";

mod b2_a_text_in_a_parameter_default {
    use super::*;

    #[test]
    fn a_default_with_a_path_text_gives_an_unbounded_site() {
        assert_unbounded(
            &format!(", text={PATH_TEXT}"),
            "    script.write_text(text)\n",
        );
    }

    #[test]
    fn a_default_with_a_literal_number_in_a_text_gives_no_site() {
        assert_no_site(", count=3", "    script.write_text(f\"echo {count}\\n\")\n");
    }
}

mod b3_the_depth_cut_of_the_path_text_walk {
    use super::*;

    fn assert_chain_from_a_path_is_unbounded(length: usize) {
        let chain = text_chain("ROOT / \"scripts\" / \"zqtool.py\"", length);
        assert_unbounded(
            "",
            &format!("{chain}    script.write_text(t{})\n", length - 1),
        );
    }

    #[test]
    fn a_chain_of_3_texts_gives_an_unbounded_site() {
        assert_chain_from_a_path_is_unbounded(3);
    }

    #[test]
    fn a_chain_of_8_texts_gives_an_unbounded_site() {
        assert_chain_from_a_path_is_unbounded(8);
    }

    #[test]
    fn a_chain_of_10_texts_gives_an_unbounded_site() {
        assert_chain_from_a_path_is_unbounded(10);
    }

    #[test]
    fn a_chain_of_12_texts_gives_an_unbounded_site() {
        assert_chain_from_a_path_is_unbounded(12);
    }

    #[test]
    fn a_chain_of_16_texts_gives_an_unbounded_site() {
        assert_chain_from_a_path_is_unbounded(16);
    }

    #[test]
    fn a_chain_of_16_literal_texts_gives_no_site() {
        let chain = text_chain("\"echo\"", 16);
        assert_no_site("", &format!("{chain}    script.write_text(t15)\n"));
    }
}

mod b3_the_depth_cut_of_the_temporary_target_walks {
    use super::*;

    #[test]
    fn a_long_alias_chain_of_a_temporary_handle_gives_an_unbounded_site() {
        let chain = alias_chain("os.fdopen(descriptor, \"w\")", LONG_ALIAS_CHAIN);
        assert_unbounded(
            "",
            &format!(
                "    descriptor, name = tempfile.mkstemp()\n{chain}    a{}.write({PATH_TEXT})\n",
                LONG_ALIAS_CHAIN - 1
            ),
        );
    }

    #[test]
    fn a_long_alias_chain_of_a_write_method_gives_an_unbounded_site() {
        let chain = alias_chain("script.write_text", LONG_ALIAS_CHAIN);
        assert_unbounded(
            "",
            &format!("{chain}    a{}({PATH_TEXT})\n", LONG_ALIAS_CHAIN - 1),
        );
    }

    #[test]
    fn a_short_alias_chain_of_a_write_method_with_a_literal_gives_no_site() {
        let chain = alias_chain("script.write_text", 3);
        assert_no_site("", &format!("{chain}    a2(\"echo hi\\n\")\n"));
    }
}
