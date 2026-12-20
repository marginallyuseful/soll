//! A definition name holds no path text, and the depth cuts of two read walks fail closed.

mod python_support;

use python_support::{parse_at, Parsed};
use soll_parser::python::PythonSiteKind;

const HEADER: &str = "import os, subprocess\nimport importlib.resources\nfrom unittest.mock import patch\nfrom pathlib import Path\nROOT = Path(__file__).parent.parent\nTARGET = ROOT / \"scripts\" / \"zqtool.py\"\n";

const SHORT_ALIAS_CHAIN: usize = 3;

fn parse_test(prefix: &str, body: &str) -> Parsed {
    parse_at(
        "tests/test_a.py",
        &format!("{HEADER}{prefix}def test_a(tmp_path):\n{body}"),
    )
}

fn alias_chain(first: &str, length: usize) -> String {
    let mut body = format!("    a0 = {first}\n");
    for index in 1..length {
        body.push_str(&format!("    a{index} = a{}\n", index - 1));
    }
    body
}

fn is_visible(parsed: &Parsed) -> bool {
    !parsed.path_refs().is_empty() || !parsed.sites().is_empty()
}

mod c1_a_definition_name_holds_no_path_text {
    use super::*;

    fn assert_no_site(prefix: &str, body: &str) {
        let parsed = parse_test(prefix, body);
        assert!(parsed.sites().is_empty(), "{body}: {:?}", parsed.sites());
    }

    fn assert_a_site(prefix: &str, body: &str) {
        let parsed = parse_test(prefix, body);
        assert!(!parsed.sites().is_empty(), "{body}: no site");
    }

    #[test]
    fn a_class_name_in_a_temporary_write_gives_no_site() {
        assert_no_site(
            "class V:\n    pass\n",
            "    register(tmp_path / \"x\", view=V)\n",
        );
    }

    #[test]
    fn a_class_view_call_in_a_temporary_write_gives_no_site() {
        assert_no_site(
            "class V:\n    pass\n",
            "    register(tmp_path / \"x\", view=V.as_view(\"v\"))\n",
        );
    }

    #[test]
    fn a_function_name_in_a_temporary_write_gives_no_site() {
        assert_no_site(
            "def view():\n    pass\n",
            "    register(tmp_path / \"x\", view=view)\n",
        );
    }

    #[test]
    fn an_augmented_path_text_in_a_temporary_write_gives_a_site() {
        assert_a_site(
            "",
            "    text = \"\"\n    text += f\"python3 {TARGET}\"\n    register(tmp_path / \"x\", text)\n",
        );
    }

    #[test]
    fn a_walrus_path_text_in_a_temporary_write_gives_a_site() {
        assert_a_site(
            "",
            "    if (text := f\"python3 {TARGET}\"):\n        register(tmp_path / \"x\", text)\n",
        );
    }

    #[test]
    fn a_starred_unpack_of_a_path_text_in_a_temporary_write_gives_a_site() {
        assert_a_site(
            "",
            "    text, *rest = f\"python3 {TARGET}\", 1, 2\n    register(tmp_path / \"x\", text)\n",
        );
    }
}

mod c2_the_depth_cut_of_the_resources_files_walk {
    use super::*;

    const LONG_ALIAS_CHAIN: usize = 30;

    fn parse_alias_chain_scan(length: usize) -> Parsed {
        let mut body = alias_chain("importlib.resources.files(\"pkg\")", length);
        body.push_str(&format!(
            "    for entry in a{}.iterdir():\n        entry.name\n",
            length - 1
        ));
        parse_test("", &body)
    }

    #[test]
    fn a_scan_through_3_aliases_of_resources_files_gives_a_module_scan_site() {
        let parsed = parse_alias_chain_scan(SHORT_ALIAS_CHAIN);
        assert!(
            parsed.site_kinds().contains(&PythonSiteKind::ModuleScan),
            "{:?}",
            parsed.sites()
        );
    }

    #[test]
    fn a_scan_through_30_aliases_of_resources_files_gives_a_module_scan_site() {
        let parsed = parse_alias_chain_scan(LONG_ALIAS_CHAIN);
        assert!(
            parsed.site_kinds().contains(&PythonSiteKind::ModuleScan),
            "{:?}",
            parsed.sites()
        );
    }
}

mod c2_the_depth_cut_of_the_string_shape_walk {
    use super::*;

    const LONG_ALIAS_CHAIN: usize = 70;

    fn parse_alias_chain_patch(length: usize) -> Parsed {
        let mut body = alias_chain("\"pkg.\" + os.environ[\"MODULE\"]", length);
        body.push_str(&format!(
            "    with patch.dict(a{}, {{}}):\n        pass\n",
            length - 1
        ));
        parse_test("", &body)
    }

    #[test]
    fn a_patch_dict_through_3_aliases_of_a_text_gives_a_computed_target_site() {
        let parsed = parse_alias_chain_patch(SHORT_ALIAS_CHAIN);
        assert!(
            parsed
                .site_kinds()
                .contains(&PythonSiteKind::ComputedTarget),
            "{:?}",
            parsed.sites()
        );
    }

    #[test]
    fn a_patch_dict_through_70_aliases_of_a_text_gives_a_record_or_a_site() {
        let parsed = parse_alias_chain_patch(LONG_ALIAS_CHAIN);
        assert!(
            is_visible(&parsed),
            "{:?} {:?}",
            parsed.path_refs(),
            parsed.sites()
        );
    }
}
