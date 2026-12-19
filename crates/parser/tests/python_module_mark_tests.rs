//! Markers for the modules that a call runs as a program and the plugins that pytest loads for the session.

mod python_support;

use python_support::{parse, parse_at};
use soll_parser::python::{PythonSiteClass, PythonSiteKind};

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
    fn dash_m_after_any_program_is_a_main_module() {
        let cases = [
            "subprocess.run([\"coverage\", \"run\", \"-m\", \"pkg.cli\"])",
            "subprocess.run([\"uv\", \"run\", \"-m\", \"pkg.cli\", \"--x\"])",
            "subprocess.run([\"coverage\", \"run\", \"--source=pkg\", \"-m\", \"pkg.cli\"])",
            "os.system(\"coverage run -m pkg.cli\")",
        ];
        for call in cases {
            assert_eq!(
                parse(&format!("{call}\n")).main_modules(),
                vec![marks("pkg.cli", call)],
                "{call}"
            );
        }
    }

    #[test]
    fn dash_m_after_a_program_has_a_record_like_python_dash_m() {
        let parsed = parse("subprocess.run([\"coverage\", \"run\", \"-m\", \"pkg.cli\"])\n");
        let records: Vec<_> = parsed
            .imports()
            .into_iter()
            .filter(|record| record.is_dynamic)
            .map(|record| (record.specifier, record.span_text))
            .collect();
        assert_eq!(records.len(), 1);
        assert_eq!(parsed.main_modules(), records);
    }

    #[test]
    fn dash_m_that_does_not_name_a_module_has_no_mark() {
        let cases = [
            "subprocess.run([\"git\", \"commit\", \"-m\", \"init\"])",
            "subprocess.run([\"/usr/bin/git\", \"commit\", \"-m\", \"init\"])",
            "subprocess.run([\"pytest\", \"-m\", \"slow\"])",
            "subprocess.run([\"uv\", \"run\", \"pytest\", \"-m\", \"slow\"])",
            "subprocess.run([\"poetry\", \"run\", \"git\", \"commit\", \"-m\", \"init\"])",
            "os.system(\"uv run pytest -m slow\")",
            "subprocess.run([\"coverage\", \"run\", \"-m\", \"two words\"])",
            "subprocess.run([\"coverage\", \"run\", \"-m\"])",
            "subprocess.run([\"ls\", \"-lm\", \"pkg\"])",
        ];
        for call in cases {
            let parsed = parse(&format!("{call}\n"));
            assert!(parsed.main_modules().is_empty(), "{call}");
            assert!(
                parsed.imports().iter().all(|record| !record.is_dynamic),
                "{call}"
            );
        }
    }

    #[test]
    fn dash_m_before_git_or_pytest_in_the_same_command_is_a_main_module() {
        let call = "subprocess.run([\"coverage\", \"run\", \"-m\", \"pkg.cli\", \"--\", \"pytest\", \"-m\", \"slow\"])";
        let modules: Vec<_> = parse(&format!("{call}\n"))
            .main_modules()
            .into_iter()
            .map(|(module, _)| module)
            .collect();
        assert_eq!(modules, vec!["pkg.cli"]);
    }

    #[test]
    fn computed_dash_m_after_a_program_is_not_a_site() {
        let source = "def f(mod):\n    subprocess.run([\"uv\", \"run\", \"-m\", mod])\n";
        assert!(parse(source).sites().is_empty());
    }

    #[test]
    fn script_path_and_computed_module_have_no_mark() {
        let source = "subprocess.run([sys.executable, \"tools/run.py\"])\ndef f(m):\n    subprocess.run([sys.executable, \"-m\", m])\n";
        assert!(parse(source).main_modules().is_empty());
    }
}

mod python_computed_main_modules {
    use super::*;

    fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
        Some(PythonSiteClass::Param {
            function: function.to_string(),
            parameter: parameter.to_string(),
            prefix: None,
        })
    }

    #[test]
    fn param_dash_m_site_is_marked_main() {
        let source = "def run_mod(m, *a):\n    subprocess.run([sys.executable, \"-m\", m, *a])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::ComputedMainModule]
        );
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedMainModule),
            param("run_mod", "m")
        );
    }

    #[test]
    fn computed_dash_m_forms_are_marked_main() {
        let cases = [
            "subprocess.run([sys.executable, \"-m\", m])",
            "subprocess.run([sys.executable, \"-Bm\", m])",
            "os.system(f\"python -m {m}\")",
            "runpy.run_module(m)",
            "runpy.run_module()",
        ];
        for call in cases {
            let source = format!("def f(m):\n    {call}\n");
            assert_eq!(
                parse(&source).site_kinds(),
                vec![PythonSiteKind::ComputedMainModule],
                "{call}"
            );
        }
    }

    #[test]
    fn computed_import_calls_are_not_marked_main() {
        let source = "def f(m):\n    import_module(m)\n    __import__(m)\n";
        assert_eq!(
            parse(source).site_kinds(),
            vec![PythonSiteKind::ComputedImport; 2]
        );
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

    fn plugin_modules(source: &str) -> Vec<String> {
        parse(source)
            .session_plugins()
            .into_iter()
            .map(|(module, _)| module)
            .collect()
    }

    #[test]
    fn appended_item_is_a_session_plugin() {
        let source = "pytest_plugins = []\nif HAS_X:\n    pytest_plugins.append(\"x.plug\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.session_plugins(),
            vec![marks("x.plug", "pytest_plugins.append(\"x.plug\")")]
        );
        let records: Vec<_> = parsed
            .imports()
            .into_iter()
            .filter(|record| record.is_dynamic)
            .map(|record| (record.specifier, record.span_text))
            .collect();
        assert_eq!(parsed.session_plugins(), records);
    }

    #[test]
    fn extended_and_inserted_items_are_session_plugins() {
        assert_eq!(
            plugin_modules("pytest_plugins = []\npytest_plugins.extend([\"a.b\", \"c.d\"])\n"),
            vec!["a.b", "c.d"]
        );
        assert_eq!(
            plugin_modules("pytest_plugins = []\npytest_plugins.insert(0, \"a.b\")\n"),
            vec!["a.b"]
        );
        assert_eq!(
            plugin_modules(
                "pytest_plugins = []\nNAMES = (\"a.b\",)\npytest_plugins.extend(NAMES)\n"
            ),
            vec!["a.b"]
        );
    }

    #[test]
    fn appended_item_with_a_comma_is_one_module_name() {
        assert_eq!(
            plugin_modules("pytest_plugins = []\npytest_plugins.append(\"a.b,c.d\")\n"),
            vec!["a.b,c.d"]
        );
    }

    #[test]
    fn computed_appended_item_is_a_site_and_has_no_mark() {
        let source = "pytest_plugins = []\npytest_plugins.append(name)\n";
        let parsed = parse(source);
        assert!(parsed.session_plugins().is_empty());
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn computed_extended_iterable_is_a_site() {
        let source = "pytest_plugins = []\npytest_plugins.extend(load_names())\n";
        assert_eq!(
            parse(source).site_kinds(),
            vec![PythonSiteKind::ComputedImport]
        );
    }

    #[test]
    fn mutation_outside_the_module_level_or_of_another_list_is_not_a_session_plugin() {
        let sources = [
            "def f():\n    pytest_plugins.append(\"a.b\")\n",
            "class C:\n    pytest_plugins.append(\"a.b\")\n",
            "plugins = []\nplugins.append(\"a.b\")\n",
            "pytest_plugins = []\npytest_plugins.append\n",
            "pytest_plugins = []\npytest_plugins.pop()\n",
        ];
        for source in sources {
            let parsed = parse(source);
            assert!(parsed.session_plugins().is_empty(), "{source}");
            assert!(parsed.sites().is_empty(), "{source}");
        }
    }

    #[test]
    fn other_dynamic_imports_have_no_session_mark() {
        let source = "import_module(\"a.b\")\nrunpy.run_module(\"c\")\n";
        assert!(parse(source).session_plugins().is_empty());
    }
}
