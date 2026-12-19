//! String literals of Python files that name a module or a repository path.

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
    fn literals_of_a_non_default_test_file_name_are_recorded() {
        let source = r#"load_plugin("app.plugins.csv")"#;
        for path in [
            "app/tests.py",
            "app/check_a.py",
            "pkg/mod.py",
            "tests/helpers.py",
            "tests/test.py",
            "tests/contest.py",
        ] {
            let literals = literals_in(path, source);
            assert_eq!(
                literals
                    .iter()
                    .map(|(value, _)| value.as_str())
                    .collect::<Vec<_>>(),
                vec!["app.plugins.csv"],
                "{path}"
            );
        }
    }

    #[test]
    fn test_file_without_a_matching_literal_has_no_annotation() {
        let parsed = parse_at(TEST_FILE, r#"x = "hello world""#);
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
    fn single_segment_identifiers_are_recorded_without_an_import() {
        assert_eq!(
            values(r#"plugin_loader("myext"); x = ["pkg", "_p", "Plug9"]"#),
            vec!["myext", "pkg", "_p", "Plug9"]
        );
    }

    #[test]
    fn single_segment_is_recorded_with_or_without_an_import() {
        for import in ["import pkg", "from pkg import mod", "from . import mod", ""] {
            let source = format!("{import}\nx = \"pkg\"\ny = \"mod\"\n");
            assert_eq!(values(&source), vec!["pkg", "mod"], "{import}");
        }
    }

    #[test]
    fn empty_strings_and_text_with_whitespace_are_not_recorded() {
        let source = r#"x = ["", "hello world", "a b", "my file", "my file."]"#;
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
    fn strings_with_a_file_suffix_are_recorded() {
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
    fn strings_with_any_short_alphanumeric_suffix_are_recorded() {
        let source = r#"x = ["schema.xml", "page.html", "q.sql", "r.md", "t.j2", "m.pkl", "z.zip", "a.gz", "i.png", "my file.docx", "a-b.bin", "v1.2"]"#;
        assert_eq!(
            values(source),
            vec![
                "schema.xml",
                "page.html",
                "q.sql",
                "r.md",
                "t.j2",
                "m.pkl",
                "z.zip",
                "a.gz",
                "i.png",
                "my file.docx",
                "a-b.bin",
                "v1.2"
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
    fn any_relative_word_is_recorded() {
        let source =
            r#"x = ["a-b", "a.", "1a", "a-b.longer7", ".a.b-c", "a.b.c-d", "demo-project"]"#;
        assert_eq!(
            values(source),
            vec![
                "a-b",
                "a.",
                "1a",
                "a-b.longer7",
                ".a.b-c",
                "a.b.c-d",
                "demo-project"
            ]
        );
    }

    #[test]
    fn absolute_words_are_not_recorded() {
        assert!(values(r#"x = ["/etc/x", "~/x", "https://x.org/a"]"#).is_empty());
    }
}

mod python_test_literal_exclusions {
    use super::*;

    #[test]
    fn f_strings_with_a_placeholder_are_not_recorded() {
        let source = "x = f\"pkg.{name}\"\nz = rf\"a.b/{c}\"\nw = f\"a.{{b}}.json\"\n";
        assert!(values(source).is_empty());
    }

    #[test]
    fn f_strings_without_a_placeholder_are_recorded() {
        let source = "y = f\"data/a.json\"\nz = rf\"b/c\"\n";
        assert_eq!(values(source), vec!["data/a.json", "b/c"]);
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
        assert_eq!(
            values(source),
            vec!["module", "a.b", "c.d", "conf/a.yaml", "k", "e.f"]
        );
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
