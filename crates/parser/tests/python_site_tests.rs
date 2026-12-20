//! Unanalysable sites recorded by the Python parser.

mod python_support;

use python_support::parse;
use soll_parser::python::{
    PythonBound, PythonPathAnchor, PythonPathBase, PythonPathKind, PythonSiteClass, PythonSiteKind,
};

fn bounded_prefix(prefix: &str) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Bounded(PythonBound::Prefix(
        prefix.to_string(),
    )))
}

fn bounded_anchor(anchor: &str) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Bounded(PythonBound::Anchor(
        anchor.to_string(),
    )))
}

fn bounded_table(strings: &[&str]) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Bounded(PythonBound::Table(
        strings.iter().map(|s| s.to_string()).collect(),
    )))
}

fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Param {
        function: function.to_string(),
        parameter: parameter.to_string(),
        prefix: None,
    })
}

fn param_under(
    function: &str,
    parameter: &str,
    anchor: PythonPathAnchor,
    path: &str,
) -> Option<PythonSiteClass> {
    Some(PythonSiteClass::Param {
        function: function.to_string(),
        parameter: parameter.to_string(),
        prefix: Some(PythonPathBase {
            anchor,
            path: path.to_string(),
        }),
    })
}

mod python_computed_imports {
    use super::*;

    #[test]
    fn literal_import_module_is_a_record_and_not_a_site() {
        let parsed = parse("import_module(\"a.b\")\n");
        assert_eq!(parsed.imports().len(), 1);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn f_string_with_literal_prefix_is_bounded_by_the_prefix() {
        let parsed =
            parse("def load(name):\n    return import_module(f\"poetry.commands.{name}\")\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_prefix("poetry.commands.")
        );
        assert!(parsed.imports().is_empty());
    }

    #[test]
    fn concatenation_with_literal_prefix_is_bounded_by_the_prefix() {
        let parsed =
            parse("def load(name):\n    return import_module(\"poetry.commands.\" + name)\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_prefix("poetry.commands.")
        );
    }

    #[test]
    fn f_string_without_literal_prefix_over_a_parameter_is_param() {
        let parsed = parse("def load(name):\n    return import_module(f\"{name}.plugin\")\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            param("load", "name")
        );
    }

    #[test]
    fn dunder_import_and_importorskip_use_the_same_classes() {
        let source = "def f(name):\n    __import__(\"a.\" + name)\n    pytest.importorskip(name)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.sites(),
            vec![
                (PythonSiteKind::ComputedImport, bounded_prefix("a.")),
                (PythonSiteKind::ComputedImport, param("f", "name")),
            ]
        );
    }

    #[test]
    fn relative_computed_name_with_dunder_package_is_bounded_by_the_anchor() {
        let parsed =
            parse("def f(name):\n    return import_module(\".\" + name, package=__package__)\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_anchor("__package__")
        );
    }

    #[test]
    fn relative_computed_name_with_literal_package_is_bounded_by_the_anchor() {
        let parsed = parse("def f(name):\n    return import_module(f\".{name}\", \"a.b\")\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_anchor("a.b")
        );
    }

    #[test]
    fn leading_dots_of_a_computed_name_move_the_anchor_to_the_parent_package() {
        let parsed = parse("def f(name):\n    return import_module(f\"..{name}\", \"a.b\")\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_anchor("a")
        );
    }

    #[test]
    fn three_leading_dots_move_the_anchor_two_packages_up() {
        let source = "def f(name):\n    return import_module(\"...\" + name, package=\"a.b.c\")\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            bounded_anchor("a")
        );
    }

    #[test]
    fn leading_dots_beyond_the_top_package_are_unbounded() {
        let parsed = parse("def f(name):\n    return import_module(f\"...{name}\", \"a.b\")\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn two_leading_dots_over_dunder_package_are_unbounded() {
        let source = "def f(name):\n    return import_module(f\"..{name}\", package=__package__)\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn relative_computed_name_with_computed_package_is_param() {
        let parsed =
            parse("def f(name, pkg):\n    return import_module(\".\" + name, package=pkg)\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            param("f", "name")
        );
    }

    #[test]
    fn name_from_a_module_level_dict_is_bounded_by_the_table() {
        let source = "_LAZY = {\"a\": \"pkg.a\", \"b\": \"pkg.b\"}\n\ndef __getattr__(attr):\n    return import_module(_LAZY[attr])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_table(&["a", "pkg.a", "b", "pkg.b"])
        );
    }

    #[test]
    fn name_from_a_module_level_list_loop_is_bounded_by_the_table() {
        let source = "MODS = [\"x.a\", \"x.b\"]\n\ndef load_all():\n    for name in MODS:\n        import_module(name)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_table(&["x.a", "x.b"])
        );
    }

    #[test]
    fn name_from_a_dict_get_is_bounded_by_the_table() {
        let source = "T = {\"k\": \"x.a\"}\ndef f(key):\n    return import_module(T.get(key))\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_table(&["k", "x.a"])
        );
    }

    #[test]
    fn literal_default_of_a_dict_get_joins_the_table() {
        let source =
            "T = {\"k\": \"x.a\"}\ndef f(key):\n    return import_module(T.get(key, \"x.b\"))\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            bounded_table(&["k", "x.a", "x.b"])
        );
    }

    #[test]
    fn constant_default_of_a_dict_get_joins_the_table() {
        let source = "T = {\"k\": \"x.a\"}\nFALLBACK = \"x.z\"\ndef f(key):\n    return import_module(T.get(key, FALLBACK))\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            bounded_table(&["k", "x.a", "x.z"])
        );
    }

    #[test]
    fn parameter_default_of_a_dict_get_is_unbounded() {
        let source =
            "T = {\"k\": \"x.a\"}\ndef f(key):\n    return import_module(T.get(key, key))\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn splat_arguments_of_a_dict_get_are_not_a_bound() {
        let source =
            "T = {\"k\": \"x.a\"}\ndef f(*args):\n    return import_module(T.get(*args))\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    fn dynamic_imports(parsed: &python_support::Parsed) -> Vec<String> {
        parsed
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    #[test]
    fn name_from_a_tuple_literal_loop_gives_a_record_for_each_element() {
        let source = "def f():\n    for n in (\"x.a\", \"x.b\"):\n        import_module(n)\n";
        let parsed = parse(source);
        assert_eq!(dynamic_imports(&parsed), vec!["x.a", "x.b"]);
        assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    }

    #[test]
    fn name_bound_from_a_tuple_literal_loop_target_gives_a_record_for_each_element() {
        let source =
            "def f():\n    for n in (\"x.a\", \"x.b\"):\n        m = n\n        import_module(m)\n";
        let parsed = parse(source);
        assert_eq!(dynamic_imports(&parsed), vec!["x.a", "x.b"]);
        assert!(parsed.sites().is_empty(), "{:?}", parsed.sites());
    }

    #[test]
    fn name_from_a_set_literal_table_is_bounded_by_the_table() {
        let source =
            "S = {\"x.a\", \"x.b\"}\ndef f(i):\n    for n in S:\n        import_module(n)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            bounded_table(&["x.a", "x.b"])
        );
    }

    #[test]
    fn table_that_the_file_mutates_is_not_a_bound() {
        let source = "T = {\"a\": \"x.a\"}\nT[\"b\"] = other\n\ndef f(key):\n    return import_module(T[key])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn table_with_a_non_literal_entry_is_not_a_bound() {
        let source = "T = {\"a\": mod_name}\ndef f(key):\n    return import_module(T[key])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn table_bound_inside_a_function_is_not_a_bound() {
        let source = "def f(key):\n    t = {\"a\": \"x.a\"}\n    return import_module(t[key])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn name_from_an_instance_attribute_is_unbounded() {
        let source = "class C:\n    def load(self):\n        return import_module(self.module)\n    @classmethod\n    def build(cls):\n        return import_module(cls.module)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.sites(),
            vec![
                (
                    PythonSiteKind::ComputedImport,
                    Some(PythonSiteClass::Unbounded)
                ),
                (
                    PythonSiteKind::ComputedImport,
                    Some(PythonSiteClass::Unbounded)
                ),
            ]
        );
    }

    #[test]
    fn renamed_import_module_with_a_computed_name_is_a_site() {
        let parsed = parse(
            "from importlib import import_module as load\ndef f(name):\n    return load(name)\n",
        );
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            param("f", "name")
        );
    }

    #[test]
    fn name_from_the_environment_is_unbounded() {
        let parsed = parse("import os\nimport_module(os.environ[\"PLUGIN\"])\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn name_from_a_module_level_call_is_unbounded() {
        let parsed = parse("NAME = read_config()\nimport_module(NAME)\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn computed_import_site_has_span_line_and_column() {
        let parsed = parse("import os\nx = import_module(os.environ[\"P\"])\n");
        let sites = parsed
            .file
            .annotations
            .get(&soll_parser::python::PYTHON_SITES)
            .unwrap();
        assert_eq!(
            parsed.text(sites[0].start, sites[0].end),
            "import_module(os.environ[\"P\"])"
        );
        assert_eq!((sites[0].line, sites[0].column), (2, 5));
    }
}

mod python_exec_and_eval_sites {
    use super::*;

    #[test]
    fn exec_eval_and_compile_of_a_variable_are_sites() {
        let source =
            "def f(code):\n    exec(code)\n    eval(code)\n    compile(code, \"<s>\", \"exec\")\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ExecOrEval; 3]);
    }

    #[test]
    fn exec_eval_and_compile_of_a_literal_are_not_sites() {
        let source = "exec(\"x = 1\")\neval(\"1 + 1\")\ncompile(\"x\", \"<s>\", \"eval\")\n";
        let parsed = parse(source);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn regex_compile_and_model_eval_are_not_sites() {
        let parsed = parse("import re\nre.compile(pattern)\nmodel.eval()\n");
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn exec_with_a_format_string_is_a_site() {
        let parsed = parse("exec(f\"import {name}\")\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ExecOrEval]);
    }
}

mod python_module_scan_sites {
    use super::*;

    #[test]
    fn pkgutil_scans_are_sites() {
        let source = "import pkgutil\npkgutil.iter_modules(path)\npkgutil.walk_packages(path)\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ModuleScan; 2]);
    }

    #[test]
    fn from_imported_iter_modules_is_a_site() {
        let parsed = parse("from pkgutil import iter_modules\niter_modules(path)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ModuleScan]);
    }

    #[test]
    fn importlib_resources_contents_is_a_site() {
        let source = "from importlib import resources\nresources.contents(\"pkg\")\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ModuleScan]);
    }

    #[test]
    fn importlib_resources_files_iterdir_is_a_site() {
        let source = "import importlib.resources\nimportlib.resources.files(\"pkg\").iterdir()\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ModuleScan]);
    }

    #[test]
    fn importlib_resources_files_without_a_scan_is_not_a_site() {
        let source = "from importlib import resources\nresources.files(\"pkg\")\n";
        let parsed = parse(source);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn unrelated_iterdir_and_contents_calls_are_not_sites() {
        let parsed = parse("Path(\"x\").iterdir()\nbook.contents()\n");
        assert!(parsed.sites().is_empty());
    }
}

mod python_sys_path_sites {
    use super::*;

    #[test]
    fn sys_path_insert_append_and_extend_with_computed_values_are_sites() {
        let source = "import sys\ndef f(d, ds):\n    sys.path.insert(0, d)\n    sys.path.append(d)\n    sys.path.extend(ds)\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysPathEdit; 3]);
    }

    #[test]
    fn sys_path_assignment_and_augmented_assignment_with_computed_values_are_sites() {
        let source =
            "import sys\nsys.path = compute()\nsys.path += compute()\nsys.path[:] = compute()\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysPathEdit; 3]);
    }

    #[test]
    fn sys_path_extend_with_literal_list_gives_one_reference_per_evaluable_item() {
        let source = "import sys\nsys.path.extend([\"a\", \"b\"])\n";
        let parsed = parse(source);
        assert_eq!(parsed.path_refs().len(), 2);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn sys_path_extend_with_one_computed_item_gives_a_site_and_the_evaluable_references() {
        let source = "import sys\nsys.path.extend([\"a\", other])\n";
        let parsed = parse(source);
        assert_eq!(parsed.path_refs().len(), 1);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysPathEdit]);
    }

    #[test]
    fn sys_path_plus_equals_with_evaluable_list_is_a_reference() {
        let parsed = parse("import sys\nsys.path += [str(Path(__file__).parent)]\n");
        assert_eq!(parsed.path_refs().len(), 1);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn sys_path_assignment_from_itself_plus_a_literal_is_a_reference() {
        let parsed = parse("import sys\nsys.path = [\"lib\"] + sys.path\n");
        assert_eq!(parsed.path_refs().len(), 1);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn reading_or_removing_sys_path_entries_is_not_a_site() {
        let parsed = parse("import sys\nsys.path.remove(x)\nprint(sys.path)\nsys.path.index(x)\n");
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn other_list_append_is_not_a_site() {
        let parsed = parse("items.append(x)\npath.insert(0, x)\n");
        assert!(parsed.sites().is_empty());
    }
}

mod python_sys_modules_sites {
    use super::*;

    #[test]
    fn sys_modules_assignment_is_a_site() {
        let parsed = parse("import sys\nsys.modules[\"a\"] = fake\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysModulesWrite]);
    }

    #[test]
    fn sys_modules_del_is_a_site() {
        let parsed = parse("import sys\ndel sys.modules[\"a\"]\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysModulesWrite]);
    }

    #[test]
    fn sys_modules_update_setdefault_and_pop_are_sites() {
        let source = "import sys\nsys.modules.update(m)\nsys.modules.setdefault(\"a\", m)\nsys.modules.pop(\"a\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::SysModulesWrite; 3]
        );
    }

    #[test]
    fn sys_modules_reads_are_not_sites() {
        let source =
            "import sys\nx = sys.modules[\"a\"]\nsys.modules.get(\"a\")\n\"a\" in sys.modules\n";
        let parsed = parse(source);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn sys_modules_through_a_from_import_is_a_site() {
        let parsed = parse("from sys import modules\nmodules[\"a\"] = fake\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysModulesWrite]);
    }

    #[test]
    fn other_mapping_assignment_is_not_a_site() {
        let parsed = parse("cache[\"a\"] = 1\ndel cache[\"a\"]\n");
        assert!(parsed.sites().is_empty());
    }
}

mod python_param_class {
    use super::*;

    fn computed_import_class(source: &str) -> Option<PythonSiteClass> {
        parse(source).site_class(PythonSiteKind::ComputedImport)
    }

    const UNBOUNDED: Option<PythonSiteClass> = Some(PythonSiteClass::Unbounded);

    #[test]
    fn environment_value_selected_by_a_parameter_is_unbounded() {
        let source = "import os\ndef load(key):\n    return import_module(os.environ[key])\n";
        assert_eq!(computed_import_class(source), UNBOUNDED);
    }

    #[test]
    fn registry_value_selected_by_a_parameter_is_unbounded() {
        let source = "def load(name):\n    return import_module(REGISTRY[name])\n";
        assert_eq!(computed_import_class(source), UNBOUNDED);
    }

    #[test]
    fn instance_table_value_selected_by_a_parameter_is_unbounded() {
        let source =
            "class C:\n    def load(self, name):\n        return import_module(self.mods[name])\n";
        assert_eq!(computed_import_class(source), UNBOUNDED);
    }

    #[test]
    fn attribute_of_a_parameter_is_unbounded() {
        let source = "def load(spec):\n    return import_module(spec.module)\n";
        assert_eq!(computed_import_class(source), UNBOUNDED);
    }

    #[test]
    fn call_result_with_a_parameter_argument_is_unbounded() {
        let source = "def load(name):\n    return import_module(lookup(name))\n";
        assert_eq!(computed_import_class(source), UNBOUNDED);
    }

    #[test]
    fn parameter_that_the_function_reassigns_from_the_environment_is_unbounded() {
        let source = "import os\ndef load(name):\n    name = os.environ[name]\n    return import_module(name)\n";
        assert_eq!(computed_import_class(source), UNBOUNDED);
    }

    #[test]
    fn path_with_an_environment_directory_and_a_parameter_is_unbounded() {
        let source =
            "import os\ndef read(name):\n    return open(os.path.join(os.environ[\"D\"], name))\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ReaderUnresolved),
            UNBOUNDED
        );
    }

    #[test]
    fn name_that_a_conversion_or_format_keeps_is_still_the_parameter() {
        let sources = [
            "def load(name):\n    return import_module(str(name))\n",
            "def load(name):\n    return import_module(\"pkg.{}\".format(name))\n",
            "def load(name):\n    target = name\n    return import_module(target)\n",
        ];
        for source in sources {
            assert_eq!(
                computed_import_class(source),
                param("load", "name"),
                "{source}"
            );
        }
    }

    #[test]
    fn path_joined_from_a_literal_directory_and_a_parameter_is_the_parameter() {
        let source = "import os\ndef read(name):\n    return open(os.path.join(\"data\", name))\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ReaderUnresolved),
            param_under("read", "name", PythonPathAnchor::Cwd, "data")
        );
    }

    #[test]
    fn parameter_after_a_constant_directory_carries_the_directory_as_its_prefix() {
        let fixtures =
            "import os\nFIXTURES = os.path.join(os.path.dirname(__file__), \"fixtures\")\n";
        let cases = [
            (
                "def load(name):\n    return open(os.path.join(FIXTURES, name))\n",
                PythonPathAnchor::FileDir,
                "fixtures",
            ),
            (
                "def load(name):\n    return open(os.path.join(FIXTURES, \"sub\", name))\n",
                PythonPathAnchor::FileDir,
                "fixtures/sub",
            ),
        ];
        for (body, anchor, path) in cases {
            let source = format!("{fixtures}{body}");
            assert_eq!(
                parse(&source).site_class(PythonSiteKind::ReaderUnresolved),
                param_under("load", "name", anchor, path),
                "{body}"
            );
        }
    }

    #[test]
    fn parameter_after_a_path_operator_or_joinpath_carries_the_directory() {
        let cases = [
            (
                "def load(name):\n    return (Path(__file__).parent / \"data\" / name).read_text()\n",
                PythonPathAnchor::FileDir,
                "data",
            ),
            (
                "def load(name):\n    return Path(__file__).parent.joinpath(\"d\", name).read_text()\n",
                PythonPathAnchor::FileDir,
                "d",
            ),
            (
                "def load(name):\n    return open(Path(\"tests/data\") / name)\n",
                PythonPathAnchor::Cwd,
                "tests/data",
            ),
            (
                "DATA = Path(__file__).parent / \"data\"\ndef load(name):\n    return open(str(DATA / name))\n",
                PythonPathAnchor::FileDir,
                "data",
            ),
            (
                "def load(name):\n    p = os.path.join(\"tests/data\", name)\n    return open(p)\n",
                PythonPathAnchor::Cwd,
                "tests/data",
            ),
        ];
        for (body, anchor, path) in cases {
            let source = format!("import os\n{body}");
            assert_eq!(
                parse(&source).site_class(PythonSiteKind::ReaderUnresolved),
                param_under("load", "name", anchor, path),
                "{body}"
            );
        }
    }

    #[test]
    fn parameter_without_a_constant_directory_in_front_has_no_prefix() {
        let cases = [
            (
                "import os\ndef load(base, name):\n    return open(os.path.join(base, name))\n",
                param("load", "name"),
            ),
            (
                "import os\ndef load(name):\n    return open(os.path.join(os.environ[\"D\"], name))\n",
                Some(PythonSiteClass::Unbounded),
            ),
            (
                "def load(name):\n    return open(name)\n",
                param("load", "name"),
            ),
        ];
        for (source, expected) in cases {
            assert_eq!(
                parse(source).site_class(PythonSiteKind::ReaderUnresolved),
                expected,
                "{source}"
            );
        }
    }

    #[test]
    fn parameter_after_a_constant_directory_in_an_f_string_or_a_concatenation_carries_the_directory(
    ) {
        let data = "import os\nDATA = os.path.join(os.path.dirname(__file__), \"data\")\n";
        let cases = [
            (
                "def load(name):\n    return open(f\"{DATA}/{name}\")\n",
                PythonPathAnchor::FileDir,
                "data",
            ),
            (
                "def load(name):\n    return open(f\"tests/fixtures/{name}\")\n",
                PythonPathAnchor::Cwd,
                "tests/fixtures",
            ),
            (
                "def load(name):\n    return open(\"tests/fixtures/\" + name)\n",
                PythonPathAnchor::Cwd,
                "tests/fixtures",
            ),
            (
                "def load(name):\n    return open(DATA + \"/\" + name)\n",
                PythonPathAnchor::FileDir,
                "data",
            ),
            (
                "def load(name):\n    return open(f\"{DATA}/case_{name}.json\")\n",
                PythonPathAnchor::FileDir,
                "data",
            ),
            (
                "def load(name):\n    return open(f\"{DATA}/{name}.json\")\n",
                PythonPathAnchor::FileDir,
                "data",
            ),
            (
                "def load(name):\n    path = f\"{DATA}/sub/{name}\"\n    return open(path)\n",
                PythonPathAnchor::FileDir,
                "data/sub",
            ),
        ];
        for (body, anchor, path) in cases {
            let source = format!("{data}{body}");
            assert_eq!(
                parse(&source).site_class(PythonSiteKind::ReaderUnresolved),
                param_under("load", "name", anchor, path),
                "{body}"
            );
        }
    }

    #[test]
    fn f_string_or_concatenation_without_a_constant_directory_in_front_has_no_prefix() {
        let cases = [
            "def load(name):\n    return open(f\"{name}/data.json\")\n",
            "def load(name):\n    return open(\"case_\" + name)\n",
            "def load(name):\n    return open(f\"case_{name}.json\")\n",
            "def load(base, name):\n    return open(f\"{base}/{name}\")\n",
            "def load(name):\n    return open(f\"/{name}\")\n",
        ];
        for source in cases {
            let class = parse(source).site_class(PythonSiteKind::ReaderUnresolved);
            assert!(
                matches!(class, Some(PythonSiteClass::Param { prefix: None, .. })),
                "{source}: {class:?}"
            );
        }
    }

    #[test]
    fn f_string_parameter_directly_after_the_base_takes_the_parent_of_the_base() {
        let data = "import os\nDATA = os.path.join(os.path.dirname(__file__), \"data\")\n";
        let cases = [
            "def load(name):\n    return open(f\"{DATA}{name}\")\n",
            "def load(name):\n    return open(f\"{DATA}_{name}.json\")\n",
        ];
        for body in cases {
            let source = format!("{data}{body}");
            assert_eq!(
                parse(&source).site_class(PythonSiteKind::ReaderUnresolved),
                param_under("load", "name", PythonPathAnchor::FileDir, "."),
                "{body}"
            );
        }
    }

    #[test]
    fn f_string_text_with_an_escape_stops_the_read_of_the_directory() {
        let data = "import os\nDATA = os.path.join(os.path.dirname(__file__), \"data\")\n";
        let cases = [
            "def load(name):\n    return open(f\"{DATA}/a\\tb/{name}\")\n",
            "def load(name):\n    return open(f\"{DATA}/sub\\n/{name}\")\n",
        ];
        for body in cases {
            let source = format!("{data}{body}");
            assert_eq!(
                parse(&source).site_class(PythonSiteKind::ReaderUnresolved),
                param_under("load", "name", PythonPathAnchor::FileDir, "."),
                "{body}"
            );
        }
    }

    #[test]
    fn f_string_with_a_bytes_prefix_has_no_prefix() {
        let data = "import os\nDATA = os.path.join(os.path.dirname(__file__), \"data\")\n";
        let cases = [
            "def load(name):\n    return open(bf\"{DATA}/{name}\")\n",
            "def load(name):\n    return open(fb\"{DATA}/{name}\")\n",
            "def load(name):\n    return open(b\"{DATA}/\" + name)\n",
        ];
        for body in cases {
            let source = format!("{data}{body}");
            let class = parse(&source).site_class(PythonSiteKind::ReaderUnresolved);
            assert!(
                matches!(class, Some(PythonSiteClass::Param { prefix: None, .. })),
                "{body}: {class:?}"
            );
        }
    }

    #[test]
    fn base_after_other_text_is_no_base() {
        let data = "import os\nDATA = os.path.join(os.path.dirname(__file__), \"data\")\n";
        let cases = [
            "def load(name):\n    return open(f\"x{DATA}/{name}\")\n",
            "def load(name):\n    return open(\"x\" + DATA + \"/\" + name)\n",
        ];
        for body in cases {
            let source = format!("{data}{body}");
            let class = parse(&source).site_class(PythonSiteKind::ReaderUnresolved);
            assert!(
                matches!(class, Some(PythonSiteClass::Param { prefix: None, .. })),
                "{body}: {class:?}"
            );
        }
    }

    #[test]
    fn parameter_in_the_directory_part_has_no_prefix() {
        let source = "import os\ndef load(base, name):\n    return open(os.path.join(os.path.join(base, \"x\"), name))\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ReaderUnresolved),
            param("load", "name")
        );
    }

    #[test]
    fn loop_over_a_parameter_is_the_parameter() {
        let source = "def load(names):\n    for name in names:\n        import_module(name)\n";
        assert_eq!(computed_import_class(source), param("load", "names"));
    }
}

mod python_path_and_hook_edits {
    use super::*;

    fn insert_reference(
        anchor: PythonPathAnchor,
        path: &str,
    ) -> Vec<(PythonPathKind, PythonPathAnchor, String)> {
        vec![(PythonPathKind::SysPathInsert, anchor, path.to_string())]
    }

    #[test]
    fn syspath_prepend_with_an_evaluable_path_is_a_reference() {
        let source = "def test_x(monkeypatch):\n    monkeypatch.syspath_prepend(str(Path(__file__).parent / \"lib\"))\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            insert_reference(PythonPathAnchor::FileDir, "lib")
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn syspath_prepend_with_a_computed_path_is_a_site() {
        let parsed = parse("def f(monkeypatch, path):\n    monkeypatch.syspath_prepend(path)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysPathEdit]);
    }

    #[test]
    fn addsitedir_with_an_evaluable_path_is_a_reference() {
        let parsed = parse("import site\nsite.addsitedir(\"lib\")\n");
        assert_eq!(
            parsed.path_refs(),
            insert_reference(PythonPathAnchor::Cwd, "lib")
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn addsitedir_with_a_computed_path_is_a_site() {
        let parsed = parse("import site\ndef f(path):\n    site.addsitedir(path)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysPathEdit]);
    }

    #[test]
    fn import_hook_list_edits_are_sites() {
        let sources = [
            "import sys\nsys.meta_path.insert(0, Finder())\n",
            "import sys\nsys.meta_path.append(finder)\n",
            "import sys\nsys.meta_path.extend(finders)\n",
            "import sys\nsys.meta_path.remove(finder)\n",
            "import sys\nsys.meta_path = [finder]\n",
            "import sys\nsys.meta_path += [finder]\n",
            "import sys\nsys.path_hooks.append(hook)\n",
            "import sys\nsys.path_hooks.insert(0, hook)\n",
            "import sys\nsys.path_hooks[:] = []\n",
        ];
        for source in sources {
            assert_eq!(
                parse(source).site_kinds(),
                vec![PythonSiteKind::SysPathEdit],
                "{source}"
            );
        }
    }

    #[test]
    fn reading_the_import_hook_lists_is_not_a_site() {
        let source = "import sys\nfor finder in sys.meta_path:\n    print(finder)\nhooks = list(sys.path_hooks)\n";
        assert!(parse(source).sites().is_empty());
    }
}

mod python_binding_visibility {
    use super::*;

    fn dynamic(source: &str) -> Vec<String> {
        parse(source)
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    fn assert_unbounded_site(source: &str) {
        let parsed = parse(source);
        assert!(dynamic(source).is_empty(), "{source}");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded),
            "{source}"
        );
    }

    #[test]
    fn walrus_in_a_condition_hides_the_constant() {
        assert_unbounded_site(
            "import os\nNAME = \"x.a\"\nif (NAME := os.environ[\"X\"]):\n    import_module(NAME)\n",
        );
    }

    #[test]
    fn walrus_in_a_call_argument_hides_the_constant() {
        assert_unbounded_site("NAME = \"x.a\"\nprint(NAME := get())\nimport_module(NAME)\n");
    }

    #[test]
    fn walrus_in_a_comprehension_hides_the_constant_of_the_enclosing_scope() {
        assert_unbounded_site(
            "NAME = \"x.a\"\nitems = [NAME := v for v in values]\nimport_module(NAME)\n",
        );
    }

    #[test]
    fn walrus_in_a_function_hides_the_local_constant() {
        assert_unbounded_site(
            "def f():\n    name = \"x.a\"\n    if (name := lookup()):\n        import_module(name)\n",
        );
    }

    #[test]
    fn walrus_inside_a_nested_function_does_not_hide_the_outer_constant() {
        let source = "NAME = \"x.a\"\ndef f():\n    if (NAME := lookup()):\n        pass\nimport_module(NAME)\n";
        assert_eq!(dynamic(source), vec!["x.a"]);
    }

    #[test]
    fn match_capture_hides_the_constant() {
        let sources = [
            "NAME = \"x.a\"\nmatch cmd:\n    case {\"mod\": NAME}:\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case [NAME]:\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case str() as NAME:\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case NAME:\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case [1, *NAME]:\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case {\"k\": 1, **NAME}:\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case Cls(attr=NAME):\n        import_module(NAME)\n",
        ];
        for source in sources {
            assert_unbounded_site(source);
        }
    }

    #[test]
    fn match_names_that_do_not_capture_keep_the_constant() {
        let sources = [
            "NAME = \"x.a\"\nmatch cmd:\n    case NAME.attr:\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case NAME():\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case Cls(NAME=1):\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case Cls.K(NAME=1):\n        import_module(NAME)\n",
            "NAME = \"x.a\"\nmatch cmd:\n    case {NAME.k: 1}:\n        import_module(NAME)\n",
        ];
        for source in sources {
            assert_eq!(dynamic(source), vec!["x.a"], "{source}");
        }
    }

    #[test]
    fn first_iterable_of_a_comprehension_is_read_in_the_class_scope() {
        let source = "MODS = [\"a.b\"]\nclass C:\n    MODS = [\"a.m\"]\n    loaded = [import_module(x) for x in MODS]\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn first_iterable_named_like_the_loop_variable_is_read_in_the_enclosing_scope() {
        let source = "def f(x):\n    return [import_module(x) for x in x]\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            param("f", "x")
        );
    }

    #[test]
    fn comprehension_over_a_module_table_keeps_the_table_bound() {
        let source = "MODS = [\"a.b\"]\nloaded = [import_module(x) for x in MODS]\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            bounded_table(&["a.b"])
        );
    }
}
