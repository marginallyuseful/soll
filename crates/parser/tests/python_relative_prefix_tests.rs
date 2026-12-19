//! A joined operand with a relative literal prefix stays below a temporary directory.

mod python_support;

use python_support::{parse_at, Parsed};

const HEADER: &str = "import os, tempfile\nfrom pathlib import Path\n";

fn parse_test(body: &str) -> Parsed {
    parse_at("tests/test_a.py", &format!("{HEADER}{body}"))
}

fn tmp_path_test(statement: &str) -> Parsed {
    parse_test(&format!(
        "def test_a(tmp_path, package, name, rest, ABS):\n    {statement}\n    open(target)\n"
    ))
}

fn tempdir_test(statement: &str) -> Parsed {
    parse_test(&format!(
        "def test_a(package, name, rest, ABS):\n    tempdir = tempfile.mkdtemp()\n    {statement}\n    open(target)\n"
    ))
}

fn assert_no_site(parsed: &Parsed) {
    assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    assert!(parsed.path_refs().is_empty(), "{:?}", parsed.path_refs());
}

fn assert_site(parsed: &Parsed) {
    assert!(!parsed.sites().is_empty(), "{:?}", parsed.path_refs());
}

mod a_relative_literal_prefix {
    use super::*;

    #[test]
    fn keeps_a_division_operand_below_the_temporary_directory() {
        assert_no_site(&tmp_path_test("target = tmp_path / f\"project-{package}\""));
    }

    #[test]
    fn keeps_a_division_operand_in_the_middle_of_a_chain() {
        assert_no_site(&tmp_path_test(
            "target = tmp_path / f\"project-{package}\" / \"src\"",
        ));
    }

    #[test]
    fn keeps_a_joinpath_operand_below_the_temporary_directory() {
        assert_no_site(&tmp_path_test(
            "target = tmp_path.joinpath(f\"project-{package}\")",
        ));
    }

    #[test]
    fn keeps_a_path_constructor_operand_below_the_temporary_directory() {
        assert_no_site(&tmp_path_test(
            "target = Path(tmp_path, f\"project-{package}\")",
        ));
    }

    #[test]
    fn keeps_an_operand_of_os_path_join_below_the_temporary_directory() {
        assert_no_site(&tempdir_test(
            "target = os.path.join(tempdir, \"out-\" + name)",
        ));
    }

    #[test]
    fn keeps_an_operand_that_a_variable_carries() {
        assert_no_site(&tmp_path_test(
            "folder = f\"project-{package}\"\n    target = tmp_path / folder",
        ));
    }

    #[test]
    fn keeps_an_operand_with_a_two_letter_prefix() {
        assert_no_site(&tmp_path_test("target = tmp_path / f\"ab{rest}\""));
    }

    #[test]
    fn keeps_an_operand_with_a_dot_prefix() {
        assert_no_site(&tmp_path_test("target = tmp_path / f\"./{rest}\""));
    }
}

mod an_operand_that_can_be_absolute {
    use super::*;

    #[test]
    fn gives_a_site_for_an_interpolated_absolute_path() {
        assert_site(&tmp_path_test("target = tmp_path / f\"{ABS}/x\""));
    }

    #[test]
    fn gives_a_site_for_a_single_letter_prefix() {
        assert_site(&tmp_path_test("target = tmp_path / f\"C{rest}\""));
    }

    #[test]
    fn gives_a_site_for_a_single_letter_prefix_of_a_concatenation() {
        assert_site(&tempdir_test(
            "target = os.path.join(tempdir, \"x\" + name)",
        ));
    }

    #[test]
    fn gives_a_site_for_a_drive_prefix() {
        assert_site(&tmp_path_test("target = tmp_path / f\"C:{rest}\""));
    }

    #[test]
    fn gives_a_site_for_a_drive_prefix_of_a_concatenation() {
        assert_site(&tmp_path_test("target = tmp_path / (\"C\" + \":\" + rest)"));
    }

    #[test]
    fn gives_a_site_for_a_slash_prefix_of_a_concatenation() {
        assert_site(&tmp_path_test("target = tmp_path / (\"/\" + name)"));
    }

    #[test]
    fn gives_a_site_for_a_backslash_prefix() {
        assert_site(&tmp_path_test("target = tmp_path / f\"\\\\{name}\""));
    }

    #[test]
    fn gives_a_site_for_an_operand_that_starts_with_a_computed_part() {
        assert_site(&tmp_path_test("target = tmp_path / (name + \"x\")"));
    }

    #[test]
    fn gives_a_site_for_an_interpolation_only_operand() {
        assert_site(&tempdir_test("target = os.path.join(tempdir, f\"{name}\")"));
    }

    #[test]
    fn gives_a_site_for_a_repository_base() {
        assert_site(&parse_test(
            "def test_a(package):\n    target = Path(__file__).parent / f\"project-{package}\"\n    open(target)\n",
        ));
    }
}
