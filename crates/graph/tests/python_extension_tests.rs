use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use soll_core::config::SollConfig;
use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::builtins::python::PythonReducer;
use soll_graph::reducer::cache::ReducerCache;

const ROOT: &str = "/project";
const IMPORTER: &str = "plugins/acme/core.py";
const PORTION: &str = "tools/acme/ext.py";
const WIDEN: &str = "import pkgutil, sys\ndef widen(name):\n    module = sys.modules[name]\n    module.__path__ = pkgutil.extend_path(module.__path__, name)\n";
const RUNTIME_ATTRIBUTE_WIDEN: &str = "import pkgutil, sys\ndef widen(name):\n    module = sys.modules[name]\n    attribute = '__pa' + 'th__'\n    extend = getattr(pkgutil, 'extend' + '_path')\n    setattr(module, attribute, extend(getattr(module, attribute), name))\n";

const DOCTEST_WIDEN: &str = "\"\"\"\n>>> import os\n\"\"\"\nfrom acme._widen import widen\n";

fn build(files: &[(&str, &str)]) -> GraphBuildResult {
    let mut fs = MemoryFs::new();
    for (path, content) in files {
        fs.add_file(&format!("{ROOT}/{path}"), content);
    }
    let tracked: FxHashSet<String> = files.iter().map(|(path, _)| path.to_string()).collect();
    let python_files: Vec<PathBuf> = files
        .iter()
        .filter(|(path, _)| path.ends_with(".py") || path.ends_with(".txt"))
        .map(|(path, _)| PathBuf::from(format!("{ROOT}/{path}")))
        .collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &python_files,
        root: Path::new(ROOT),
        topology: &topology,
        vfs: &fs,
        file_set: Some(&tracked),
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let reducers = PluginReducers {
        graph_reducers: vec![Box::new(PythonReducer::new())],
        ..PluginReducers::empty()
    };
    let (result, _timing) = FactsPipelineBuilder::new()
        .with_pipeline(compose_pipeline(&SollConfig::default(), reducers))
        .build(&input, &mut ReducerCache::new());
    result
}

fn targets_of(result: &GraphBuildResult, importer: &str) -> Vec<String> {
    let importer = result
        .interner
        .lookup(importer)
        .map(FileId::new)
        .expect("the importer is in the graph");
    result
        .graph
        .imports(importer)
        .map(|edge| edge.to.resolve(&result.interner).to_string())
        .collect()
}

fn finds_the_portion(tools_init: &str, helpers: &[(&str, &str)]) -> bool {
    let mut files = vec![
        ("plugins/acme/__init__.py", ""),
        (IMPORTER, "from . import ext\n"),
        ("plugins/acme/ext.py", "V = 1\n"),
        ("src/other.py", ""),
        ("tools/acme/__init__.py", tools_init),
        (PORTION, "V = 1\n"),
    ];
    files.extend_from_slice(helpers);
    targets_of(&build(&files), IMPORTER).contains(&PORTION.to_string())
}

fn finds_the_portion_with_widen(tools_init: &str) -> bool {
    finds_the_portion(tools_init, &[("tools/acme/_widen.py", WIDEN)])
}

#[test]
fn plain_import_of_the_helper_extends() {
    assert!(finds_the_portion_with_widen(
        "from ._widen import widen\nwiden(__name__)\n"
    ));
}

#[test]
fn one_line_try_import_extends() {
    assert!(finds_the_portion_with_widen(
        "try: from ._widen import widen\nexcept ImportError: pass\nwiden(__name__)\n"
    ));
}

#[test]
fn one_line_if_import_extends() {
    assert!(finds_the_portion_with_widen(
        "if True: from ._widen import widen\nwiden(__name__)\n"
    ));
}

#[test]
fn bracket_in_a_docstring_before_the_import_extends() {
    assert!(finds_the_portion_with_widen(
        "\"\"\"Widen the path (see the docs.\"\"\"\nfrom ._widen import widen\nwiden(__name__)\n"
    ));
}

#[test]
fn hash_in_a_string_before_the_import_extends() {
    assert!(finds_the_portion_with_widen(
        "X = '#'; from ._widen import widen\nwiden(__name__)\n"
    ));
}

#[test]
fn from_dot_import_without_a_space_extends() {
    assert!(finds_the_portion_with_widen(
        "from .import _widen\n_widen.widen(__name__)\n"
    ));
}

#[test]
fn import_with_a_bracket_after_import_extends() {
    assert!(finds_the_portion_with_widen(
        "from ._widen import(widen)\nwiden(__name__)\n"
    ));
}

#[test]
fn tab_after_import_extends() {
    assert!(finds_the_portion_with_widen(
        "import\tacme._widen\nacme._widen.widen(__name__)\n"
    ));
}

#[test]
fn literal_import_module_extends() {
    assert!(finds_the_portion_with_widen(
        "import importlib\nimportlib.import_module('._widen', __name__).widen(__name__)\n"
    ));
}

#[test]
fn literal_dunder_import_extends() {
    assert!(finds_the_portion_with_widen(
        "__import__('acme._widen', fromlist=['widen']).widen(__name__)\n"
    ));
}

#[test]
fn run_path_of_a_repository_file_extends() {
    assert!(finds_the_portion_with_widen(
        "import os, runpy\nrunpy.run_path(os.path.join(os.path.dirname(__file__), '_widen.py'))['widen'](__name__)\n"
    ));
}

#[test]
fn exec_of_a_repository_file_extends() {
    assert!(finds_the_portion_with_widen(
        "import os\nns = {}\nexec(open(os.path.join(os.path.dirname(__file__), '_widen.py')).read(), ns)\nns['widen'](__name__)\n"
    ));
}

#[test]
fn oversized_init_extends() {
    let oversized_init = format!(
        "{}from ._widen import widen\nwiden(__name__)\n",
        "# pad\n".repeat(349_535)
    );
    assert!(finds_the_portion_with_widen(&oversized_init));
}

#[test]
fn spec_from_file_location_of_a_repository_file_extends() {
    assert!(finds_the_portion_with_widen(
        "import importlib.util, os\nspec = importlib.util.spec_from_file_location('acme._w', os.path.join(os.path.dirname(__file__), '_widen.py'))\nmodule = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(module)\nmodule.widen(__name__)\n"
    ));
}

#[test]
fn source_file_loader_of_a_repository_file_extends() {
    assert!(finds_the_portion_with_widen(
        "import os\nfrom importlib.machinery import SourceFileLoader\nSourceFileLoader('acme._w', os.path.join(os.path.dirname(__file__), '_widen.py')).load_module().widen(__name__)\n"
    ));
}

#[test]
fn spec_from_file_location_of_a_working_directory_path_extends() {
    assert!(finds_the_portion_with_widen(
        "import importlib.util\nspec = importlib.util.spec_from_file_location('acme._w', 'tools/acme/_widen.py')\nmodule = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(module)\nmodule.widen(__name__)\n"
    ));
}

#[test]
fn exec_of_a_repository_file_without_a_fact_extends() {
    assert!(finds_the_portion(
        "import os\nns = {}\nexec(open(os.path.join(os.path.dirname(__file__), '_widen.inc')).read(), ns)\nns['widen'](__name__)\n",
        &[("tools/acme/_widen.inc", WIDEN)]
    ));
}

#[test]
fn run_path_of_a_doctest_text_file_extends() {
    assert!(finds_the_portion(
        "import os, runpy\nrunpy.run_path(os.path.join(os.path.dirname(__file__), 'widen.txt'))['widen'](__name__)\n",
        &[
            ("tools/acme/widen.txt", DOCTEST_WIDEN),
            ("tools/acme/_widen.py", WIDEN)
        ]
    ));
}

#[test]
fn init_with_only_an_assignment_does_not_extend() {
    assert!(!finds_the_portion_with_widen("X = 0\n"));
}

#[test]
fn third_party_helper_stays_a_miss() {
    assert!(!finds_the_portion(
        "from widen_helper import widen\nwiden(__name__)\n",
        &[]
    ));
}

#[test]
fn attribute_name_built_at_run_time_in_a_repository_helper_stays_a_miss() {
    assert!(!finds_the_portion(
        "from ._widen import widen\nwiden(__name__)\n",
        &[("tools/acme/_widen.py", RUNTIME_ATTRIBUTE_WIDEN)]
    ));
}

const COMPUTED_NAME: &str = "import os, runpy, importlib.util, sys\nname = '_wid' + 'en.py'\n";
const IMPORT_TIME_WIDEN: &str = "import pkgutil, sys\nmodule = sys.modules['acme']\nmodule.__path__ = pkgutil.extend_path(module.__path__, 'acme')\n";

fn finds_the_portion_with_computed_name(form: &str) -> bool {
    finds_the_portion_with_widen(&format!("{COMPUTED_NAME}{form}"))
}

fn finds_the_portion_with_star_import(tools_init: &str) -> bool {
    finds_the_portion(
        tools_init,
        &[
            ("tools/acme/helpers/__init__.py", "__all__ = ['_widen']\n"),
            ("tools/acme/helpers/_widen.py", IMPORT_TIME_WIDEN),
        ],
    )
}

#[test]
fn run_path_of_a_computed_path_extends() {
    assert!(finds_the_portion_with_computed_name(
        "runpy.run_path(os.path.join(os.path.dirname(__file__), name))['widen'](__name__)\n"
    ));
}

#[test]
fn exec_of_a_computed_path_extends() {
    assert!(finds_the_portion_with_computed_name(
        "ns = {}\nexec(open(os.path.join(os.path.dirname(__file__), name)).read(), ns)\nns['widen'](__name__)\n"
    ));
}

#[test]
fn spec_from_file_location_of_a_computed_path_extends() {
    assert!(finds_the_portion_with_computed_name(
        "spec = importlib.util.spec_from_file_location('acme._w', os.path.join(os.path.dirname(__file__), name))\nmodule = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(module)\nmodule.widen(__name__)\n"
    ));
}

#[test]
fn run_module_of_a_computed_module_name_extends() {
    assert!(finds_the_portion_with_computed_name(
        "runpy.run_module(__name__ + '._widen')['widen'](__name__)\n"
    ));
}

#[test]
fn relative_star_import_of_a_package_extends() {
    assert!(finds_the_portion_with_star_import(
        "from .helpers import *\n"
    ));
}

#[test]
fn absolute_star_import_of_a_package_extends() {
    assert!(finds_the_portion_with_star_import(
        "from acme.helpers import *\n"
    ));
}

#[test]
fn star_import_of_a_module_extends() {
    assert!(finds_the_portion_with_widen(
        "from ._widen import *\nwiden(__name__)\n"
    ));
}

#[test]
fn exec_of_computed_code_extends() {
    assert!(finds_the_portion_with_widen(
        "exec(''.join(['from acme._widen ', 'import widen\\n', 'widen(__name__)\\n']))\n"
    ));
}

#[test]
fn computed_import_module_extends() {
    assert!(finds_the_portion_with_widen(
        "import importlib\nimportlib.import_module(__name__ + '._widen').widen(__name__)\n"
    ));
}

#[test]
fn module_scan_extends() {
    assert!(finds_the_portion(
        "import os, pkgutil\nlist(pkgutil.walk_packages([os.path.dirname(__file__)], __name__ + '.'))\n",
        &[("tools/acme/sub/__init__.py", IMPORT_TIME_WIDEN)]
    ));
}

#[test]
fn run_path_anchored_at_a_module_file_extends() {
    assert!(finds_the_portion(
        "import os, runpy\nimport acme._anchor\nrunpy.run_path(os.path.join(os.path.dirname(acme._anchor.__file__), '_widen.py'))['widen'](__name__)\n",
        &[("tools/acme/_anchor.py", ""), ("tools/acme/_widen.py", WIDEN)]
    ));
}

#[test]
fn run_path_anchored_at_an_imported_name_file_extends() {
    assert!(finds_the_portion(
        "import os, runpy\nfrom acme import _anchor\nrunpy.run_path(os.path.join(os.path.dirname(_anchor.__file__), '_widen.py'))['widen'](__name__)\n",
        &[("tools/acme/_anchor.py", ""), ("tools/acme/_widen.py", WIDEN)]
    ));
}

#[test]
fn run_path_above_the_repository_root_extends() {
    assert!(finds_the_portion_with_widen(
        "import os, runpy\nrunpy.run_path(os.path.join(os.path.dirname(__file__), '../../../../_widen.py'))['widen'](__name__)\n"
    ));
}

#[test]
fn literal_run_module_extends() {
    assert!(finds_the_portion_with_widen(
        "import runpy\nrunpy.run_module('acme._widen')['widen'](__name__)\n"
    ));
}

#[test]
fn sys_path_edit_extends() {
    assert!(finds_the_portion(
        "import os, sys\nsys.path.insert(0, os.path.join(os.path.dirname(__file__), ''.join(['si', 'de'])))\nimport widen_top\nwiden_top.widen(__name__)\n",
        &[("tools/acme/side/widen_top.py", WIDEN)]
    ));
}

#[test]
fn type_only_import_does_not_extend() {
    assert!(!finds_the_portion_with_widen(
        "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from ._widen import widen\n"
    ));
}
