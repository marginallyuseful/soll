//! Import extraction contract for the Python parser.

mod python_support;

use python_support::{parse, parse_at, ImportView};
use soll_parser::python::{PythonSiteClass, PythonSiteKind};

mod python_static_imports {
    use super::*;

    #[test]
    fn dotted_import_binds_the_first_segment() {
        let parsed = parse("import a.b.c\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a.b.c", "import a.b.c").namespace("a")]
        );
    }

    #[test]
    fn aliased_import_binds_the_alias() {
        let parsed = parse("import a.b as x\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a.b", "import a.b as x").namespace("x")]
        );
    }

    #[test]
    fn one_import_statement_with_two_modules_gives_two_records_with_one_span() {
        let parsed = parse("import os, a.b as x\n");
        assert_eq!(
            parsed.imports(),
            vec![
                ImportView::new("os", "import os, a.b as x").namespace("os"),
                ImportView::new("a.b", "import os, a.b as x").namespace("x"),
            ]
        );
    }

    #[test]
    fn from_import_lists_imported_and_local_names() {
        let parsed = parse("from a.b import c, d as e\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a.b", "from a.b import c, d as e")
                .names(&[("c", "c"), ("d", "e")])]
        );
    }

    #[test]
    fn from_import_wildcard_sets_star_namespace() {
        let parsed = parse("from a import *\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", "from a import *").namespace("*")]
        );
    }

    #[test]
    fn from_dot_import_keeps_the_bare_dot() {
        let parsed = parse("from . import x\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new(".", "from . import x").names(&[("x", "x")])]
        );
    }

    #[test]
    fn from_double_dot_package_keeps_the_leading_dots() {
        let parsed = parse("from ..p import y\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("..p", "from ..p import y").names(&[("y", "y")])]
        );
    }

    #[test]
    fn from_single_dot_module_keeps_the_dot_before_the_module() {
        let parsed = parse("from .a.b import c\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new(".a.b", "from .a.b import c").names(&[("c", "c")])]
        );
    }

    #[test]
    fn parenthesised_multi_line_from_import_is_one_record() {
        let source = "from a import (\n    b,\n    c as d,\n)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", source.trim_end()).names(&[("b", "b"), ("c", "d")])]
        );
    }

    #[test]
    fn future_import_is_a_record() {
        let parsed = parse("from __future__ import annotations\n");
        assert_eq!(
            parsed.imports(),
            vec![
                ImportView::new("__future__", "from __future__ import annotations")
                    .names(&[("annotations", "annotations")])
            ]
        );
    }
}

mod python_nested_imports {
    use super::*;

    #[test]
    fn import_inside_function_is_a_record() {
        let parsed = parse("def f():\n    import a\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", "import a").namespace("a")]
        );
    }

    #[test]
    fn import_inside_class_body_is_a_record() {
        let parsed = parse("class C:\n    from a import b\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", "from a import b").names(&[("b", "b")])]
        );
    }

    #[test]
    fn imports_in_try_and_except_import_error_are_records() {
        let source = "try:\n    import fast\nexcept ImportError:\n    import slow\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.imports(),
            vec![
                ImportView::new("fast", "import fast").namespace("fast"),
                ImportView::new("slow", "import slow").namespace("slow"),
            ]
        );
    }

    #[test]
    fn imports_in_both_branches_of_if_else_are_records() {
        let source = "import sys\nif sys.version_info >= (3, 11):\n    import tomllib\nelse:\n    import tomli\n";
        let parsed = parse(source);
        let specifiers: Vec<_> = parsed.imports().into_iter().map(|i| i.specifier).collect();
        assert_eq!(specifiers, vec!["sys", "tomllib", "tomli"]);
        assert!(parsed.imports().iter().all(|i| !i.is_type_only));
    }

    #[test]
    fn import_under_type_checking_is_type_only() {
        let source = "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from a import B\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.imports(),
            vec![
                ImportView::new("typing", "from typing import TYPE_CHECKING")
                    .names(&[("TYPE_CHECKING", "TYPE_CHECKING")]),
                ImportView::new("a", "from a import B")
                    .names(&[("B", "B")])
                    .type_only(),
            ]
        );
    }

    #[test]
    fn import_under_typing_dot_type_checking_is_type_only() {
        let parsed = parse("import typing\nif typing.TYPE_CHECKING:\n    import a\n");
        let imports = parsed.imports();
        assert!(!imports[0].is_type_only);
        assert!(imports[1].is_type_only);
    }

    #[test]
    fn nested_import_inside_type_checking_function_is_type_only() {
        let parsed = parse("if TYPE_CHECKING:\n    def f():\n        import a\n");
        assert!(parsed.imports()[0].is_type_only);
    }

    #[test]
    fn else_branch_of_type_checking_is_a_runtime_import() {
        let source = "if TYPE_CHECKING:\n    import typed\nelse:\n    import runtime\n";
        let parsed = parse(source);
        let imports = parsed.imports();
        assert!(imports[0].is_type_only);
        assert!(!imports[1].is_type_only);
    }

    #[test]
    fn negated_type_checking_branch_is_a_runtime_import() {
        let parsed = parse("if not TYPE_CHECKING:\n    import a\n");
        assert!(!parsed.imports()[0].is_type_only);
    }

    fn is_type_only(source: &str, specifier: &str) -> bool {
        parse(source)
            .imports()
            .into_iter()
            .find(|record| record.specifier == specifier)
            .is_some_and(|record| record.is_type_only)
    }

    #[test]
    fn attribute_named_type_checking_of_another_object_is_a_runtime_flag() {
        assert!(!is_type_only("if cfg.TYPE_CHECKING:\n    import a\n", "a"));
    }

    #[test]
    fn type_checking_imported_from_another_module_is_a_runtime_flag() {
        let source = "from .compat import TYPE_CHECKING\nif TYPE_CHECKING:\n    import a\n";
        assert!(!is_type_only(source, "a"));
    }

    #[test]
    fn type_checking_assigned_a_computed_value_is_a_runtime_flag() {
        let source =
            "TYPE_CHECKING = bool(os.environ.get(\"X\"))\nif TYPE_CHECKING:\n    import a\n";
        assert!(!is_type_only(source, "a"));
    }

    #[test]
    fn type_checking_assigned_false_is_type_only() {
        let source = "TYPE_CHECKING = False\nif TYPE_CHECKING:\n    import a\n";
        assert!(is_type_only(source, "a"));
    }

    #[test]
    fn type_checking_of_an_aliased_typing_module_is_type_only() {
        let source = "import typing as t\nif t.TYPE_CHECKING:\n    import a\n";
        assert!(is_type_only(source, "a"));
    }

    #[test]
    fn type_checking_of_typing_extensions_is_type_only() {
        let source =
            "from typing_extensions import TYPE_CHECKING\nif TYPE_CHECKING:\n    import a\n";
        assert!(is_type_only(source, "a"));
    }

    #[test]
    fn typing_import_with_a_false_fallback_is_type_only() {
        let source = "try:\n    from typing import TYPE_CHECKING\nexcept ImportError:\n    TYPE_CHECKING = False\nif TYPE_CHECKING:\n    import a\n";
        assert!(is_type_only(source, "a"));
    }

    #[test]
    fn type_checking_flag_inside_a_function_scope_is_checked_there() {
        let source = "from typing import TYPE_CHECKING\ndef f(TYPE_CHECKING):\n    if TYPE_CHECKING:\n        import a\n";
        assert!(!is_type_only(source, "a"));
    }
}

mod python_dynamic_imports {
    use super::*;

    #[test]
    fn import_module_with_literal_name_is_a_dynamic_record() {
        let parsed = parse("import importlib\nimportlib.import_module(\"a.b\")\n");
        assert_eq!(
            parsed.imports()[1],
            ImportView::new("a.b", "importlib.import_module(\"a.b\")").dynamic()
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn bare_import_module_with_literal_name_is_a_dynamic_record() {
        let parsed = parse("from importlib import import_module\nimport_module(\"a.b\")\n");
        assert_eq!(
            parsed.imports()[1],
            ImportView::new("a.b", "import_module(\"a.b\")").dynamic()
        );
    }

    #[test]
    fn import_module_with_dash_in_the_name_keeps_the_dash() {
        let parsed = parse("import_module(\"my-pkg.mod\")\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("my-pkg.mod", "import_module(\"my-pkg.mod\")").dynamic()]
        );
    }

    #[test]
    fn relative_import_module_with_dunder_package_keeps_the_relative_name() {
        let parsed = parse("import_module(\".c\", package=__package__)\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new(".c", "import_module(\".c\", package=__package__)").dynamic()]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn relative_import_module_with_positional_dunder_package_is_a_record() {
        let parsed = parse("import_module(\".c\", __package__)\n");
        assert_eq!(parsed.imports()[0].specifier, ".c");
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn relative_import_module_with_dunder_name_in_init_file_is_a_record() {
        let parsed = parse_at(
            "pkg/__init__.py",
            "import_module(\".c\", package=__name__)\n",
        );
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new(".c", "import_module(\".c\", package=__name__)").dynamic()]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn relative_import_module_with_dunder_name_in_plain_module_is_a_site() {
        let parsed = parse_at("pkg/mod.py", "import_module(\".c\", package=__name__)\n");
        assert!(parsed.imports().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedImport]);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn relative_import_module_with_literal_package_resolves_to_an_absolute_name() {
        let parsed = parse("import_module(\".c\", package=\"a.b\")\n");
        assert_eq!(parsed.imports()[0].specifier, "a.b.c");
        assert!(parsed.imports()[0].is_dynamic);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn relative_import_module_with_other_package_is_a_site() {
        let parsed = parse("import_module(\".c\", package=pkg_name)\n");
        assert!(parsed.imports().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedImport]);
    }

    #[test]
    fn dunder_import_with_literal_name_is_a_dynamic_record() {
        let parsed = parse("__import__(\"a.b\")\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a.b", "__import__(\"a.b\")").dynamic()]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn importorskip_with_literal_name_is_a_dynamic_record() {
        let parsed = parse("import pytest\npytest.importorskip(\"a\")\n");
        assert_eq!(
            parsed.imports()[1],
            ImportView::new("a", "pytest.importorskip(\"a\")").dynamic()
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn renamed_from_import_of_import_module_is_a_dynamic_record() {
        let parsed = parse("from importlib import import_module as load\nload(\"a.b\")\n");
        assert_eq!(parsed.imports()[1].specifier, "a.b");
        assert!(parsed.imports()[1].is_dynamic);
    }

    #[test]
    fn renamed_importlib_module_is_matched() {
        let parsed = parse("import importlib as il\nil.import_module(\"a.b\")\n");
        assert_eq!(parsed.imports()[1].specifier, "a.b");
        assert!(parsed.imports()[1].is_dynamic);
    }

    #[test]
    fn renamed_importorskip_is_a_dynamic_record() {
        let parsed = parse("from pytest import importorskip as skip\nskip(\"a\")\n");
        assert_eq!(parsed.imports()[1].specifier, "a");
        assert!(parsed.imports()[1].is_dynamic);
    }

    #[test]
    fn module_name_held_in_a_constant_is_a_literal_name() {
        let parsed = parse("PLUGIN = \"a.b\"\nimport_module(PLUGIN)\n");
        assert_eq!(parsed.imports()[0].specifier, "a.b");
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn pytest_plugins_string_is_a_dynamic_record() {
        let parsed = parse("pytest_plugins = \"a\"\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", "pytest_plugins = \"a\"").dynamic()]
        );
    }

    #[test]
    fn pytest_plugins_list_gives_one_record_per_string() {
        let parsed = parse("pytest_plugins = [\"a\", \"b.c\"]\n");
        let specifiers: Vec<_> = parsed.imports().into_iter().map(|i| i.specifier).collect();
        assert_eq!(specifiers, vec!["a", "b.c"]);
        assert!(parsed.imports().iter().all(|i| i.is_dynamic));
    }

    #[test]
    fn pytest_plugins_tuple_gives_one_record_per_string() {
        let parsed = parse("pytest_plugins = (\"a\", \"b\")\n");
        let specifiers: Vec<_> = parsed.imports().into_iter().map(|i| i.specifier).collect();
        assert_eq!(specifiers, vec!["a", "b"]);
    }

    #[test]
    fn pytest_plugins_inside_a_function_is_not_a_plugin_declaration() {
        let parsed = parse("def f():\n    pytest_plugins = \"a\"\n");
        assert!(parsed.imports().is_empty());
    }

    #[test]
    fn other_module_level_assignment_is_not_a_plugin_declaration() {
        let parsed = parse("plugins = [\"a\"]\n");
        assert!(parsed.imports().is_empty());
    }

    #[test]
    fn pytest_plugins_with_a_computed_entry_is_a_site() {
        let parsed = parse("pytest_plugins = [\"a\", name]\n");
        assert_eq!(parsed.imports().len(), 1);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedImport]);
    }

    #[test]
    fn subprocess_python_dash_m_with_literal_module_is_a_dynamic_record() {
        let source = "import subprocess, sys\nsubprocess.run([sys.executable, \"-m\", \"a.b\"])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.imports()[2],
            ImportView::new("a.b", "subprocess.run([sys.executable, \"-m\", \"a.b\"])").dynamic()
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn os_system_python_dash_m_with_literal_module_is_a_dynamic_record() {
        let parsed = parse("import os\nos.system(\"python -m a.b --flag\")\n");
        assert_eq!(parsed.imports()[1].specifier, "a.b");
        assert!(parsed.imports()[1].is_dynamic);
    }

    #[test]
    fn run_module_with_literal_name_is_a_dynamic_record() {
        let parsed = parse("import runpy\nrunpy.run_module(\"a.b\")\n");
        assert_eq!(parsed.imports()[1].specifier, "a.b");
        assert!(parsed.imports()[1].is_dynamic);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn dynamic_record_has_no_bindings_and_no_type_only_flag() {
        let parsed = parse("if TYPE_CHECKING:\n    import_module(\"a\")\n");
        let record = &parsed.imports()[0];
        assert!(record.names.is_empty());
        assert_eq!(record.default, None);
        assert_eq!(record.namespace, None);
        assert!(!record.is_type_only);
        assert!(!record.is_side_effect);
    }
}

mod python_exec_string_imports {
    use super::*;

    #[test]
    fn exec_of_a_literal_import_is_a_dynamic_record_with_the_span_of_the_call() {
        let parsed = parse("exec(\"import a.b\")\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a.b", "exec(\"import a.b\")")
                .namespace("a")
                .dynamic()]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn from_import_in_the_literal_keeps_the_imported_names() {
        let parsed = parse("exec(\"from a import b, c as d\")\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", "exec(\"from a import b, c as d\")")
                .names(&[("b", "b"), ("c", "d")])
                .dynamic()]
        );
    }

    #[test]
    fn star_import_in_the_literal_keeps_the_wildcard() {
        let parsed = parse("exec(\"from a import *\")\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new("a", "exec(\"from a import *\")")
                .namespace("*")
                .dynamic()]
        );
    }

    #[test]
    fn each_import_statement_in_the_literal_gives_a_record() {
        let parsed = parse("exec(\"import a\\nimport b.c\\n\")\n");
        let specifiers: Vec<_> = parsed.imports().into_iter().map(|i| i.specifier).collect();
        assert_eq!(specifiers, vec!["a", "b.c"]);
        assert!(parsed.imports().iter().all(|i| i.is_dynamic));
    }

    #[test]
    fn import_nested_in_a_definition_inside_the_literal_is_a_record() {
        let parsed = parse("exec(\"def f():\\n    import a\\n\")\n");
        let specifiers: Vec<_> = parsed.imports().into_iter().map(|i| i.specifier).collect();
        assert_eq!(specifiers, vec!["a"]);
    }

    #[test]
    fn compile_and_builtins_exec_with_a_literal_import_give_records() {
        let source = "import builtins\ncompile(\"import a\", \"<s>\", \"exec\")\nbuiltins.exec(\"import b\")\n";
        let parsed = parse(source);
        let dynamic: Vec<_> = parsed
            .imports()
            .into_iter()
            .filter(|i| i.is_dynamic)
            .map(|i| i.specifier)
            .collect();
        assert_eq!(dynamic, vec!["a", "b"]);
    }

    #[test]
    fn literal_held_in_a_constant_is_parsed() {
        let parsed = parse("CODE = \"import a\"\nexec(CODE)\n");
        let record = &parsed.imports()[0];
        assert_eq!(record.specifier, "a");
        assert!(record.is_dynamic);
        assert_eq!(record.span_text, "exec(CODE)");
    }

    #[test]
    fn text_that_only_looks_like_an_import_is_not_a_record() {
        let parsed = parse("exec(\"print('import a')\")\n");
        assert!(parsed.imports().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn literal_without_an_import_has_no_record_and_no_site() {
        let parsed = parse("exec(\"x = 1\")\neval(\"1 + 1\")\n");
        assert!(parsed.imports().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn literal_that_is_not_python_is_an_exec_site() {
        let parsed = parse("exec(\"import (\")\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ExecOrEval]);
        assert_eq!(parsed.error_count(), 0);
    }
}

mod python_dunder_import_fromlist {
    use super::*;
    use soll_parser::python::PythonBound;

    fn dynamic_specifiers(source: &str) -> Vec<String> {
        parse(source)
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    fn prefix(prefix: &str) -> Option<PythonSiteClass> {
        Some(PythonSiteClass::Bounded(PythonBound::Prefix(
            prefix.to_string(),
        )))
    }

    #[test]
    fn literal_fromlist_keyword_imports_each_submodule() {
        let parsed = parse("__import__(\"a.b\", fromlist=[\"c\"])\n");
        assert_eq!(
            parsed.imports(),
            vec![
                ImportView::new("a.b", "__import__(\"a.b\", fromlist=[\"c\"])").dynamic(),
                ImportView::new("a.b.c", "__import__(\"a.b\", fromlist=[\"c\"])").dynamic(),
            ]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn positional_fromlist_imports_each_submodule() {
        let source = "__import__(\"a.b\", globals(), locals(), [\"c\", \"d\"])\n";
        assert_eq!(dynamic_specifiers(source), vec!["a.b", "a.b.c", "a.b.d"]);
    }

    #[test]
    fn tuple_and_constant_fromlists_are_followed() {
        let tuple = "__import__(\"a\", fromlist=(\"c\",))\n";
        assert_eq!(dynamic_specifiers(tuple), vec!["a", "a.c"]);
        let constant = "NAMES = [\"c\"]\n__import__(\"a\", fromlist=NAMES)\n";
        assert_eq!(dynamic_specifiers(constant), vec!["a", "a.c"]);
    }

    #[test]
    fn empty_or_none_fromlist_imports_only_the_module() {
        for fromlist in ["[]", "()", "None"] {
            let source = format!("__import__(\"a.b\", fromlist={fromlist})\n");
            assert_eq!(dynamic_specifiers(&source), vec!["a.b"], "{fromlist}");
            assert!(parse(&source).sites().is_empty(), "{fromlist}");
        }
    }

    #[test]
    fn computed_fromlist_is_a_site_bounded_by_the_module_prefix() {
        let parsed = parse("def f(names):\n    __import__(\"a.b\", fromlist=names)\n");
        assert_eq!(
            dynamic_specifiers("__import__(\"a.b\", fromlist=names)\n"),
            vec!["a.b"]
        );
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            prefix("a.b.")
        );
    }

    #[test]
    fn computed_entry_in_a_literal_fromlist_is_a_site() {
        let parsed = parse("__import__(\"a.b\", fromlist=[\"c\", other])\n");
        assert_eq!(
            dynamic_specifiers("__import__(\"a.b\", fromlist=[\"c\", other])\n"),
            vec!["a.b", "a.b.c"]
        );
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            prefix("a.b.")
        );
    }

    #[test]
    fn star_in_the_fromlist_is_a_site_bounded_by_the_module_prefix() {
        let parsed = parse("__import__(\"a.b\", fromlist=[\"*\"])\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedImport),
            prefix("a.b.")
        );
        assert!(!parsed.imports().iter().any(|i| i.specifier == "a.b.*"));
    }

    #[test]
    fn computed_name_with_a_fromlist_is_unbounded_unless_a_prefix_bounds_it() {
        let param = "def f(name):\n    __import__(name, fromlist=[\"c\"])\n";
        assert_eq!(
            parse(param).site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Unbounded)
        );
        let bounded = "def f(name):\n    __import__(\"a.\" + name, fromlist=[\"c\"])\n";
        assert_eq!(
            parse(bounded).site_class(PythonSiteKind::ComputedImport),
            prefix("a.")
        );
    }

    #[test]
    fn empty_entry_in_the_fromlist_imports_only_the_module() {
        for fromlist in ["[\"\"]", "(\"\",)", "[\"\", \"\"]"] {
            let source = format!("__import__(\"a.b\", fromlist={fromlist})\n");
            assert_eq!(dynamic_specifiers(&source), vec!["a.b"], "{fromlist}");
            assert!(parse(&source).sites().is_empty(), "{fromlist}");
        }
    }

    #[test]
    fn empty_entry_in_the_fromlist_does_not_widen_a_computed_name() {
        let source = "def load(name):\n    return __import__(name, fromlist=[\"\"])\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Param {
                function: "load".to_string(),
                parameter: "name".to_string(),
                prefix: None,
            })
        );
    }

    #[test]
    fn empty_entry_next_to_a_name_keeps_the_name() {
        let source = "__import__(\"a.b\", fromlist=[\"\", \"c\"])\n";
        assert_eq!(dynamic_specifiers(source), vec!["a.b", "a.b.c"]);
    }

    #[test]
    fn computed_name_without_a_fromlist_keeps_the_param_class() {
        let source = "def f(name):\n    __import__(name)\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedImport),
            Some(PythonSiteClass::Param {
                function: "f".to_string(),
                parameter: "name".to_string(),
                prefix: None,
            })
        );
    }
}

mod python_relative_dunder_import {
    use super::*;

    fn dynamic_specifiers(source: &str) -> Vec<String> {
        parse(source)
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    fn unbounded_site(source: &str) -> bool {
        let parsed = parse(source);
        parsed.imports().is_empty()
            && parsed.site_class(PythonSiteKind::ComputedImport) == Some(PythonSiteClass::Unbounded)
    }

    #[test]
    fn level_one_with_the_module_globals_is_a_relative_record() {
        let source = "__import__(\"c\", globals(), None, [], 1)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new(".c", "__import__(\"c\", globals(), None, [], 1)").dynamic()]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn level_two_gives_two_leading_dots() {
        let source = "__import__(\"c\", globals(), None, [], 2)\n";
        assert_eq!(dynamic_specifiers(source), vec!["..c"]);
    }

    #[test]
    fn level_and_globals_as_keywords_are_read() {
        let source = "__import__(\"c.d\", globals=globals(), level=1)\n";
        assert_eq!(dynamic_specifiers(source), vec![".c.d"]);
    }

    #[test]
    fn fromlist_names_follow_the_relative_name() {
        let source = "__import__(\"a\", globals(), None, [\"b\"], 1)\n";
        assert_eq!(dynamic_specifiers(source), vec![".a", ".a.b"]);
    }

    #[test]
    fn empty_name_with_a_fromlist_imports_the_package_and_its_submodule() {
        let source = "__import__(\"\", globals(), None, [\"c\"], 1)\n";
        assert_eq!(dynamic_specifiers(source), vec![".", ".c"]);
    }

    #[test]
    fn globals_other_than_the_module_globals_stay_unbounded() {
        let source = "__import__(\"c\", {\"__package__\": \"a.b\"}, None, [], 1)\n";
        assert!(unbounded_site(source));
    }

    #[test]
    fn computed_level_stays_unbounded() {
        let source = "def f(n):\n    __import__(\"c\", globals(), None, [], n)\n";
        assert!(unbounded_site(source));
    }

    #[test]
    fn computed_name_with_a_level_stays_unbounded() {
        let source = "def f(name):\n    __import__(name, globals(), None, [], 1)\n";
        assert!(unbounded_site(source));
    }

    #[test]
    fn import_module_with_dunder_name_in_a_plain_module_and_two_dots_names_a_sibling() {
        let parsed = parse_at("pkg/mod.py", "import_module(\"..c\", package=__name__)\n");
        assert_eq!(
            parsed.imports(),
            vec![ImportView::new(".c", "import_module(\"..c\", package=__name__)").dynamic()]
        );
        assert!(parsed.sites().is_empty());
    }
}

mod python_subprocess_command_scan {
    use super::*;
    use soll_parser::python::{PythonPathAnchor, PythonPathKind};

    fn dynamic(source: &str) -> Vec<String> {
        parse(source)
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    fn subprocess_sites(source: &str) -> usize {
        parse(source)
            .site_kinds()
            .into_iter()
            .filter(|kind| *kind == PythonSiteKind::SubprocessUnresolved)
            .count()
    }

    #[test]
    fn combined_and_attached_option_letters_before_the_module_are_read() {
        let sources = [
            "import subprocess, sys\nsubprocess.run([sys.executable, \"-Bm\", \"a.b.c\"])\n",
            "import os\nos.system(\"python3 -ma.b.c\")\n",
            "import os\nos.system(\"python3 -uBma.b.c\")\n",
            "import os\nos.system(\"python -Wignore -m a.b.c\")\n",
            "import os\nos.system(\"python -BW error -m a.b.c\")\n",
        ];
        for source in sources {
            assert_eq!(dynamic(source), vec!["a.b.c"], "{source}");
        }
    }

    #[test]
    fn combined_option_letters_before_a_script_are_skipped() {
        let parsed = parse("import os\nos.system(\"python -BW error tool.py\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![(
                PythonPathKind::Subprocess,
                PythonPathAnchor::Cwd,
                "tool.py".to_string()
            )]
        );
    }

    #[test]
    fn f_string_that_starts_with_the_interpreter_is_read() {
        let source = "import os, sys\nos.system(f\"{sys.executable} -m a.b.c\")\n";
        assert_eq!(dynamic(source), vec!["a.b.c"]);
    }

    #[test]
    fn f_string_script_after_the_interpreter_is_a_reference() {
        let source = "import os, sys\nos.system(f\"{sys.executable} tool.py --x\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![(
                PythonPathKind::Subprocess,
                PythonPathAnchor::Cwd,
                "tool.py".to_string()
            )]
        );
    }

    #[test]
    fn f_string_with_a_versioned_interpreter_name_is_read() {
        let source = "import os\nos.system(f\"python{version} -m a.b.c\")\n";
        assert_eq!(dynamic(source), vec!["a.b.c"]);
    }

    #[test]
    fn f_string_with_a_parameter_as_the_program_is_a_site() {
        let source = "import os\ndef f(python):\n    os.system(f\"{python} -m a.b.c\")\n";
        assert_eq!(subprocess_sites(source), 1);
    }

    #[test]
    fn other_process_calls_with_a_command_string_are_read() {
        let calls = [
            "os.popen(\"python3 -m a.b.c\")",
            "subprocess.getoutput(\"python -m a.b.c\")",
            "subprocess.getstatusoutput(\"python -m a.b.c\")",
            "asyncio.create_subprocess_shell(\"python -m a.b.c\")",
        ];
        for call in calls {
            let source = format!("import asyncio, os, subprocess\n{call}\n");
            assert_eq!(dynamic(&source), vec!["a.b.c"], "{call}");
        }
    }

    #[test]
    fn other_process_calls_with_an_argument_list_are_read() {
        let calls = [
            "asyncio.create_subprocess_exec(sys.executable, \"-m\", \"a.b.c\")",
            "os.execv(sys.executable, [sys.executable, \"-m\", \"a.b.c\"])",
            "os.execvp(\"python\", [\"python\", \"-m\", \"a.b.c\"])",
            "os.execve(sys.executable, [sys.executable, \"-m\", \"a.b.c\"], os.environ)",
            "os.execl(sys.executable, sys.executable, \"-m\", \"a.b.c\")",
            "os.execlp(\"python\", \"python\", \"-m\", \"a.b.c\")",
            "os.spawnv(os.P_WAIT, sys.executable, [sys.executable, \"-m\", \"a.b.c\"])",
            "os.spawnl(os.P_WAIT, sys.executable, sys.executable, \"-m\", \"a.b.c\")",
            "os.posix_spawn(sys.executable, [sys.executable, \"-m\", \"a.b.c\"], os.environ)",
        ];
        for call in calls {
            let source = format!("import asyncio, os, sys\n{call}\n");
            assert_eq!(dynamic(&source), vec!["a.b.c"], "{call}");
        }
    }

    #[test]
    fn other_process_calls_with_an_opaque_command_are_sites() {
        let calls = [
            "os.popen(cmd)",
            "subprocess.getoutput(cmd)",
            "asyncio.create_subprocess_shell(cmd)",
            "os.execv(sys.executable, cmd)",
            "os.spawnv(os.P_WAIT, sys.executable, cmd)",
        ];
        for call in calls {
            let source = format!("import asyncio, os, subprocess, sys\ndef f(cmd):\n    {call}\n");
            assert_eq!(subprocess_sites(&source), 1, "{call}");
        }
    }

    #[test]
    fn process_calls_without_python_have_no_record() {
        let calls = [
            "os.popen(\"git status\")",
            "os.execv(\"/bin/ls\", [\"ls\", \"-l\"])",
            "os.execl(\"/bin/ls\", \"ls\", \"-l\")",
            "asyncio.create_subprocess_exec(\"git\", \"status\")",
        ];
        for call in calls {
            let source = format!("import asyncio, os\n{call}\n");
            let parsed = parse(&source);
            assert!(parsed.sites().is_empty(), "{call}");
            assert!(parsed.path_refs().is_empty(), "{call}");
        }
    }

    #[test]
    fn every_python_command_of_a_shell_string_is_read() {
        let source = "import os\nos.system(\"python -m a; python -m b && python -m c | tee x\")\n";
        assert_eq!(dynamic(source), vec!["a", "b", "c"]);
    }

    #[test]
    fn shell_string_with_a_module_and_a_script_gives_both() {
        let source = "import os\nos.system(\"python -m a && python tool.py\")\n";
        let parsed = parse(source);
        assert_eq!(dynamic(source), vec!["a"]);
        assert_eq!(parsed.path_refs().len(), 1);
    }

    #[test]
    fn quoted_module_name_loses_its_quotes() {
        let source = "import os\nos.system(\"python -m 'a.b' && python -m \\\"c\\\"\")\n";
        assert_eq!(dynamic(source), vec!["a.b", "c"]);
    }

    #[test]
    fn shell_with_a_command_string_is_scanned() {
        let sources = [
            "import subprocess\nsubprocess.run([\"sh\", \"-c\", \"python -m a.b.c\"])\n",
            "import subprocess\nsubprocess.run([\"/bin/bash\", \"-c\", \"cd x && python3 -m a.b.c\"])\n",
            "import subprocess\nsubprocess.run([\"bash\", \"-lc\", \"python -m a.b.c\"])\n",
            "import os\nos.system(\"sh -c 'python -m a.b.c'\")\n",
        ];
        for source in sources {
            assert_eq!(dynamic(source), vec!["a.b.c"], "{source}");
        }
    }

    #[test]
    fn shell_with_a_computed_command_string_is_a_site() {
        let source = "import subprocess\ndef f(cmd):\n    subprocess.run([\"sh\", \"-c\", cmd])\n";
        assert_eq!(subprocess_sites(source), 1);
    }

    #[test]
    fn shell_with_a_command_string_without_python_has_no_record() {
        let source = "import subprocess\nsubprocess.run([\"sh\", \"-c\", \"echo hi\"])\nsubprocess.run(\"git status; make\", shell=True)\n";
        let parsed = parse(source);
        assert!(parsed.sites().is_empty());
        assert!(parsed.path_refs().is_empty());
    }
}

mod python_other_importing_calls {
    use super::*;
    use soll_parser::python::{PythonBound, PythonPathAnchor, PythonPathKind};

    fn dynamic(source: &str) -> Vec<String> {
        parse(source)
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    fn computed_import_class(source: &str) -> Option<PythonSiteClass> {
        parse(source).site_class(PythonSiteKind::ComputedImport)
    }

    fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
        Some(PythonSiteClass::Param {
            function: function.to_string(),
            parameter: parameter.to_string(),
            prefix: None,
        })
    }

    #[test]
    fn find_spec_with_a_literal_name_is_a_dynamic_record() {
        let sources = [
            "import importlib.util\nimportlib.util.find_spec(\"a.b.c\")\n",
            "from importlib.util import find_spec\nfind_spec(\"a.b.c\")\n",
            "from importlib import util\nutil.find_spec(\"a.b.c\")\n",
        ];
        for source in sources {
            assert_eq!(dynamic(source), vec!["a.b.c"], "{source}");
        }
    }

    #[test]
    fn find_spec_with_a_relative_name_uses_the_package() {
        let source = "import importlib.util\nimportlib.util.find_spec(\".c\", package=\"a.b\")\n";
        assert_eq!(dynamic(source), vec!["a.b.c"]);
    }

    #[test]
    fn find_spec_with_a_computed_name_is_a_site() {
        let source =
            "import importlib.util\ndef f(name):\n    return importlib.util.find_spec(name)\n";
        assert_eq!(computed_import_class(source), param("f", "name"));
    }

    #[test]
    fn find_spec_of_another_object_is_not_an_import() {
        let parsed = parse("finder.find_spec(\"a.b\", None)\n");
        assert!(parsed.imports().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn resolve_name_with_a_colon_imports_the_module_before_it() {
        let source = "import pkgutil\npkgutil.resolve_name(\"a.b.c:f\")\n";
        assert_eq!(dynamic(source), vec!["a.b.c"]);
    }

    #[test]
    fn resolve_name_without_a_colon_imports_each_prefix() {
        let source = "from pkgutil import resolve_name\nresolve_name(\"a.b.c.f\")\n";
        assert_eq!(dynamic(source), vec!["a", "a.b", "a.b.c", "a.b.c.f"]);
    }

    #[test]
    fn resolve_name_with_a_computed_name_is_a_site() {
        let source =
            "import pkgutil\ndef f(name):\n    return pkgutil.resolve_name(\"a.\" + name)\n";
        assert_eq!(
            computed_import_class(source),
            Some(PythonSiteClass::Bounded(PythonBound::Prefix(
                "a.".to_string()
            )))
        );
    }

    #[test]
    fn resources_files_with_a_literal_package_is_a_dynamic_record() {
        let sources = [
            "import importlib.resources\nimportlib.resources.files(\"a.b\").joinpath(\"d.txt\").read_text()\n",
            "from importlib.resources import files\nfiles(\"a.b\")\n",
            "import importlib_resources\nimportlib_resources.files(\"a.b\")\n",
        ];
        for source in sources {
            assert_eq!(dynamic(source), vec!["a.b"], "{source}");
        }
    }

    #[test]
    fn resources_files_with_an_imported_module_needs_no_extra_record() {
        let source =
            "import pkg\nfrom importlib.resources import files\nfiles(pkg)\nfiles(__name__)\n";
        let parsed = parse(source);
        assert!(parsed.imports().iter().all(|i| !i.is_dynamic));
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn resources_files_with_a_name_from_a_from_import_is_a_site() {
        let sources = [
            "from importlib.resources import files\nfrom app.cfg import RES_PKG\nfiles(RES_PKG)\n",
            "from importlib.resources import files\nfrom app import sub\nfiles(sub)\n",
        ];
        for source in sources {
            assert_eq!(
                computed_import_class(source),
                Some(PythonSiteClass::Unbounded),
                "{source}"
            );
        }
    }

    #[test]
    fn resources_files_with_a_computed_package_is_a_site() {
        let source =
            "from importlib.resources import files\ndef f(package):\n    return files(package)\n";
        assert_eq!(computed_import_class(source), param("f", "package"));
    }

    #[test]
    fn local_function_named_files_is_not_an_import() {
        let parsed = parse("files(\"a.b\")\n");
        assert!(parsed.imports().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn source_file_loader_with_a_literal_path_is_a_reference() {
        let source = "from importlib.machinery import SourceFileLoader\nSourceFileLoader(\"m\", \"plugins/m.py\").load_module()\n";
        assert_eq!(
            parse(source).path_refs(),
            vec![(
                PythonPathKind::SpecFromFileLocation,
                PythonPathAnchor::Cwd,
                "plugins/m.py".to_string()
            )]
        );
    }

    #[test]
    fn source_file_loader_with_a_computed_path_is_a_computed_path_site() {
        let source = "import importlib.machinery\ndef f(path):\n    return importlib.machinery.SourceFileLoader(\"m\", path)\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ComputedPath),
            param("f", "path")
        );
    }

    #[test]
    fn entry_point_lookup_is_an_unbounded_computed_import_site() {
        let sources = [
            "from importlib.metadata import entry_points\nentry_points(group=\"g\")\n",
            "import importlib.metadata\nimportlib.metadata.entry_points()\n",
            "import importlib_metadata\nimportlib_metadata.entry_points(group=\"g\")\n",
            "import pkg_resources\npkg_resources.iter_entry_points(\"g\")\n",
        ];
        for source in sources {
            assert_eq!(
                computed_import_class(source),
                Some(PythonSiteClass::Unbounded),
                "{source}"
            );
        }
    }
}

mod python_pytest_plugins_string {
    use super::*;

    fn dynamic(source: &str) -> Vec<String> {
        parse(source)
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    #[test]
    fn comma_separated_string_names_each_plugin() {
        let source = "pytest_plugins = \"a.p1,b.p2\"\n";
        assert_eq!(dynamic(source), vec!["a.p1", "b.p2"]);
        assert!(parse(source)
            .imports()
            .iter()
            .all(|import| import.span_text == "pytest_plugins = \"a.p1,b.p2\""));
    }

    #[test]
    fn empty_entries_of_the_string_are_skipped() {
        assert_eq!(
            dynamic("pytest_plugins = \"a.p1,,b.p2,\"\n"),
            vec!["a.p1", "b.p2"]
        );
    }

    #[test]
    fn string_without_a_comma_is_one_plugin() {
        assert_eq!(dynamic("pytest_plugins = \"a.p1\"\n"), vec!["a.p1"]);
    }

    #[test]
    fn entries_of_a_list_are_not_split() {
        let source = "pytest_plugins = [\"a.p1\", \"b.p2,c.p3\"]\n";
        assert_eq!(dynamic(source), vec!["a.p1", "b.p2,c.p3"]);
    }
}
