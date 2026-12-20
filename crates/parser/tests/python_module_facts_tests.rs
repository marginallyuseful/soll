//! Parser contract, pytest hooks, script marker and syntax errors for Python files.

mod python_support;

use python_support::{parse, parse_at, ImportView};
use soll_core::category::Language;
use soll_core::ErrorCode;
use soll_parser::traits::LanguageParser;
use soll_parser::PythonParser;

mod python_parser_contract {
    use super::*;

    #[test]
    fn handles_only_the_python_language() {
        assert_eq!(PythonParser.languages(), &[Language::Python]);
    }

    #[test]
    fn is_debug_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + std::fmt::Debug>() {}
        assert_send_sync::<PythonParser>();
    }

    #[test]
    fn empty_file_has_no_records_annotations_or_diagnostics() {
        let parsed = parse("");
        assert!(parsed.file.imports.is_empty());
        assert!(parsed.file.exports.is_empty());
        assert!(parsed.file.annotations.is_empty());
        assert_eq!(parsed.error_count(), 0);
    }

    #[test]
    fn file_without_dependency_sites_has_no_python_annotations() {
        let parsed = parse("x = 1\n\ndef f():\n    return x\n");
        assert!(parsed.file.annotations.is_empty());
    }

    #[test]
    fn crlf_line_endings_give_the_same_imports() {
        let parsed = parse("import a\r\nfrom b import c\r\n");
        let specifiers: Vec<_> = parsed.imports().into_iter().map(|i| i.specifier).collect();
        assert_eq!(specifiers, vec!["a", "b"]);
    }

    #[test]
    fn long_concatenation_does_not_hide_the_following_import() {
        let terms = (0..6000)
            .map(|i| format!("\"t{i}\""))
            .collect::<Vec<_>>()
            .join(" + ");
        let parsed = parse(&format!("x = {terms}\nimport after\n"));
        assert_eq!(parsed.error_count(), 0);
        assert_eq!(parsed.imports().len(), 1);
    }

    #[test]
    fn call_at_the_bottom_of_a_long_concatenation_is_still_a_site() {
        let terms = (0..6000)
            .map(|i| format!("\"t{i}\""))
            .collect::<Vec<_>>()
            .join(" + ");
        let parsed = parse(&format!(
            "def f(name):\n    return import_module(name) + {terms}\n"
        ));
        assert_eq!(
            parsed.site_kinds(),
            vec![soll_parser::python::PythonSiteKind::ComputedImport]
        );
    }

    #[test]
    fn utf8_byte_order_mark_does_not_hide_imports() {
        let parsed = parse("\u{feff}import a\n");
        assert_eq!(parsed.imports().len(), 1);
        assert_eq!(parsed.error_count(), 0);
    }

    #[test]
    fn non_ascii_source_keeps_byte_spans_valid() {
        let source = "# caf\u{e9}\nimport a\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", "import a").namespace("a")]
        );
    }
}

mod python_pytest_hooks {
    use super::*;

    #[test]
    fn module_level_pytest_functions_are_hook_names() {
        let source = "def pytest_configure(config):\n    pass\n\ndef pytest_collection_modifyitems(items):\n    pass\n";
        let parsed = parse_at("conftest.py", source);
        assert_eq!(
            parsed.hooks(),
            Some(vec![
                "pytest_configure".to_string(),
                "pytest_collection_modifyitems".to_string()
            ])
        );
    }

    #[test]
    fn decorated_and_async_hooks_are_hook_names() {
        let source = "@pytest.hookimpl(tryfirst=True)\ndef pytest_sessionstart(session):\n    pass\n\nasync def pytest_runtest_call(item):\n    pass\n";
        let parsed = parse_at("conftest.py", source);
        assert_eq!(
            parsed.hooks(),
            Some(vec![
                "pytest_sessionstart".to_string(),
                "pytest_runtest_call".to_string()
            ])
        );
    }

    #[test]
    fn hooks_inside_a_module_level_conditional_are_hook_names() {
        let source = "if True:\n    def pytest_configure(config):\n        pass\n";
        let parsed = parse_at("conftest.py", source);
        assert_eq!(parsed.hooks(), Some(vec!["pytest_configure".to_string()]));
    }

    #[test]
    fn nested_and_method_pytest_functions_are_not_hook_names() {
        let source = "def outer():\n    def pytest_inner():\n        pass\n\nclass Plugin:\n    def pytest_method(self):\n        pass\n";
        let parsed = parse_at("conftest.py", source);
        assert_eq!(parsed.hooks(), None);
    }

    #[test]
    fn functions_without_the_prefix_and_variables_are_not_hook_names() {
        let source = "def helper():\n    pass\n\ndef test_pytest_thing():\n    pass\n\npytest_plugins = []\npytest_ini = 1\n";
        let parsed = parse_at("conftest.py", source);
        assert_eq!(parsed.hooks(), None);
    }
}

mod python_script_marker {
    use super::*;

    #[test]
    fn top_level_main_guard_sets_the_marker() {
        let parsed = parse("def main():\n    pass\n\nif __name__ == \"__main__\":\n    main()\n");
        assert_eq!(parsed.script_marker(), Some(true));
    }

    #[test]
    fn single_quotes_and_swapped_operands_set_the_marker() {
        assert_eq!(
            parse("if __name__ == '__main__':\n    pass\n").script_marker(),
            Some(true)
        );
        assert_eq!(
            parse("if \"__main__\" == __name__:\n    pass\n").script_marker(),
            Some(true)
        );
    }

    #[test]
    fn module_without_a_main_guard_has_no_marker() {
        let parsed = parse("def main():\n    pass\n");
        assert_eq!(parsed.script_marker(), None);
    }

    #[test]
    fn nested_main_guard_does_not_set_the_marker() {
        let parsed = parse("def f():\n    if __name__ == \"__main__\":\n        pass\n");
        assert_eq!(parsed.script_marker(), None);
    }

    #[test]
    fn other_name_comparison_does_not_set_the_marker() {
        let parsed =
            parse("if __name__ == \"other\":\n    pass\nif x == \"__main__\":\n    pass\n");
        assert_eq!(parsed.script_marker(), None);
    }
}

mod python_syntax_errors {
    use super::*;

    #[test]
    fn valid_file_has_no_parse_error() {
        assert_eq!(parse("import a\n").error_count(), 0);
    }

    #[test]
    fn imports_before_a_syntax_error_survive_and_a_diagnostic_has_the_location() {
        let source = "import a\nfrom b import c\n\ndef f(:\n    pass\n";
        let parsed = parse(source);
        let specifiers: Vec<_> = parsed.imports().into_iter().map(|i| i.specifier).collect();
        assert_eq!(specifiers, vec!["a", "b"]);
        let diagnostics = parsed.diagnostics.diagnostics();
        assert!(!diagnostics.is_empty());
        assert!(diagnostics.iter().all(|d| d.code == ErrorCode::ParseError));
        let location = diagnostics[0].location.expect("location");
        assert_eq!(location.line, 4);
        assert!(diagnostics[0].span.is_some());
    }

    #[test]
    fn imports_after_a_syntax_error_are_kept_when_the_parser_recovers() {
        let source = "x = (\n\nimport late\n";
        let parsed = parse(source);
        assert!(parsed.error_count() > 0);
        assert!(parsed.imports().iter().any(|i| i.specifier == "late"));
    }

    #[test]
    fn dynamic_records_and_annotations_before_a_syntax_error_survive() {
        let source = "import_module(\"a\")\nmock.patch(\"b.c\")\ndef f(:\n";
        let parsed = parse(source);
        assert_eq!(parsed.imports().len(), 1);
        assert_eq!(parsed.string_targets().len(), 1);
        assert!(parsed.error_count() > 0);
    }

    #[test]
    fn missing_closing_bracket_is_reported() {
        let parsed = parse("import a\nx = [1, 2\n");
        assert!(parsed.error_count() > 0);
        assert_eq!(parsed.imports().len(), 1);
    }
}
