//! A path text through an operator or a rebinding of a bound name, and the depth cut of the path-like walk.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::PythonSiteClass;

const HEADER: &str = "import os, subprocess\nfrom pathlib import Path\nROOT = Path(__file__).parent.parent\nTARGET = ROOT / \"scripts\" / \"zqtool.py\"\n";

const RUN: &str = "    subprocess.run([\"sh\", str(script)], check=True)\n";

const PATH_TEXT: &str = "f\"python3 {TARGET}\\n\"";

const LITERAL_TEXT: &str = "\"echo hi\\n\"";

fn parse_test(prefix: &str, body: &str) -> Parsed {
    parse_at(
        "tests/test_a.py",
        &format!("{HEADER}{prefix}def test_a(tmp_path):\n    script = tmp_path / \"run.sh\"\n{body}{RUN}"),
    )
}

fn unbounded_sites(parsed: &Parsed) -> usize {
    parsed
        .sites()
        .iter()
        .filter(|(_, class)| *class == Some(PythonSiteClass::Unbounded))
        .count()
}

fn assert_unbounded(prefix: &str, body: &str) {
    let parsed = parse_test(prefix, body);
    assert!(unbounded_sites(&parsed) > 0, "{body}: {:?}", parsed.sites());
}

fn assert_no_site(prefix: &str, body: &str) {
    let parsed = parse_test(prefix, body);
    assert!(parsed.sites().is_empty(), "{body}: {:?}", parsed.sites());
}

fn assert_bound_and_inline_are_unbounded(prefix: &str, expression: &str) {
    assert_unbounded(prefix, &format!("    script.write_text({expression})\n"));
    assert_unbounded(
        prefix,
        &format!("    text = {expression}\n    script.write_text(text)\n"),
    );
}

mod f2_a_path_text_through_an_operator {
    use super::*;

    #[test]
    fn a_path_text_through_or_gives_an_unbounded_site() {
        assert_bound_and_inline_are_unbounded("", &format!("os.environ.get(\"X\") or {PATH_TEXT}"));
    }

    #[test]
    fn a_path_text_through_and_gives_an_unbounded_site() {
        assert_bound_and_inline_are_unbounded(
            "",
            &format!("os.environ.get(\"X\") and {PATH_TEXT}"),
        );
    }

    #[test]
    fn a_path_text_in_a_conditional_expression_gives_an_unbounded_site() {
        assert_bound_and_inline_are_unbounded(
            "",
            &format!("{PATH_TEXT} if os.environ.get(\"X\") else {LITERAL_TEXT}"),
        );
    }

    #[test]
    fn a_path_text_in_parentheses_gives_an_unbounded_site() {
        assert_bound_and_inline_are_unbounded("", &format!("({PATH_TEXT})"));
    }

    #[test]
    fn a_path_in_a_not_operator_gives_an_unbounded_site() {
        assert_bound_and_inline_are_unbounded("", "f\"{not TARGET}\"");
        assert_unbounded(
            "",
            "    flag = not TARGET\n    script.write_text(f\"{flag}\")\n",
        );
    }

    #[test]
    fn an_awaited_path_text_gives_an_unbounded_site() {
        assert_bound_and_inline_are_unbounded(
            "async def render(path):\n    return f\"python3 {path}\\n\"\n",
            "await render(TARGET)",
        );
    }

    #[test]
    fn a_literal_text_through_or_gives_no_site() {
        assert_no_site(
            "",
            &format!(
                "    text = os.environ.get(\"X\") or {LITERAL_TEXT}\n    script.write_text(text)\n"
            ),
        );
    }
}

mod f3_a_rebinding_of_a_text_name {
    use super::*;

    #[test]
    fn an_augmented_assignment_of_a_path_text_gives_an_unbounded_site() {
        assert_unbounded(
            "",
            &format!("    text = \"\"\n    text += {PATH_TEXT}\n    script.write_text(text)\n"),
        );
    }

    #[test]
    fn a_walrus_of_a_path_text_gives_an_unbounded_site() {
        assert_unbounded(
            "",
            &format!("    if (text := {PATH_TEXT}):\n        script.write_text(text)\n"),
        );
    }

    #[test]
    fn an_unpacked_path_text_gives_an_unbounded_site() {
        assert_unbounded(
            "",
            &format!("    text, mode = {PATH_TEXT}, 1\n    script.write_text(text)\n"),
        );
    }

    #[test]
    fn an_augmented_assignment_of_another_name_gives_no_site() {
        assert_no_site(
            "",
            &format!("    count = 0\n    count += 1\n    text = {LITERAL_TEXT}\n    script.write_text(text)\n"),
        );
    }
}

mod f4_the_depth_cut_of_the_path_like_walk {
    use super::*;

    const LONG_ALIAS_CHAIN: usize = 30;

    fn parse_alias_chain_read(first: &str, length: usize) -> Parsed {
        let mut body = format!("    a0 = {first}\n");
        for index in 1..length {
            body.push_str(&format!("    a{index} = a{}\n", index - 1));
        }
        parse_at(
            "tests/test_a.py",
            &format!(
                "{HEADER}def test_a():\n{body}    with a{}.open() as handle:\n        handle.read()\n",
                length - 1
            ),
        )
    }

    fn is_visible(parsed: &Parsed) -> bool {
        !parsed.path_refs().is_empty() || !parsed.sites().is_empty()
    }

    #[test]
    fn a_read_through_3_aliases_of_a_path_gives_a_record() {
        let parsed = parse_alias_chain_read("ROOT / \"data\" / \"x.txt\"", 3);
        assert!(!parsed.path_refs().is_empty(), "{:?}", parsed.sites());
    }

    #[test]
    fn a_read_through_30_aliases_of_a_path_gives_a_record_or_a_site() {
        let parsed = parse_alias_chain_read("ROOT / \"data\" / \"x.txt\"", LONG_ALIAS_CHAIN);
        assert!(is_visible(&parsed), "{:?}", parsed.path_refs());
    }

    #[test]
    fn a_read_through_3_aliases_of_an_object_gives_no_record_and_no_site() {
        let parsed = parse_alias_chain_read("object()", 3);
        assert!(
            !is_visible(&parsed),
            "{:?} {:?}",
            parsed.path_refs(),
            parsed.sites()
        );
    }
}
