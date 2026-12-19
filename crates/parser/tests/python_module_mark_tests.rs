//! Markers for the modules that a call runs as a program and the plugins that pytest loads for the session.

mod python_support;

use python_support::{parse, parse_at};

fn marks(module: &str, span_text: &str) -> (String, String) {
    (module.to_string(), span_text.to_string())
}

mod python_main_modules {
    use super::*;

    #[test]
    fn subprocess_dash_m_is_a_main_module() {
        let source = "subprocess.run([sys.executable, \"-m\", \"a.b\"])\n";
        assert_eq!(
            parse(source).main_modules(),
            vec![marks(
                "a.b",
                "subprocess.run([sys.executable, \"-m\", \"a.b\"])"
            )]
        );
    }

    #[test]
    fn shell_string_dash_m_is_a_main_module() {
        let source = "os.system(\"python -m a.b\")\n";
        assert_eq!(
            parse(source).main_modules(),
            vec![marks("a.b", "os.system(\"python -m a.b\")")]
        );
    }

    #[test]
    fn combined_and_attached_dash_m_forms_are_main_modules() {
        let combined = "subprocess.run([sys.executable, \"-Bm\", \"a.b\"])\n";
        let attached = "subprocess.run([sys.executable, \"-ma.c\"])\n";
        assert_eq!(parse(combined).main_modules()[0].0, "a.b");
        assert_eq!(parse(attached).main_modules()[0].0, "a.c");
    }

    #[test]
    fn each_dash_m_of_a_shell_string_is_a_main_module() {
        let source = "os.system(\"python -m a; python -m b\")\n";
        let modules: Vec<_> = parse(source)
            .main_modules()
            .into_iter()
            .map(|(module, _)| module)
            .collect();
        assert_eq!(modules, vec!["a", "b"]);
    }

    #[test]
    fn run_module_is_a_main_module() {
        let source = "import runpy\nrunpy.run_module(\"a.b\", run_name=\"__main__\")\n";
        assert_eq!(
            parse(source).main_modules(),
            vec![marks(
                "a.b",
                "runpy.run_module(\"a.b\", run_name=\"__main__\")"
            )]
        );
    }

    #[test]
    fn mark_and_record_have_the_same_specifier_and_span() {
        let parsed = parse("import runpy\nrunpy.run_module(\"a.b\")\n");
        let record = parsed.imports().into_iter().find(|i| i.is_dynamic).unwrap();
        assert_eq!(
            parsed.main_modules(),
            vec![marks(&record.specifier, &record.span_text)]
        );
    }

    #[test]
    fn import_calls_that_do_not_run_the_main_module_have_no_mark() {
        let source = "import_module(\"a\")\n__import__(\"b\")\npytest.importorskip(\"c\")\nimportlib.util.find_spec(\"d\")\n";
        let parsed = parse(source);
        assert_eq!(parsed.imports().iter().filter(|i| i.is_dynamic).count(), 4);
        assert!(parsed.main_modules().is_empty());
        assert!(parsed.session_plugins().is_empty());
    }

    #[test]
    fn script_path_and_computed_module_have_no_mark() {
        let source = "subprocess.run([sys.executable, \"tools/run.py\"])\ndef f(m):\n    subprocess.run([sys.executable, \"-m\", m])\n";
        assert!(parse(source).main_modules().is_empty());
    }
}

mod python_session_plugins {
    use super::*;

    #[test]
    fn string_assignment_is_a_session_plugin() {
        let source = "pytest_plugins = \"a.b\"\n";
        assert_eq!(
            parse(source).session_plugins(),
            vec![marks("a.b", "pytest_plugins = \"a.b\"")]
        );
    }

    #[test]
    fn list_and_tuple_items_are_each_a_session_plugin() {
        let list = "pytest_plugins = [\"a.b\", \"c.d\"]\n";
        let tuple = "pytest_plugins = (\"a.b\", \"c.d\")\n";
        for source in [list, tuple] {
            let modules: Vec<_> = parse(source)
                .session_plugins()
                .into_iter()
                .map(|(module, _)| module)
                .collect();
            assert_eq!(modules, vec!["a.b", "c.d"], "{source}");
        }
    }

    #[test]
    fn comma_separated_string_is_one_session_plugin_per_module() {
        let modules: Vec<_> = parse("pytest_plugins = \"a.p1,b.p2\"\n")
            .session_plugins()
            .into_iter()
            .map(|(module, _)| module)
            .collect();
        assert_eq!(modules, vec!["a.p1", "b.p2"]);
    }

    #[test]
    fn any_python_file_declares_session_plugins() {
        let parsed = parse_at("tests/helpers/plug.py", "pytest_plugins = [\"a.b\"]\n");
        assert_eq!(parsed.session_plugins().len(), 1);
    }

    #[test]
    fn mark_and_record_have_the_same_specifier_and_span() {
        let parsed = parse("pytest_plugins = [\"a.b\", \"c.d\"]\n");
        let records: Vec<_> = parsed
            .imports()
            .into_iter()
            .filter(|record| record.is_dynamic)
            .map(|record| (record.specifier, record.span_text))
            .collect();
        assert_eq!(parsed.session_plugins(), records);
    }

    #[test]
    fn assignment_inside_a_function_is_not_a_session_plugin() {
        let source = "def f():\n    pytest_plugins = \"a.b\"\n";
        assert!(parse(source).session_plugins().is_empty());
    }

    #[test]
    fn computed_item_has_no_mark() {
        let source = "pytest_plugins = [\"a.b\", name]\n";
        let modules: Vec<_> = parse(source)
            .session_plugins()
            .into_iter()
            .map(|(module, _)| module)
            .collect();
        assert_eq!(modules, vec!["a.b"]);
    }

    #[test]
    fn other_dynamic_imports_have_no_session_mark() {
        let source = "import_module(\"a.b\")\nrunpy.run_module(\"c\")\n";
        assert!(parse(source).session_plugins().is_empty());
    }
}
