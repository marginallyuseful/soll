//! String targets of mock and monkeypatch calls in the Python parser.

mod python_support;

use python_support::parse;
use soll_parser::python::PythonSiteKind;

fn target(target: &str, span_text: &str) -> (String, String) {
    (target.to_string(), span_text.to_string())
}

mod python_string_targets {
    use super::*;

    #[test]
    fn patch_with_literal_target_is_recorded_with_its_span() {
        let parsed = parse("from unittest.mock import patch\npatch(\"a.b.f\")\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.f", "\"a.b.f\"")]);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn mock_dot_patch_is_recorded() {
        let parsed = parse("from unittest import mock\nmock.patch(\"a.b.f\", return_value=1)\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.f", "\"a.b.f\"")]);
    }

    #[test]
    fn mocker_dot_patch_is_recorded() {
        let parsed = parse("def test_x(mocker):\n    mocker.patch(\"a.b.f\")\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.f", "\"a.b.f\"")]);
    }

    #[test]
    fn patch_receiver_alias_is_matched_by_the_last_attribute_names() {
        let parsed = parse(
            "import unittest.mock as um\num.patch(\"a.b.f\")\nunittest.mock.patch(\"c.d\")\n",
        );
        let targets: Vec<_> = parsed.string_targets().into_iter().map(|t| t.0).collect();
        assert_eq!(targets, vec!["a.b.f", "c.d"]);
    }

    #[test]
    fn aliased_patch_import_is_matched() {
        let parsed = parse("from unittest.mock import patch as p\np(\"a.b.f\")\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.f", "\"a.b.f\"")]);
    }

    #[test]
    fn patch_as_decorator_is_recorded() {
        let source = "@patch(\"a.b.f\")\ndef test_x(m):\n    pass\n";
        let parsed = parse(source);
        assert_eq!(parsed.string_targets(), vec![target("a.b.f", "\"a.b.f\"")]);
    }

    #[test]
    fn patch_dict_with_string_target_is_recorded() {
        let parsed = parse("patch.dict(\"a.b.TABLE\", {\"k\": 1})\n");
        assert_eq!(
            parsed.string_targets(),
            vec![target("a.b.TABLE", "\"a.b.TABLE\"")]
        );
    }

    #[test]
    fn mock_patch_dict_with_string_target_is_recorded() {
        let parsed = parse("mock.patch.dict(\"os.environ\", {\"K\": \"v\"})\n");
        assert_eq!(
            parsed.string_targets(),
            vec![target("os.environ", "\"os.environ\"")]
        );
    }

    #[test]
    fn patch_multiple_with_string_target_is_recorded() {
        let parsed = parse("patch.multiple(\"a.b\", f=1, g=2)\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b", "\"a.b\"")]);
    }

    #[test]
    fn monkeypatch_setattr_with_dotted_string_is_recorded() {
        let parsed = parse("def test_x(monkeypatch):\n    monkeypatch.setattr(\"a.b.C\", 1)\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.C", "\"a.b.C\"")]);
    }

    #[test]
    fn monkeypatch_delattr_with_dotted_string_is_recorded() {
        let parsed = parse("def test_x(monkeypatch):\n    monkeypatch.delattr(\"a.b.C\")\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.C", "\"a.b.C\"")]);
    }

    #[test]
    fn monkeypatch_receiver_alias_is_matched() {
        let parsed =
            parse("with pytest.MonkeyPatch.context() as m:\n    m.setattr(\"a.b.C\", 1)\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.C", "\"a.b.C\"")]);
    }

    #[test]
    fn module_names_with_a_dash_are_kept() {
        let parsed = parse("mock.patch(\"my-pkg.mod.f\")\n");
        assert_eq!(
            parsed.string_targets(),
            vec![target("my-pkg.mod.f", "\"my-pkg.mod.f\"")]
        );
    }

    #[test]
    fn target_held_in_a_constant_is_recorded() {
        let parsed = parse("TARGET = \"a.b.f\"\npatch(TARGET)\n");
        assert_eq!(parsed.string_targets(), vec![target("a.b.f", "TARGET")]);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn implicitly_concatenated_literal_is_one_target() {
        let parsed = parse("patch(\"a.b.\" \"f\")\n");
        assert_eq!(parsed.string_targets()[0].0, "a.b.f");
    }

    #[test]
    fn patch_object_is_not_a_string_target() {
        let parsed = parse("patch.object(mod, \"f\")\nmock.patch.object(mod, \"a.b\")\n");
        assert!(parsed.string_targets().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn monkeypatch_setattr_with_an_object_is_not_a_string_target() {
        let parsed = parse(
            "monkeypatch.setattr(mod, \"name\", 1)\nmonkeypatch.setattr(obj.attr, \"a.b\", 1)\n",
        );
        assert!(parsed.string_targets().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn builtin_setattr_is_not_a_string_target() {
        let parsed = parse("setattr(obj, \"a.b\", 1)\n");
        assert!(parsed.string_targets().is_empty());
    }

    #[test]
    fn monkeypatch_setattr_with_undotted_string_is_not_a_string_target() {
        let parsed = parse("monkeypatch.setattr(\"name\", 1)\n");
        assert!(parsed.string_targets().is_empty());
    }

    #[test]
    fn http_patch_call_is_neither_a_target_nor_a_site() {
        let parsed = parse("client.patch(url)\nrequests.patch(\"https://example.org/x\")\n");
        assert!(parsed.string_targets().is_empty());
        assert!(parsed.sites().is_empty());
    }
}

mod python_computed_targets {
    use super::*;

    #[test]
    fn patch_with_a_variable_target_is_a_computed_target_site() {
        let parsed = parse("def f(name):\n    patch(name)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget]);
        assert!(parsed.string_targets().is_empty());
    }

    #[test]
    fn mock_patch_with_an_f_string_target_is_a_computed_target_site() {
        let parsed = parse("mock.patch(f\"a.{name}\")\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget]);
    }

    #[test]
    fn mocker_patch_with_a_concatenated_target_is_a_computed_target_site() {
        let parsed = parse("mocker.patch(base + \".f\")\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget]);
    }

    #[test]
    fn patch_dict_with_an_object_is_not_a_site() {
        let parsed = parse("patch.dict(os.environ, {\"K\": \"v\"})\n");
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn patch_multiple_with_an_object_is_not_a_site() {
        let parsed = parse("patch.multiple(mod, f=1)\n");
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn monkeypatch_setattr_and_delattr_with_a_variable_target_are_computed_target_sites() {
        let parsed = parse("monkeypatch.setattr(target, 1)\nmonkeypatch.delattr(target)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget; 2]);
    }

    #[test]
    fn monkeypatch_setattr_with_an_f_string_target_is_a_computed_target_site() {
        let parsed = parse("monkeypatch.setattr(f\"{PKG}.mod.f\", value)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget]);
        assert!(parsed.string_targets().is_empty());
    }

    #[test]
    fn monkeypatch_with_an_object_target_is_not_a_site() {
        let source = "monkeypatch.setattr(mod, \"name\", 1)\nmonkeypatch.setattr(mod, \"name\", value=1)\nmonkeypatch.delattr(mod, \"name\")\n";
        let parsed = parse(source);
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn patch_dict_with_a_computed_string_target_is_a_computed_target_site() {
        let source = "patch.dict(f\"{PKG}.TABLE\", {})\npatch.dict(PREFIX + \".TABLE\", {})\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget; 2]);
    }

    #[test]
    fn patch_dict_with_a_name_bound_to_an_f_string_is_a_computed_target_site() {
        let parsed = parse("TARGET = f\"{PKG}.TABLE\"\npatch.dict(TARGET, {})\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget]);
    }

    #[test]
    fn patch_multiple_with_a_computed_string_target_is_a_computed_target_site() {
        let parsed = parse("patch.multiple(\"{}.mod\".format(PKG), a=1)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedTarget]);
    }

    #[test]
    fn computed_target_site_has_a_line_column_and_span() {
        let parsed = parse("x = 1\n  patch(name)\n");
        let sites = parsed
            .file
            .annotations
            .get(&soll_parser::python::PYTHON_SITES)
            .unwrap();
        assert_eq!(sites.len(), 1);
        assert_eq!((sites[0].line, sites[0].column), (2, 3));
        assert_eq!(parsed.text(sites[0].start, sites[0].end), "patch(name)");
    }
}

mod python_sys_modules_patches {
    use super::*;

    #[test]
    fn patch_dict_on_sys_modules_object_is_a_sys_modules_write() {
        let parsed = parse("import sys\npatch.dict(sys.modules, {\"x\": fake})\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysModulesWrite]);
    }

    #[test]
    fn patch_dict_on_sys_modules_string_is_a_target_and_a_sys_modules_write() {
        let parsed = parse("patch.dict(\"sys.modules\", {\"x\": fake})\n");
        assert_eq!(parsed.string_targets().len(), 1);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::SysModulesWrite]);
    }

    #[test]
    fn monkeypatch_setitem_on_sys_modules_is_a_sys_modules_write() {
        let parsed = parse("import sys\nmonkeypatch.setitem(sys.modules, \"x\", fake)\nmonkeypatch.delitem(sys.modules, \"y\")\n");
        assert_eq!(
            parsed.site_kinds(),
            vec![
                PythonSiteKind::SysModulesWrite,
                PythonSiteKind::SysModulesWrite
            ]
        );
    }

    #[test]
    fn monkeypatch_setitem_on_another_mapping_is_not_a_site() {
        let parsed = parse("monkeypatch.setitem(os.environ, \"K\", \"v\")\n");
        assert!(parsed.sites().is_empty());
    }
}

mod python_scoped_mocker_fixtures {
    use super::*;

    const FIXTURES: [&str; 4] = [
        "class_mocker",
        "module_mocker",
        "package_mocker",
        "session_mocker",
    ];

    #[test]
    fn patch_with_a_literal_target_is_recorded() {
        for fixture in FIXTURES {
            let source = format!("def test_x({fixture}):\n    {fixture}.patch(\"a.b.f\")\n");
            let targets: Vec<_> = parse(&source)
                .string_targets()
                .into_iter()
                .map(|t| t.0)
                .collect();
            assert_eq!(targets, vec!["a.b.f"], "{fixture}");
        }
    }

    #[test]
    fn patch_with_a_computed_target_is_a_computed_target_site() {
        for fixture in FIXTURES {
            let source = format!("def test_x({fixture}, name):\n    {fixture}.patch(name)\n");
            assert_eq!(
                parse(&source).site_kinds(),
                vec![PythonSiteKind::ComputedTarget],
                "{fixture}"
            );
        }
    }

    #[test]
    fn patch_dict_through_a_scoped_fixture_is_recorded() {
        let source =
            "def test_x(session_mocker):\n    session_mocker.patch.dict(\"a.b.TABLE\", {})\n";
        let targets: Vec<_> = parse(source)
            .string_targets()
            .into_iter()
            .map(|t| t.0)
            .collect();
        assert_eq!(targets, vec!["a.b.TABLE"]);
    }
}
