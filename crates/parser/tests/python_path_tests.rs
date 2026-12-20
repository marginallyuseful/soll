//! Path references and unresolved path sites in the Python parser.

mod python_support;

use python_support::{parse, parse_test_module, Parsed};
use soll_parser::python::{
    PythonPathAnchor, PythonPathBase, PythonPathKind, PythonSiteClass, PythonSiteKind,
    PYTHON_PROGRAMS,
};

use PythonPathAnchor::{Cwd, FileDir};
use PythonPathKind::{FileRead, Runpy, SpecFromFileLocation, Subprocess, SysPathInsert};

fn programs(parsed: &Parsed) -> Vec<(String, String)> {
    parsed
        .file
        .annotations
        .get(&PYTHON_PROGRAMS)
        .unwrap_or_default()
        .into_iter()
        .map(|word| (word.value, parsed.text(word.start, word.end).to_string()))
        .collect()
}

fn reference(
    kind: PythonPathKind,
    anchor: PythonPathAnchor,
    path: &str,
) -> (PythonPathKind, PythonPathAnchor, String) {
    (kind, anchor, path.to_string())
}

mod python_path_evaluation {
    use super::*;

    #[test]
    fn plain_literal_is_relative_to_the_working_directory() {
        let parsed = parse("open(\"data/x.json\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, Cwd, "data/x.json")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn literal_path_is_normalised() {
        let parsed = parse("open(\"./data//x/../y.json\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, Cwd, "data/y.json")]
        );
    }

    #[test]
    fn path_dunder_file_parent_join_is_relative_to_the_file_directory() {
        let parsed = parse(
            "from pathlib import Path\nopen(Path(__file__).parent / \"data\" / \"a.json\")\n",
        );
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "data/a.json")]
        );
    }

    #[test]
    fn os_path_join_of_dirname_is_relative_to_the_file_directory() {
        let source =
            "import os\nopen(os.path.join(os.path.dirname(__file__), \"data\", \"a.json\"))\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "data/a.json")]
        );
    }

    #[test]
    fn os_path_dirname_of_abspath_is_the_file_directory() {
        let source = "import os\nHERE = os.path.dirname(os.path.abspath(__file__))\nopen(os.path.join(HERE, \"a.json\"))\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "a.json")]
        );
    }

    #[test]
    fn resolve_keeps_the_path() {
        let parsed = parse("open(Path(__file__).resolve().parent / \"a.json\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "a.json")]
        );
    }

    #[test]
    fn parents_index_goes_up_the_directory_chain() {
        let parsed = parse("open(Path(__file__).parents[1] / \"data\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "../data")]
        );
    }

    #[test]
    fn parent_of_parent_goes_up_one_directory() {
        let parsed = parse("open(Path(__file__).parent.parent / \"data\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "../data")]
        );
    }

    #[test]
    fn joinpath_with_literal_parts_is_evaluable() {
        let parsed = parse("open(Path(__file__).parent.joinpath(\"data\", \"a.json\"))\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "data/a.json")]
        );
    }

    #[test]
    fn path_constructor_with_literal_parts_is_evaluable() {
        let parsed = parse("open(Path(\"tests\", \"data\") / \"a.json\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, Cwd, "tests/data/a.json")]
        );
    }

    #[test]
    fn dunder_file_alone_is_the_file_itself() {
        let parsed = parse("open(__file__)\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "mod.py")]
        );
    }

    #[test]
    fn str_wrapper_keeps_the_path() {
        let parsed = parse("open(str(Path(__file__).parent / \"a.json\"))\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "a.json")]
        );
    }

    #[test]
    fn module_level_constant_is_evaluable() {
        let source = "DATA = Path(__file__).parent / \"data\"\n\ndef load():\n    return open(DATA / \"a.json\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "data/a.json")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn function_local_assignment_is_evaluable() {
        let source =
            "def load():\n    base = Path(__file__).parent\n    return open(base / \"a.json\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "a.json")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn chain_of_single_assignments_is_evaluable() {
        let source =
            "BASE = Path(__file__).parent\nDATA = BASE / \"data\"\nopen(DATA / \"a.json\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "data/a.json")]
        );
    }

    #[test]
    fn name_with_two_assignments_is_not_evaluable() {
        let source = "p = \"a.json\"\np = \"b.json\"\nopen(p)\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }

    #[test]
    fn name_rebound_by_a_global_statement_is_not_evaluable() {
        let source =
            "p = \"a.json\"\n\ndef set_it():\n    global p\n    p = \"b.json\"\n\nopen(p)\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }

    #[test]
    fn local_binding_shadows_the_module_constant() {
        let source = "DATA = \"a.json\"\n\ndef load(DATA):\n    return open(DATA)\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }

    #[test]
    fn absolute_literal_is_not_a_repository_path() {
        let parsed = parse("open(\"/etc/hosts\")\n");
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }
}

mod python_temporary_paths {
    use super::*;

    #[test]
    fn tmp_path_derived_path_is_neither_reference_nor_site() {
        let source = "def test_x(tmp_path):\n    f = tmp_path / \"a.txt\"\n    f.write_text(\"x\")\n    open(f)\n    f.read_text()\n";
        let parsed = parse_test_module(source);
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn tmpdir_derived_path_is_neither_reference_nor_site() {
        let parsed = parse_test_module(
            "def test_x(tmpdir):\n    open(os.path.join(str(tmpdir), \"a.txt\"))\n",
        );
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn tmp_path_factory_derived_path_is_neither_reference_nor_site() {
        let source = "def test_x(tmp_path_factory):\n    d = tmp_path_factory.mktemp(\"d\")\n    open(d / \"a\")\n";
        let parsed = parse_test_module(source);
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn tmpdir_factory_derived_path_is_neither_reference_nor_site() {
        let source = "def test_x(tmpdir_factory):\n    d = tmpdir_factory.mktemp(\"d\")\n    open(str(d.join(\"a\")))\n";
        let parsed = parse_test_module(source);
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn tempfile_derived_path_is_neither_reference_nor_site() {
        let source = "import tempfile\ndef f():\n    d = tempfile.mkdtemp()\n    open(os.path.join(d, \"a\"))\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn with_temporary_directory_target_is_neither_reference_nor_site() {
        let source = "import tempfile\nwith tempfile.TemporaryDirectory() as d:\n    open(Path(d) / \"a\")\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn sys_path_insert_of_a_tmp_path_is_neither_reference_nor_site() {
        let parsed =
            parse_test_module("def test_x(tmp_path):\n    sys.path.insert(0, str(tmp_path))\n");
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn plain_parameter_is_not_a_temporary_path() {
        let parsed = parse("def read(path):\n    return open(path)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }
}

mod python_reader_calls {
    use super::*;

    #[test]
    fn io_open_and_os_open_are_readers() {
        let source = "import io, os\nio.open(\"a.txt\")\nos.open(\"b.txt\", os.O_RDONLY)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![
                reference(FileRead, Cwd, "a.txt"),
                reference(FileRead, Cwd, "b.txt")
            ]
        );
    }

    #[test]
    fn path_open_read_text_and_read_bytes_are_readers() {
        let source = "Path(\"a\").open()\nPath(\"b\").read_text()\n(Path(__file__).parent / \"c\").read_bytes()\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![
                reference(FileRead, Cwd, "a"),
                reference(FileRead, Cwd, "b"),
                reference(FileRead, FileDir, "c"),
            ]
        );
    }

    #[test]
    fn json_load_of_open_records_the_open_path_once() {
        let parsed = parse("import json\njson.load(open(\"a.json\"))\n");
        assert_eq!(parsed.path_refs(), vec![reference(FileRead, Cwd, "a.json")]);
    }

    #[test]
    fn yaml_safe_load_of_open_records_the_open_path_once() {
        let parsed = parse("import yaml\nyaml.safe_load(open(\"a.yaml\"))\n");
        assert_eq!(parsed.path_refs(), vec![reference(FileRead, Cwd, "a.yaml")]);
    }

    #[test]
    fn numpy_load_and_pandas_read_csv_are_readers() {
        let source =
            "import numpy as np\nimport pandas as pd\nnp.load(\"a.npy\")\npd.read_csv(\"b.csv\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![
                reference(FileRead, Cwd, "a.npy"),
                reference(FileRead, Cwd, "b.csv")
            ]
        );
    }

    #[test]
    fn other_load_calls_are_not_readers() {
        let parsed = parse("import json\njson.load(fp)\nmodel.load(path)\n");
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn open_method_on_an_unknown_receiver_is_not_a_reader() {
        let parsed = parse("def f(archive, name):\n    return archive.open(name)\n");
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn unresolved_open_is_a_reader_unresolved_site_with_a_param_class() {
        let parsed = parse("def read(path):\n    return open(path)\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ReaderUnresolved),
            Some(PythonSiteClass::Param {
                function: "read".to_string(),
                parameter: "path".to_string(),
                prefix: None,
            })
        );
    }

    #[test]
    fn unresolved_open_without_a_parameter_is_unbounded() {
        let parsed = parse("import os\nopen(os.environ[\"CONFIG\"])\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::ReaderUnresolved),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn parameter_is_found_through_a_local_assignment_and_a_path_operator() {
        let source =
            "def read(name):\n    p = Path(__file__).parent / name\n    return p.read_text()\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ReaderUnresolved),
            Some(PythonSiteClass::Param {
                function: "read".to_string(),
                parameter: "name".to_string(),
                prefix: Some(PythonPathBase {
                    anchor: FileDir,
                    path: ".".to_string(),
                }),
            })
        );
    }

    #[test]
    fn unresolved_path_open_read_text_and_read_bytes_are_sites() {
        let source = "def f(p):\n    Path(p).open()\n    Path(p).read_text()\n    (Path(p) / \"x\").read_bytes()\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::ReaderUnresolved; 3]
        );
    }

    #[test]
    fn unresolved_io_open_and_os_open_are_sites() {
        let source = "import io, os\ndef f(p):\n    io.open(p)\n    os.open(p, 0)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::ReaderUnresolved; 2]
        );
    }

    #[test]
    fn unresolved_numpy_load_is_a_site() {
        let parsed = parse("import numpy as np\ndef f(p):\n    np.load(p)\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }

    #[test]
    fn reader_site_has_the_span_of_the_call() {
        let parsed = parse("def f(p):\n    return open(p)\n");
        let sites = parsed
            .file
            .annotations
            .get(&soll_parser::python::PYTHON_SITES)
            .unwrap();
        assert_eq!(parsed.text(sites[0].start, sites[0].end), "open(p)");
        assert_eq!((sites[0].line, sites[0].column), (2, 12));
    }
}

mod python_script_and_loader_paths {
    use super::*;

    #[test]
    fn spec_from_file_location_with_evaluable_path_is_a_reference() {
        let source = "import importlib.util\nspec = importlib.util.spec_from_file_location(\"m\", Path(__file__).parent / \"m.py\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(SpecFromFileLocation, FileDir, "m.py")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn spec_from_file_location_with_computed_path_is_a_computed_path_site() {
        let source = "def load(path):\n    return spec_from_file_location(\"m\", path)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedPath),
            Some(PythonSiteClass::Param {
                function: "load".to_string(),
                parameter: "path".to_string(),
                prefix: None,
            })
        );
    }

    #[test]
    fn run_path_with_evaluable_path_is_a_runpy_reference() {
        let parsed = parse("import runpy\nrunpy.run_path(\"scripts/tool.py\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Runpy, Cwd, "scripts/tool.py")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn renamed_run_path_is_matched() {
        let parsed =
            parse("from runpy import run_path as run_script\nrun_script(\"scripts/tool.py\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Runpy, Cwd, "scripts/tool.py")]
        );
    }

    #[test]
    fn renamed_pathlib_path_is_evaluable() {
        let parsed =
            parse("from pathlib import Path as P\nopen(P(__file__).parent / \"a.json\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, FileDir, "a.json")]
        );
    }

    #[test]
    fn run_path_with_computed_path_is_a_computed_path_site() {
        let parsed = parse("import runpy, os\nrunpy.run_path(os.environ[\"X\"])\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedPath]);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedPath),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn run_module_with_computed_name_is_a_computed_main_module_site() {
        let parsed = parse("import runpy\ndef f(name):\n    runpy.run_module(name)\n");
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::ComputedMainModule]
        );
    }

    #[test]
    fn exec_of_an_evaluable_file_read_is_a_file_read_reference_only() {
        let parsed = parse("exec(open(\"setup_env.py\").read())\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(FileRead, Cwd, "setup_env.py")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn exec_of_a_computed_file_read_is_one_computed_path_site() {
        let parsed = parse("def f(path):\n    exec(open(path).read())\n");
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedPath]);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedPath),
            Some(PythonSiteClass::Param {
                function: "f".to_string(),
                parameter: "path".to_string(),
                prefix: None,
            })
        );
    }

    fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
        Some(PythonSiteClass::Param {
            function: function.to_string(),
            parameter: parameter.to_string(),
            prefix: None,
        })
    }

    #[test]
    fn exec_of_a_computed_file_read_through_a_with_block_is_one_computed_path_site() {
        let source = "def load(p):\n    with open(p) as f:\n        exec(f.read())\n";
        let parsed = parse(source);
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ComputedPath]);
        assert_eq!(
            parsed.site_class(PythonSiteKind::ComputedPath),
            param("load", "p")
        );
    }

    #[test]
    fn exec_of_a_compiled_computed_file_read_is_one_computed_path_site() {
        let sources = [
            "def load(p, ns):\n    with open(p) as f:\n        exec(compile(f.read(), p, \"exec\"), ns)\n",
            "def load(p, ns):\n    exec(compile(open(p).read(), p, \"exec\"), ns)\n",
            "def load(p, ns):\n    exec(compile(Path(p).read_text(), p, \"exec\"), ns)\n",
        ];
        for source in sources {
            let parsed = parse(source);
            assert_eq!(
                parsed.site_kinds(),
                vec![PythonSiteKind::ComputedPath],
                "{source}"
            );
            assert_eq!(
                parsed.site_class(PythonSiteKind::ComputedPath),
                param("load", "p"),
                "{source}"
            );
        }
    }

    #[test]
    fn exec_of_an_evaluable_file_read_through_a_with_block_is_a_file_read_reference_only() {
        let sources = [
            "with open(\"conf.py\") as f:\n    exec(f.read())\n",
            "with open(\"conf.py\") as f:\n    exec(compile(f.read(), \"conf.py\", \"exec\"))\n",
            "exec(compile(open(\"conf.py\").read(), \"conf.py\", \"exec\"))\n",
        ];
        for source in sources {
            let parsed = parse(source);
            assert_eq!(
                parsed.path_refs(),
                vec![reference(FileRead, Cwd, "conf.py")],
                "{source}"
            );
            assert!(parsed.sites().is_empty(), "{source}");
        }
    }

    #[test]
    fn exec_of_a_read_from_a_name_that_is_not_an_opened_file_is_an_exec_site() {
        let source = "def load(f):\n    exec(f.read())\n";
        assert_eq!(parse(source).site_kinds(), vec![PythonSiteKind::ExecOrEval]);
    }

    #[test]
    fn exec_of_a_compile_of_a_literal_keeps_the_embedded_imports() {
        let parsed = parse("exec(compile(\"import a.b\", \"<s>\", \"exec\"))\n");
        let dynamic: Vec<_> = parsed
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect();
        assert_eq!(dynamic, vec!["a.b"]);
    }

    #[test]
    fn sys_path_insert_with_evaluable_value_is_a_reference() {
        let source = "import sys, os\nsys.path.insert(0, os.path.join(os.path.dirname(__file__), \"..\", \"devtools\"))\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(SysPathInsert, FileDir, "../devtools")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn sys_path_append_with_evaluable_value_is_a_reference() {
        let parsed = parse("import sys\nsys.path.append(str(Path(__file__).parent))\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(SysPathInsert, FileDir, ".")]
        );
    }

    #[test]
    fn subprocess_script_with_evaluable_path_is_a_subprocess_reference() {
        let source = "import subprocess, sys\nsubprocess.run([sys.executable, str(Path(__file__).parent / \"tool.py\"), \"--x\"])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Subprocess, FileDir, "tool.py")]
        );
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn subprocess_with_a_literal_python_command_string_is_a_subprocess_reference() {
        let parsed = parse("import os\nos.system(\"python scripts/tool.py --x\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Subprocess, Cwd, "scripts/tool.py")]
        );
    }

    #[test]
    fn subprocess_script_held_in_a_constant_is_a_reference() {
        let source = "import subprocess, sys\nSCRIPT = Path(__file__).parent / \"tool.py\"\nsubprocess.check_output([sys.executable, str(SCRIPT)])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Subprocess, FileDir, "tool.py")]
        );
    }

    #[test]
    fn subprocess_with_a_command_held_in_a_variable_is_followed() {
        let source =
            "import subprocess, sys\ncmd = [sys.executable, \"tool.py\"]\nsubprocess.call(cmd)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Subprocess, Cwd, "tool.py")]
        );
    }

    #[test]
    fn subprocess_python_option_before_the_script_is_skipped() {
        let source = "import subprocess\nsubprocess.Popen([\"python\", \"-u\", \"-W\", \"error\", \"tool.py\"])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Subprocess, Cwd, "tool.py")]
        );
    }

    #[test]
    fn subprocess_via_a_module_alias_is_matched() {
        let source = "import subprocess as sp\nimport sys\nsp.run([sys.executable, \"tool.py\"])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Subprocess, Cwd, "tool.py")]
        );
    }

    #[test]
    fn subprocess_via_a_from_import_is_matched() {
        let source = "from subprocess import run\nimport sys\nrun([sys.executable, \"tool.py\"])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![reference(Subprocess, Cwd, "tool.py")]
        );
    }

    #[test]
    fn subprocess_without_python_in_the_command_is_not_recorded() {
        let parsed = parse("import subprocess\nsubprocess.run([\"git\", \"status\"])\n");
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn subprocess_with_a_computed_script_is_a_site_with_a_param_class() {
        let source = "import subprocess, sys\ndef run_tool(script):\n    subprocess.run([sys.executable, script])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::SubprocessUnresolved),
            Some(PythonSiteClass::Param {
                function: "run_tool".to_string(),
                parameter: "script".to_string(),
                prefix: None,
            })
        );
    }

    #[test]
    fn subprocess_with_an_unbounded_script_is_an_unbounded_site() {
        let source =
            "import subprocess, sys, os\nsubprocess.run([sys.executable, os.environ[\"TOOL\"]])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_class(PythonSiteKind::SubprocessUnresolved),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn subprocess_with_an_f_string_python_command_is_a_site() {
        let source = "import os\ndef f(script):\n    os.system(f\"python {script}\")\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::SubprocessUnresolved]
        );
    }

    #[test]
    fn subprocess_python_dash_c_is_a_subprocess_unresolved_site() {
        let source =
            "import subprocess, sys\nsubprocess.run([sys.executable, \"-c\", \"import a\"])\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::SubprocessUnresolved]
        );
    }

    #[test]
    fn subprocess_python_dash_m_with_computed_module_is_a_site() {
        let source = "import subprocess, sys\ndef f(mod):\n    subprocess.run([sys.executable, \"-m\", mod])\n";
        let parsed = parse(source);
        assert!(parsed.imports().iter().all(|i| !i.is_dynamic));
        assert_eq!(
            parsed.site_kinds(),
            vec![PythonSiteKind::ComputedMainModule]
        );
    }
}

mod python_opaque_subprocess_calls {
    use super::*;

    fn param_class(function: &str, parameter: &str) -> Option<PythonSiteClass> {
        Some(PythonSiteClass::Param {
            function: function.to_string(),
            parameter: parameter.to_string(),
            prefix: None,
        })
    }

    #[test]
    fn parameter_as_the_command_is_a_site_with_a_param_class() {
        let source = "import subprocess\ndef run_it(cmd):\n    subprocess.run(cmd)\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::SubprocessUnresolved),
            param_class("run_it", "cmd")
        );
    }

    #[test]
    fn unbound_name_as_the_command_is_an_unbounded_site() {
        let parsed = parse("import subprocess\nsubprocess.run(cmd)\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::SubprocessUnresolved),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn name_bound_to_a_computed_value_is_an_unbounded_site() {
        let source = "import subprocess\ncmd = build_command()\nsubprocess.check_output(cmd)\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::SubprocessUnresolved),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn every_subprocess_entry_point_reports_an_opaque_command() {
        let calls = [
            "subprocess.run(cmd)",
            "subprocess.call(cmd)",
            "subprocess.check_call(cmd)",
            "subprocess.check_output(cmd)",
            "subprocess.Popen(cmd)",
            "os.system(cmd)",
        ];
        for call in calls {
            let source = format!("import os, subprocess\ndef f(cmd):\n    {call}\n");
            assert_eq!(
                parse(&source).site_kinds(),
                vec![PythonSiteKind::SubprocessUnresolved],
                "{call}"
            );
        }
    }

    #[test]
    fn command_given_as_a_keyword_is_checked() {
        let source = "import subprocess\ndef f(cmd):\n    subprocess.run(args=cmd)\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::SubprocessUnresolved),
            param_class("f", "cmd")
        );
    }

    #[test]
    fn literal_program_other_than_python_has_no_record() {
        let sources = [
            "import subprocess\nsubprocess.run([\"git\", \"status\"])\n",
            "import os\nos.system(\"make test\")\n",
            "import subprocess\ncmd = [\"git\", \"log\"]\nsubprocess.run(cmd)\n",
        ];
        for source in sources {
            let parsed = parse(source);
            assert!(parsed.sites().is_empty(), "{source}");
            assert!(parsed.path_refs().is_empty(), "{source}");
            assert!(parsed.imports().iter().all(|i| !i.is_dynamic), "{source}");
        }
    }

    #[test]
    fn program_given_as_a_parameter_is_a_site_with_a_param_class() {
        let source = "import subprocess\ndef f(tool):\n    subprocess.run([tool, \"--x\"])\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::SubprocessUnresolved),
            param_class("f", "tool")
        );
    }

    #[test]
    fn splat_as_the_first_argument_is_an_unbounded_site() {
        let parsed = parse("import subprocess\nsubprocess.run(*cmd)\n");
        assert_eq!(
            parsed.site_class(PythonSiteKind::SubprocessUnresolved),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn f_string_without_a_literal_prefix_is_a_site_with_a_param_class() {
        let source = "import os\ndef f(python):\n    os.system(f\"{python} tool.py\")\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::SubprocessUnresolved),
            param_class("f", "python")
        );
    }
}

mod python_module_file_paths {
    use super::*;

    fn module_file(module: &str) -> PythonPathAnchor {
        PythonPathAnchor::ModuleFile(module.to_string())
    }

    fn imported_name_file(module: &str) -> PythonPathAnchor {
        PythonPathAnchor::ImportedNameFile(module.to_string())
    }

    fn only_reference(source: &str) -> (PythonPathKind, PythonPathAnchor, String) {
        let references = parse(source).path_refs();
        assert_eq!(references.len(), 1, "{source}: {references:?}");
        references.into_iter().next().unwrap()
    }

    #[test]
    fn path_of_the_file_of_a_from_imported_module_is_anchored_at_that_module() {
        let source = "from pkg import mod\nopen(Path(mod.__file__))\n";
        assert_eq!(
            only_reference(source),
            (FileRead, imported_name_file("pkg.mod"), ".".to_string())
        );
    }

    #[test]
    fn dirname_of_the_module_file_is_the_directory_of_that_file() {
        let source = "import os\nfrom pkg import mod\nopen(os.path.dirname(mod.__file__))\n";
        assert_eq!(
            only_reference(source),
            (FileRead, imported_name_file("pkg.mod"), "..".to_string())
        );
    }

    #[test]
    fn aliased_import_gives_the_full_module_name() {
        let source = "import pkg.mod as m\nopen(m.__file__)\n";
        assert_eq!(
            only_reference(source),
            (FileRead, module_file("pkg.mod"), ".".to_string())
        );
    }

    #[test]
    fn dotted_attribute_chain_after_a_plain_import_gives_the_full_module_name() {
        let source = "import pkg.mod\nopen(pkg.mod.__file__)\n";
        assert_eq!(
            only_reference(source),
            (FileRead, module_file("pkg.mod"), ".".to_string())
        );
    }

    #[test]
    fn forms_built_on_the_module_file_keep_the_anchor() {
        let source = "import pkg\nopen(Path(pkg.__file__).parent / \"data\" / \"a.json\")\n";
        assert_eq!(
            only_reference(source),
            (FileRead, module_file("pkg"), "../data/a.json".to_string())
        );
    }

    #[test]
    fn os_path_join_of_the_module_directory_keeps_the_anchor() {
        let source = "import os\nimport pkg\nopen(os.path.join(os.path.dirname(os.path.abspath(pkg.__file__)), \"data\", \"a.json\"))\n";
        assert_eq!(
            only_reference(source),
            (FileRead, module_file("pkg"), "../data/a.json".to_string())
        );
    }

    #[test]
    fn module_file_in_a_sys_path_insert_is_a_reference() {
        let source =
            "import os, sys\nimport pkg\nsys.path.insert(0, os.path.dirname(pkg.__file__))\n";
        assert_eq!(
            only_reference(source),
            (SysPathInsert, module_file("pkg"), "..".to_string())
        );
    }

    #[test]
    fn module_file_held_in_a_constant_is_followed() {
        let source = "import pkg\nDATA = Path(pkg.__file__).parent / \"data\"\ndef load():\n    return open(DATA / \"a.json\")\n";
        assert_eq!(
            only_reference(source),
            (FileRead, module_file("pkg"), "../data/a.json".to_string())
        );
    }

    #[test]
    fn import_inside_a_function_binds_the_module() {
        let source = "def load():\n    from pkg import mod\n    return open(mod.__file__)\n";
        assert_eq!(
            only_reference(source),
            (FileRead, imported_name_file("pkg.mod"), ".".to_string())
        );
    }

    #[test]
    fn relative_import_keeps_the_leading_dots_in_the_module_name() {
        let cases = [
            ("from . import mod", ".mod"),
            ("from .a import mod", ".a.mod"),
            ("from .. import mod", "..mod"),
        ];
        for (import, module) in cases {
            let source = format!("{import}\nopen(mod.__file__)\n");
            assert_eq!(
                only_reference(&source),
                (FileRead, imported_name_file(module), ".".to_string()),
                "{import}"
            );
        }
    }

    #[test]
    fn attribute_chain_after_a_from_import_keeps_the_flagged_anchor() {
        let source = "from pkg import d\nopen(d.sub.__file__)\n";
        assert_eq!(
            only_reference(source),
            (FileRead, imported_name_file("pkg.d.sub"), ".".to_string())
        );
    }

    #[test]
    fn plain_import_and_aliased_import_keep_the_module_anchor() {
        let sources = [
            "import pkg.d\nopen(pkg.d.__file__)\n",
            "import pkg.d as d\nopen(d.__file__)\n",
        ];
        for source in sources {
            assert_eq!(
                only_reference(source),
                (FileRead, module_file("pkg.d"), ".".to_string()),
                "{source}"
            );
        }
    }

    #[test]
    fn names_that_a_match_pattern_reads_keep_their_import_binding() {
        let sources = [
            "import pkg\nmatch v:\n    case pkg.K:\n        pass\nopen(pkg.__file__)\n",
            "import pkg\nmatch v:\n    case pkg.K(x=1):\n        pass\nopen(pkg.__file__)\n",
            "import pkg\nmatch v:\n    case pkg():\n        pass\nopen(pkg.__file__)\n",
            "import pkg\nmatch v:\n    case Cls(pkg=1):\n        pass\nopen(pkg.__file__)\n",
            "import pkg\nmatch v:\n    case {pkg.K: 1}:\n        pass\nopen(pkg.__file__)\n",
        ];
        for source in sources {
            assert_eq!(
                only_reference(source),
                (FileRead, module_file("pkg"), ".".to_string()),
                "{source}"
            );
        }
    }

    #[test]
    fn module_directory_constant_survives_a_match_on_one_of_its_attributes() {
        let source = "import os\nimport pkg\nmatch v:\n    case pkg.K:\n        pass\nD = os.path.dirname(pkg.__file__)\nopen(os.path.join(D, \"a.json\"))\n";
        assert_eq!(
            only_reference(source),
            (FileRead, module_file("pkg"), "../a.json".to_string())
        );
    }

    #[test]
    fn match_capture_named_like_an_import_hides_the_module() {
        let sources = [
            "import pkg\nmatch v:\n    case [pkg]:\n        pass\nopen(pkg.__file__)\n",
            "import pkg\nmatch v:\n    case [1, *pkg]:\n        pass\nopen(pkg.__file__)\n",
            "import pkg\nmatch v:\n    case {\"k\": 1, **pkg}:\n        pass\nopen(pkg.__file__)\n",
            "import pkg\nmatch v:\n    case str() as pkg:\n        pass\nopen(pkg.__file__)\n",
        ];
        for source in sources {
            let parsed = parse(source);
            assert!(parsed.path_refs().is_empty(), "{source}");
            assert_eq!(
                parsed.site_kinds(),
                vec![PythonSiteKind::ReaderUnresolved],
                "{source}"
            );
        }
    }

    #[test]
    fn parameter_named_like_an_import_is_not_a_module() {
        let source = "import mod\ndef load(mod):\n    return open(mod.__file__)\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert_eq!(
            parsed.site_class(PythonSiteKind::ReaderUnresolved),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn import_name_that_the_file_assigns_again_is_not_a_module() {
        let source = "import mod\nmod = pick()\nopen(mod.__file__)\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }

    #[test]
    fn name_without_an_import_is_not_a_module() {
        let parsed = parse("open(mod.__file__)\n");
        assert!(parsed.path_refs().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }

    #[test]
    fn attribute_other_than_file_of_an_imported_module_is_not_a_path() {
        let parsed = parse("import pkg\nopen(pkg.DATA_DIR)\n");
        assert!(parsed.path_refs().is_empty());
        assert_eq!(parsed.site_kinds(), vec![PythonSiteKind::ReaderUnresolved]);
    }
}

mod python_directory_and_archive_readers {
    use super::*;

    fn only_reference(source: &str) -> (PythonPathKind, PythonPathAnchor, String) {
        let parsed = parse(source);
        let references = parsed.path_refs();
        assert_eq!(references.len(), 1, "{source}: {references:?}");
        assert!(parsed.sites().is_empty(), "{source}");
        references.into_iter().next().unwrap()
    }

    fn param_site(source: &str, function: &str, parameter: &str) {
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ReaderUnresolved),
            Some(PythonSiteClass::Param {
                function: function.to_string(),
                parameter: parameter.to_string(),
                prefix: None,
            }),
            "{source}"
        );
    }

    #[test]
    fn glob_of_a_parametrized_directory_is_a_directory_reference() {
        let source = "@pytest.mark.parametrize(\"c\", sorted((Path(__file__).parent / \"cases\").glob(\"*.json\")))\ndef test_it(c):\n    pass\n";
        assert_eq!(
            only_reference(source),
            (FileRead, FileDir, "cases".to_string())
        );
    }

    #[test]
    fn rglob_iterdir_and_glob_on_a_path_are_directory_references() {
        let cases = [
            ("Path(__file__).parent.rglob(\"*.py\")", FileDir, "."),
            ("(Path(__file__).parent / \"d\").iterdir()", FileDir, "d"),
            ("Path(\"tests/data\").glob(\"*\")", Cwd, "tests/data"),
        ];
        for (call, anchor, path) in cases {
            let source = format!("list({call})\n");
            assert_eq!(
                only_reference(&source),
                (FileRead, anchor, path.to_string()),
                "{call}"
            );
        }
    }

    #[test]
    fn glob_on_an_unresolved_path_is_a_site_and_on_an_unknown_object_is_not() {
        param_site(
            "def f(d):\n    return list(Path(d).glob(\"*.json\"))\n",
            "f",
            "d",
        );
        let parsed = parse("def f(d):\n    return list(d.glob(\"*.json\"))\n");
        assert!(parsed.sites().is_empty());
        let temporary = parse("def test_x(tmp_path):\n    list(tmp_path.glob(\"*\"))\n");
        assert!(temporary.sites().is_empty());
        assert!(temporary.path_refs().is_empty());
    }

    #[test]
    fn glob_module_functions_give_the_directory_of_the_pattern() {
        let cases = [
            ("import glob\nglob.glob(\"data/*.json\")\n", Cwd, "data"),
            ("import glob\nglob.glob(\"*.json\")\n", Cwd, "."),
            ("import glob\nglob.iglob(\"a/b/**/*.py\", recursive=True)\n", Cwd, "a/b"),
            ("from glob import glob\nglob(\"data/*\")\n", Cwd, "data"),
            (
                "import glob, os\nglob.glob(os.path.join(os.path.dirname(__file__), \"cases\", \"*.json\"))\n",
                FileDir,
                "cases",
            ),
        ];
        for (source, anchor, path) in cases {
            assert_eq!(
                only_reference(source),
                (FileRead, anchor, path.to_string()),
                "{source}"
            );
        }
    }

    #[test]
    fn glob_with_a_computed_pattern_is_a_site() {
        param_site(
            "import glob\ndef f(pattern):\n    return glob.glob(pattern)\n",
            "f",
            "pattern",
        );
    }

    #[test]
    fn listdir_scandir_and_walk_give_the_directory() {
        let cases = [
            ("import os\nos.listdir(\"data\")\n", Cwd, "data"),
            ("import os\nos.listdir()\n", Cwd, "."),
            ("import os\nos.scandir(\"data\")\n", Cwd, "data"),
            (
                "import os\nos.walk(Path(__file__).parent / \"d\")\n",
                FileDir,
                "d",
            ),
        ];
        for (source, anchor, path) in cases {
            assert_eq!(
                only_reference(source),
                (FileRead, anchor, path.to_string()),
                "{source}"
            );
        }
    }

    #[test]
    fn listdir_with_a_computed_directory_is_a_site() {
        param_site(
            "import os\ndef f(top):\n    return os.walk(top)\n",
            "f",
            "top",
        );
        param_site(
            "import os\ndef f(top):\n    return os.listdir(top)\n",
            "f",
            "top",
        );
    }

    #[test]
    fn archive_and_image_openers_give_the_path() {
        let cases = [
            (
                "import gzip\ngzip.open(Path(__file__).parent / \"d.gz\")\n",
                FileDir,
                "d.gz",
            ),
            ("import gzip\ngzip.open(\"d.gz\")\n", Cwd, "d.gz"),
            ("import bz2\nbz2.open(\"d.bz2\")\n", Cwd, "d.bz2"),
            (
                "import codecs\ncodecs.open(\"a.txt\", \"r\", \"utf-8\")\n",
                Cwd,
                "a.txt",
            ),
            ("import tarfile\ntarfile.open(\"x.tar\")\n", Cwd, "x.tar"),
            ("import zipfile\nzipfile.ZipFile(\"x.zip\")\n", Cwd, "x.zip"),
            (
                "from PIL import Image\nImage.open(\"img/a.png\")\n",
                Cwd,
                "img/a.png",
            ),
        ];
        for (source, anchor, path) in cases {
            assert_eq!(
                only_reference(source),
                (FileRead, anchor, path.to_string()),
                "{source}"
            );
        }
    }

    #[test]
    fn archive_opener_with_a_computed_path_is_a_site() {
        param_site(
            "import gzip\ndef f(name):\n    return gzip.open(name)\n",
            "f",
            "name",
        );
    }

    #[test]
    fn copytree_source_is_a_directory_reference() {
        let cases = [
            (
                "import shutil\nshutil.copytree(Path(__file__).parent / \"proj\", tmp_path / \"p\")\n",
                FileDir,
                "proj",
            ),
            ("import shutil\nshutil.copy(\"data/a.json\", dst)\n", Cwd, "data/a.json"),
            (
                "import shutil\nshutil.copy2(Path(__file__).parent / \"a.txt\", dst)\n",
                FileDir,
                "a.txt",
            ),
            ("import shutil\nshutil.copyfile(\"a.txt\", dst)\n", Cwd, "a.txt"),
            (
                "import shutil\nshutil.unpack_archive(\"data/a.zip\", dst)\n",
                Cwd,
                "data/a.zip",
            ),
            ("from shutil import copytree\ncopytree(\"fx\", dst)\n", Cwd, "fx"),
            ("import shutil\nshutil.copytree(src=\"fx\", dst=out)\n", Cwd, "fx"),
        ];
        for (source, anchor, path) in cases {
            assert_eq!(
                only_reference(source),
                (FileRead, anchor, path.to_string()),
                "{source}"
            );
        }
    }

    #[test]
    fn copy_function_with_a_computed_source_is_a_site() {
        let calls = [
            "shutil.copytree(src, dst)",
            "shutil.copy(src, dst)",
            "shutil.copy2(src, dst)",
            "shutil.copyfile(src, dst)",
            "shutil.unpack_archive(src, dst)",
        ];
        for call in calls {
            param_site(
                &format!("import shutil\ndef f(src, dst):\n    {call}\n"),
                "f",
                "src",
            );
        }
    }

    #[test]
    fn copy_of_a_temporary_source_is_neither_reference_nor_site() {
        let parsed = parse_test_module(
            "import shutil\ndef test_x(tmp_path):\n    shutil.copy(tmp_path / \"a\", \"b\")\n",
        );
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn open_method_on_a_module_that_is_not_an_opener_is_not_a_reader() {
        let parsed = parse("import webbrowser\nwebbrowser.open(url)\n");
        assert!(parsed.sites().is_empty());
        assert!(parsed.path_refs().is_empty());
    }
}

mod python_shell_scripts_and_programs {
    use super::*;

    fn only_reference(source: &str) -> (PythonPathKind, PythonPathAnchor, String) {
        let parsed = parse(source);
        let references = parsed.path_refs();
        assert_eq!(references.len(), 1, "{source}: {references:?}");
        assert!(parsed.sites().is_empty(), "{source}");
        references.into_iter().next().unwrap()
    }

    #[test]
    fn shell_script_argument_is_a_subprocess_reference() {
        let cases = [
            (
                "import subprocess\nsubprocess.run([\"bash\", \"scripts/build.sh\"])\n",
                Cwd,
                "scripts/build.sh",
            ),
            ("import subprocess\nsubprocess.run([\"sh\", \"x.sh\"])\n", Cwd, "x.sh"),
            (
                "import subprocess\nsubprocess.run([\"/bin/bash\", \"-e\", \"-x\", \"x.sh\", \"arg\"])\n",
                Cwd,
                "x.sh",
            ),
            (
                "import os\nos.system(\"bash scripts/build.sh --fast\")\n",
                Cwd,
                "scripts/build.sh",
            ),
            (
                "import subprocess\nsubprocess.run([\"bash\", \"-euo\", \"pipefail\", \"x.sh\"])\n",
                Cwd,
                "x.sh",
            ),
            (
                "import subprocess\nsubprocess.run([\"sh\", \"+o\", \"errexit\", \"-O\", \"extglob\", \"x.sh\"])\n",
                Cwd,
                "x.sh",
            ),
            (
                "import subprocess\nsubprocess.run([\"zsh\", str(Path(__file__).parent / \"run.sh\")])\n",
                FileDir,
                "run.sh",
            ),
        ];
        for (source, anchor, path) in cases {
            assert_eq!(
                only_reference(source),
                (Subprocess, anchor, path.to_string()),
                "{source}"
            );
        }
    }

    #[test]
    fn shell_with_a_computed_script_is_a_site_with_a_param_class() {
        let source = "import subprocess\ndef f(script):\n    subprocess.run([\"bash\", script])\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::SubprocessUnresolved),
            Some(PythonSiteClass::Param {
                function: "f".to_string(),
                parameter: "script".to_string(),
                prefix: None,
            })
        );
    }

    #[test]
    fn shell_without_a_script_is_not_recorded() {
        let parsed = parse("import subprocess\nsubprocess.run([\"bash\", \"-l\"])\n");
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn literal_words_of_a_command_without_python_are_programs() {
        let call = "subprocess.run([\"mytool\", \"--help\", \"sub\"])";
        let parsed = parse(&format!("import subprocess\n{call}\n"));
        assert_eq!(
            programs(&parsed),
            vec![
                ("mytool".to_string(), call.to_string()),
                ("sub".to_string(), call.to_string()),
            ]
        );
        assert!(parsed.sites().is_empty());
        assert!(parsed.path_refs().is_empty());
    }

    #[test]
    fn wrapper_command_gives_the_wrapped_program() {
        let parsed = parse("import subprocess\nsubprocess.run([\"uv\", \"run\", \"mytool\"])\n");
        let words: Vec<_> = programs(&parsed)
            .into_iter()
            .map(|(word, _)| word)
            .collect();
        assert_eq!(words, vec!["uv", "run", "mytool"]);
    }

    #[test]
    fn shell_string_gives_the_programs_of_each_command() {
        let parsed = parse("import os\nos.system(\"mytool --x; other-tool y\")\n");
        let words: Vec<_> = programs(&parsed)
            .into_iter()
            .map(|(word, _)| word)
            .collect();
        assert_eq!(words, vec!["mytool", "other-tool", "y"]);
    }

    #[test]
    fn shell_dash_c_string_gives_the_programs_inside() {
        let parsed =
            parse("import subprocess\nsubprocess.run([\"bash\", \"-c\", \"mytool run\"])\n");
        let words: Vec<_> = programs(&parsed)
            .into_iter()
            .map(|(word, _)| word)
            .collect();
        assert_eq!(words, vec!["mytool", "run"]);
    }

    #[test]
    fn python_commands_and_computed_programs_give_no_program() {
        let sources = [
            "import subprocess, sys\nsubprocess.run([sys.executable, \"tool.py\"])\n",
            "import subprocess\nsubprocess.run([\"python3\", \"-m\", \"a.b\"])\n",
            "import subprocess\ndef f(tool):\n    subprocess.run([tool, \"x\"])\n",
        ];
        for source in sources {
            assert!(programs(&parse(source)).is_empty(), "{source}");
        }
    }

    #[test]
    fn unknown_program_is_not_a_site() {
        let sources = [
            "import subprocess\nsubprocess.run([\"mytool\", \"--help\"])\n",
            "import subprocess\nsubprocess.run([\"docker\", \"ps\"])\n",
            "import os\nos.system(\"git status\")\n",
        ];
        for source in sources {
            assert!(parse(source).sites().is_empty(), "{source}");
        }
    }

    #[test]
    fn py_launcher_and_pypy_are_python_interpreters() {
        let cases = [
            "subprocess.run([\"py\", \"-3\", \"tool.py\"])",
            "subprocess.run([\"pypy3\", \"tool.py\"])",
            "subprocess.run([\"pypy\", \"tool.py\"])",
            "os.system(\"py -3.11 tool.py\")",
        ];
        for call in cases {
            let source = format!("import os, subprocess\n{call}\n");
            assert_eq!(
                only_reference(&source),
                (Subprocess, Cwd, "tool.py".to_string()),
                "{call}"
            );
        }
    }

    #[test]
    fn programs_that_only_start_like_python_are_not_interpreters() {
        let parsed = parse("import subprocess\nsubprocess.run([\"pytest\", \"tool.py\"])\n");
        assert_eq!(parsed.path_refs(), [(FileRead, Cwd, "tool.py".to_string())]);
        assert_eq!(programs(&parsed).len(), 2);
    }
}

mod python_working_directory {
    use super::*;

    fn only_reference(source: &str) -> (PythonPathKind, PythonPathAnchor, String) {
        let parsed = parse(source);
        let references = parsed.path_refs();
        assert_eq!(references.len(), 1, "{source}: {references:?}");
        assert!(parsed.sites().is_empty(), "{source}");
        references.into_iter().next().unwrap()
    }

    #[test]
    fn cwd_keyword_moves_a_relative_script_to_the_working_directory() {
        let cases = [
            (
                "subprocess.run([sys.executable, \"helper.py\"], cwd=Path(__file__).parent)",
                FileDir,
                "helper.py",
            ),
            (
                "subprocess.run([sys.executable, \"helper.py\"], cwd=Path(__file__).parent.parent / \"tools\")",
                FileDir,
                "../tools/helper.py",
            ),
            (
                "subprocess.run([sys.executable, \"x/helper.py\"], cwd=\"tests\")",
                Cwd,
                "tests/x/helper.py",
            ),
            (
                "subprocess.run([sys.executable, \"../helper.py\"], cwd=\"tests/sub\")",
                Cwd,
                "tests/helper.py",
            ),
            (
                "subprocess.Popen([\"bash\", \"run.sh\"], cwd=str(Path(__file__).parent))",
                FileDir,
                "run.sh",
            ),
            (
                "subprocess.run(\"python helper.py\", shell=True, cwd=Path(__file__).parent)",
                FileDir,
                "helper.py",
            ),
            (
                "subprocess.run([\"bash\", \"-c\", \"python helper.py\"], cwd=Path(__file__).parent)",
                FileDir,
                "helper.py",
            ),
        ];
        for (call, anchor, path) in cases {
            let source = format!("import subprocess, sys\nfrom pathlib import Path\n{call}\n");
            assert_eq!(
                only_reference(&source),
                (Subprocess, anchor, path.to_string()),
                "{call}"
            );
        }
    }

    #[test]
    fn cwd_keyword_does_not_move_an_evaluated_script() {
        let source = "import subprocess, sys\nsubprocess.run([sys.executable, str(Path(__file__).parent / \"tool.py\")], cwd=\"other\")\n";
        assert_eq!(
            only_reference(source),
            (Subprocess, FileDir, "tool.py".to_string())
        );
    }

    #[test]
    fn cwd_in_a_temporary_directory_gives_no_reference() {
        let source = "import subprocess, sys\ndef test_x(tmp_path):\n    subprocess.run([sys.executable, \"helper.py\"], cwd=tmp_path)\n";
        let parsed = parse_test_module(source);
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn computed_cwd_with_a_relative_script_keeps_the_script_and_adds_a_site_with_the_class_of_the_cwd(
    ) {
        let source = "import subprocess, sys\ndef run(folder):\n    subprocess.run([sys.executable, \"helper.py\"], cwd=folder)\n";
        let parsed = parse(source);
        assert_eq!(
            parsed.path_refs(),
            vec![(Subprocess, Cwd, "helper.py".to_string())]
        );
        assert_eq!(
            parsed.site_class(PythonSiteKind::SubprocessUnresolved),
            Some(PythonSiteClass::Param {
                function: "run".to_string(),
                parameter: "folder".to_string(),
                prefix: None,
            })
        );
    }

    #[test]
    fn computed_cwd_with_an_absolute_script_gives_nothing() {
        let source = "import subprocess, sys\ndef run(folder):\n    subprocess.run([sys.executable, \"/opt/x.py\"], cwd=folder)\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn chdir_to_a_temporary_or_the_working_directory_changes_nothing() {
        let calls = [
            "os.chdir(\".\")",
            "monkeypatch.chdir(tmp_path)",
            "contextlib.chdir(tmp_path)",
        ];
        for call in calls {
            let source = format!(
                "import os, contextlib\nfrom pathlib import Path\nHERE = Path(__file__).parent\ndef test_x(monkeypatch, tmp_path):\n    {call}\n"
            );
            let parsed = parse_test_module(&source);
            assert!(parsed.sites().is_empty(), "{call}");
            assert!(parsed.path_refs().is_empty(), "{call}");
        }
    }

    #[test]
    fn relative_read_after_a_chdir_to_the_file_directory_gives_an_unbounded_site() {
        let source = "from pathlib import Path\nHERE = Path(__file__).parent\ndef test_x(monkeypatch):\n    monkeypatch.chdir(HERE)\n    open(\"data/a.json\")\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ReaderUnresolved),
            Some(PythonSiteClass::Unbounded)
        );
    }

    #[test]
    fn chdir_to_another_directory_is_a_reader_unresolved_site() {
        let calls = [
            "os.chdir(Path(__file__).parent / \"sub\")",
            "os.chdir(\"sub\")",
            "os.chdir(os.path.dirname(__file__))",
            "os.chdir(Path(__file__).parent)",
            "os.chdir(Path(__file__).parents[1])",
            "os.chdir(\"..\")",
            "monkeypatch.chdir(Path(__file__).parent)",
            "contextlib.chdir(Path(__file__).parent)",
            "monkeypatch.chdir(os.environ[\"X\"])",
            "monkeypatch.chdir(Path(pkg.__file__).parent)",
        ];
        for call in calls {
            let source = format!(
                "import os, pkg\nfrom pathlib import Path\ndef test_x(monkeypatch):\n    {call}\n"
            );
            let parsed = parse(&source);
            assert_eq!(
                parsed.site_class(PythonSiteKind::ReaderUnresolved),
                Some(PythonSiteClass::Unbounded),
                "{call}"
            );
        }
    }

    #[test]
    fn chdir_to_a_parameter_is_a_site_with_a_param_class() {
        let source = "def test_x(monkeypatch, folder):\n    monkeypatch.chdir(folder)\n";
        assert_eq!(
            parse(source).site_class(PythonSiteKind::ReaderUnresolved),
            Some(PythonSiteClass::Param {
                function: "test_x".to_string(),
                parameter: "folder".to_string(),
                prefix: None,
            })
        );
    }

    #[test]
    fn chdir_without_an_argument_is_not_a_site() {
        let parsed = parse_test_module("def test_x(tmpdir):\n    tmpdir.chdir()\n");
        assert!(parsed.sites().is_empty());
    }
}

mod python_package_resource_readers {
    use super::*;

    fn module_file(module: &str) -> PythonPathAnchor {
        PythonPathAnchor::ModuleFile(module.to_string())
    }

    fn param(function: &str, parameter: &str) -> Option<PythonSiteClass> {
        Some(PythonSiteClass::Param {
            function: function.to_string(),
            parameter: parameter.to_string(),
            prefix: None,
        })
    }

    fn dynamic(source: &str) -> Vec<String> {
        parse(source)
            .imports()
            .into_iter()
            .filter(|import| import.is_dynamic)
            .map(|import| import.specifier)
            .collect()
    }

    #[test]
    fn each_package_reader_gives_a_file_read_in_the_package_directory() {
        let calls = [
            "pkgutil.get_data(\"pkg.sub\", \"data/x.json\")",
            "importlib.resources.read_text(\"pkg.sub\", \"data/x.json\")",
            "importlib.resources.open_text(\"pkg.sub\", \"data/x.json\")",
            "importlib.resources.open_binary(\"pkg.sub\", \"data/x.json\")",
            "importlib.resources.read_binary(\"pkg.sub\", \"data/x.json\")",
            "importlib.resources.path(\"pkg.sub\", \"data/x.json\")",
            "importlib_resources.read_text(\"pkg.sub\", \"data/x.json\")",
            "pkg_resources.resource_filename(\"pkg.sub\", \"data/x.json\")",
            "pkg_resources.resource_string(\"pkg.sub\", \"data/x.json\")",
            "pkg_resources.resource_stream(\"pkg.sub\", \"data/x.json\")",
        ];
        for call in calls {
            let source = format!(
                "import pkgutil, importlib.resources, importlib_resources, pkg_resources\n{call}\n"
            );
            let parsed = parse(&source);
            assert_eq!(
                parsed.path_refs(),
                vec![reference(
                    FileRead,
                    module_file("pkg.sub"),
                    "../data/x.json"
                )],
                "{call}"
            );
            assert!(parsed.sites().is_empty(), "{call}");
            assert_eq!(dynamic(&source), vec!["pkg.sub"], "{call}");
        }
    }

    #[test]
    fn package_reader_through_a_from_import_is_matched() {
        let source = "from pkgutil import get_data\nget_data(\"pkg\", \"x.txt\")\n";
        assert_eq!(
            parse(source).path_refs(),
            vec![reference(FileRead, module_file("pkg"), "../x.txt")]
        );
    }

    #[test]
    fn package_reader_of_the_current_module_is_relative_to_the_file_directory() {
        let sources = [
            "import pkgutil\npkgutil.get_data(__name__, \"data/x.json\")\n",
            "import pkgutil\npkgutil.get_data(__package__, \"data/x.json\")\n",
        ];
        for source in sources {
            let parsed = parse(source);
            assert_eq!(
                parsed.path_refs(),
                vec![reference(FileRead, FileDir, "data/x.json")],
                "{source}"
            );
            assert!(parsed.sites().is_empty(), "{source}");
            assert!(dynamic(source).is_empty(), "{source}");
        }
    }

    #[test]
    fn package_reader_of_an_imported_module_is_relative_to_its_directory() {
        let source = "import pkg\nimport pkgutil\nimport importlib.resources as resources\nresources.read_text(pkg, \"x.txt\")\n";
        assert_eq!(
            parse(source).path_refs(),
            vec![reference(FileRead, module_file("pkg"), "../x.txt")]
        );
    }

    #[test]
    fn package_reader_with_a_computed_package_gives_a_import_site_and_a_reader_site() {
        let source =
            "import pkgutil\ndef f(package):\n    return pkgutil.get_data(package, \"x.json\")\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        let sites = parsed.sites();
        assert_eq!(sites.len(), 2, "{sites:?}");
        assert!(sites.contains(&(PythonSiteKind::ComputedImport, param("f", "package"))));
        assert!(sites.contains(&(PythonSiteKind::ReaderUnresolved, param("f", "package"))));
    }

    #[test]
    fn package_reader_with_a_computed_resource_is_a_reader_site() {
        let source = "import pkgutil\ndef f(name):\n    return pkgutil.get_data(\"pkg\", name)\n";
        let parsed = parse(source);
        assert!(parsed.path_refs().is_empty());
        assert_eq!(
            parsed.site_class(PythonSiteKind::ReaderUnresolved),
            param("f", "name")
        );
        assert_eq!(dynamic(source), vec!["pkg"]);
    }

    #[test]
    fn package_reader_with_an_absolute_resource_gives_no_reference() {
        let parsed = parse("import pkgutil\npkgutil.get_data(\"pkg\", \"/etc/x\")\n");
        assert!(parsed.path_refs().is_empty());
        assert!(parsed.sites().is_empty());
    }

    #[test]
    fn local_function_named_like_a_package_reader_is_not_a_reader() {
        let parsed = parse("get_data(\"pkg\", \"x.json\")\nread_text(\"pkg\", \"x\")\n");
        assert_eq!(
            parsed.path_refs(),
            vec![(FileRead, Cwd, "x.json".to_string())]
        );
        assert!(parsed.sites().is_empty());
    }
}
