//! String literals of test files that name a module or a repository path.

mod python_support;

use python_support::parse_at;
use soll_parser::python::PYTHON_TEST_LITERALS;

const TEST_FILE: &str = "tests/test_a.py";

fn literals_in(path: &str, source: &str) -> Vec<(String, String)> {
    let parsed = parse_at(path, source);
    parsed
        .file
        .annotations
        .get(&PYTHON_TEST_LITERALS)
        .unwrap_or_default()
        .into_iter()
        .map(|literal| {
            let span_text = parsed.text(literal.start, literal.end).to_string();
            (literal.value, span_text)
        })
        .collect()
}

fn values(source: &str) -> Vec<String> {
    literals_in(TEST_FILE, source)
        .into_iter()
        .map(|(value, _)| value)
        .collect()
}

mod python_test_literal_files {
    use super::*;

    const SOURCE: &str = r#"load("pkg.mod")"#;

    #[test]
    fn test_prefix_file_records_literals() {
        assert_eq!(values(SOURCE), vec!["pkg.mod"]);
    }

    #[test]
    fn test_suffix_file_records_literals() {
        assert_eq!(literals_in("tests/a_test.py", SOURCE).len(), 1);
    }

    #[test]
    fn conftest_records_literals() {
        assert_eq!(literals_in("tests/conftest.py", SOURCE).len(), 1);
    }

    #[test]
    fn other_files_record_nothing() {
        for path in [
            "pkg/mod.py",
            "tests/helpers.py",
            "tests/test.py",
            "tests/contest.py",
        ] {
            let parsed = parse_at(path, SOURCE);
            assert_eq!(
                parsed.file.annotations.get(&PYTHON_TEST_LITERALS),
                None,
                "{path}"
            );
        }
    }

    #[test]
    fn test_file_without_a_matching_literal_has_no_annotation() {
        let parsed = parse_at(TEST_FILE, r#"x = "hello""#);
        assert_eq!(parsed.file.annotations.get(&PYTHON_TEST_LITERALS), None);
    }
}

mod python_test_literal_modules {
    use super::*;

    #[test]
    fn dotted_names_with_two_or_more_segments_are_recorded() {
        assert_eq!(
            values(r#"a = ["pkg.mod", "pkg.sub.mod", "_p.Q9"]"#),
            vec!["pkg.mod", "pkg.sub.mod", "_p.Q9"]
        );
    }

    #[test]
    fn single_segment_without_an_import_is_not_recorded() {
        assert!(values(r#"x = "pkg""#).is_empty());
    }

    #[test]
    fn single_segment_equal_to_an_imported_top_level_name_is_recorded() {
        let imports = [
            "import pkg",
            "import pkg.sub.mod",
            "import pkg.sub as s",
            "from pkg import mod",
            "from pkg.sub import mod",
        ];
        for import in imports {
            let source = format!("{import}\nx = \"pkg\"\n");
            assert_eq!(values(&source), vec!["pkg"], "{import}");
        }
    }

    #[test]
    fn name_bound_by_an_import_is_not_a_top_level_name() {
        let source = "from pkg import mod\nx = \"mod\"\n";
        assert!(values(source).is_empty());
    }

    #[test]
    fn relative_import_gives_no_top_level_name() {
        let source = "from . import mod\nfrom .sub import other\nx = \"mod\"\ny = \"sub\"\n";
        assert!(values(source).is_empty());
    }

    #[test]
    fn dynamic_import_gives_a_top_level_name() {
        let source = "import_module(\"pkg.mod\")\nx = \"pkg\"\n";
        assert_eq!(values(source), vec!["pkg.mod", "pkg"]);
    }

    #[test]
    fn strings_that_are_not_dotted_names_are_not_recorded() {
        let source = r#"x = ["", "a..b", ".a.b", "a.b.", "1a.b", "a.1", "1.5", "v1.2", "a-b.c", "a b.c", "hello world", "pkg"]"#;
        assert!(values(source).is_empty());
    }
}

mod python_test_literal_paths {
    use super::*;

    #[test]
    fn strings_with_a_slash_are_recorded() {
        assert_eq!(
            values(r#"x = ["data/a", "tests/data/", "./a/b", "../a"]"#),
            vec!["data/a", "tests/data/", "./a/b", "../a"]
        );
    }

    #[test]
    fn strings_with_a_known_suffix_are_recorded() {
        let source = r#"x = ["a.py", "a.json", "a.yaml", "a.yml", "a.toml", "a.txt", "a.csv", "a.cfg", "a.ini", "a-b c.json"]"#;
        assert_eq!(
            values(source),
            vec![
                "a.py",
                "a.json",
                "a.yaml",
                "a.yml",
                "a.toml",
                "a.txt",
                "a.csv",
                "a.cfg",
                "a.ini",
                "a-b c.json"
            ]
        );
    }

    #[test]
    fn suffix_match_ignores_the_case() {
        assert_eq!(values(r#"x = "DATA-1.JSON""#), vec!["DATA-1.JSON"]);
    }

    #[test]
    fn absolute_paths_and_urls_are_not_recorded() {
        let source =
            r#"x = ["/usr/bin/env", "/etc/a.json", "~/a.json", "https://a.b/c", "C:/a/b"]"#;
        assert!(values(source).is_empty());
    }

    #[test]
    fn name_without_a_slash_or_a_known_suffix_is_not_recorded() {
        assert!(values(r#"x = ["data", "a-b.bin", "my file"]"#).is_empty());
    }
}

mod python_test_literal_exclusions {
    use super::*;

    #[test]
    fn f_strings_are_not_recorded() {
        let source = "x = f\"pkg.{name}\"\ny = f\"data/a.json\"\nz = rf\"a.b/{c}\"\n";
        assert!(values(source).is_empty());
    }

    #[test]
    fn bytes_are_not_recorded() {
        assert!(values(r#"x = b"data/a.json""#).is_empty());
    }

    #[test]
    fn docstrings_are_not_recorded() {
        let source = "\"\"\"pkg.mod\"\"\"\n\nclass C:\n    \"\"\"pkg.cls\"\"\"\n\n    def f(self):\n        'pkg.method'\n        return \"pkg.body\"\n\nasync def g():\n    \"data/doc.json\"\n";
        assert_eq!(values(source), vec!["pkg.body"]);
    }

    #[test]
    fn string_statement_that_is_not_first_is_recorded() {
        let source = "def f():\n    x = 1\n    \"pkg.mod\"\n";
        assert_eq!(values(source), vec!["pkg.mod"]);
    }

    #[test]
    fn string_next_to_a_docstring_is_recorded() {
        let source = "\"\"\"doc\"\"\"\nx = \"pkg.mod\"\n";
        assert_eq!(values(source), vec!["pkg.mod"]);
    }
}

mod python_test_literal_spans {
    use super::*;

    #[test]
    fn span_covers_the_literal_with_its_quotes() {
        let source = "a = 'pkg.mod'\nb = \"\"\"data/a.json\"\"\"\n";
        assert_eq!(
            literals_in(TEST_FILE, source),
            vec![
                ("pkg.mod".to_string(), "'pkg.mod'".to_string()),
                (
                    "data/a.json".to_string(),
                    "\"\"\"data/a.json\"\"\"".to_string()
                ),
            ]
        );
    }

    #[test]
    fn each_occurrence_has_its_own_record() {
        let source = "a = \"pkg.mod\"\nb = \"pkg.mod\"\n";
        let literals = literals_in(TEST_FILE, source);
        assert_eq!(literals.len(), 2);
    }

    #[test]
    fn adjacent_literals_give_one_record_with_the_joined_value() {
        let source = "open(\"data/\" \"x.json\")\n";
        assert_eq!(
            literals_in(TEST_FILE, source),
            vec![(
                "data/x.json".to_string(),
                "\"data/\" \"x.json\"".to_string()
            )]
        );
    }

    #[test]
    fn literals_in_decorators_calls_and_dictionaries_are_recorded_in_source_order() {
        let source = r#"
@pytest.mark.parametrize("module", ["a.b", "c.d"])
def test_it(module):
    run(config="conf/a.yaml", extra={"k": "e.f"})
"#;
        assert_eq!(values(source), vec!["a.b", "c.d", "conf/a.yaml", "e.f"]);
    }

    #[test]
    fn literal_inside_an_f_string_expression_is_recorded() {
        let source = "x = f\"{lookup('pkg.mod')}\"\n";
        assert_eq!(values(source), vec!["pkg.mod"]);
    }

    #[test]
    fn raw_string_with_a_backslash_keeps_its_text() {
        let source = "x = r\"data\\a/b.json\"\n";
        assert_eq!(values(source), vec!["data\\a/b.json"]);
    }
}
