//! A definition name holds no path text.

mod python_support;

use python_support::{parse_at, Parsed};

const HEADER: &str = "import os, subprocess\nimport importlib.resources\nfrom unittest.mock import patch\nfrom pathlib import Path\nROOT = Path(__file__).parent.parent\nTARGET = ROOT / \"scripts\" / \"zqtool.py\"\n";

fn parse_test(prefix: &str, body: &str) -> Parsed {
    parse_at(
        "tests/test_a.py",
        &format!("{HEADER}{prefix}def test_a(tmp_path):\n{body}"),
    )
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
