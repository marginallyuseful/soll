use std::path::Path;
use std::rc::Rc;

use soll_core::{ErrorCode, MemoryFs};
use soll_resolver::python::{PythonResolution, PythonResolver, UnresolvedReason};
use soll_resolver::python_index::{PythonModuleIndex, PythonRootGroup, PythonRootSet, PythonRoots};

struct Layout {
    index: PythonModuleIndex,
    discovered: PythonRoots,
}

fn discover(tracked_files: &[(&str, &str)], extra_roots: &[&str]) -> Layout {
    let mut fs = MemoryFs::new();
    for (path, content) in tracked_files {
        fs.add_file(path, content);
    }
    let tracked: Vec<&str> = tracked_files.iter().map(|(path, _)| *path).collect();
    Layout {
        index: PythonModuleIndex::build(&tracked),
        discovered: PythonRoots::discover(Path::new(""), &tracked, &fs, extra_roots),
    }
}

impl Layout {
    fn roots(&self) -> Vec<&str> {
        self.discovered.roots.iter().map(String::as_str).collect()
    }

    fn resolve(&self, importer: &str, specifier: &str) -> PythonResolution {
        PythonResolver::new(&self.index, self.discovered.roots.clone().into()).resolve(
            importer,
            specifier,
            &[],
        )
    }

    fn diagnostic_messages(&self) -> Vec<&str> {
        self.discovered
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect()
    }
}

fn files(paths: &[&str]) -> PythonResolution {
    PythonResolution::Files(paths.iter().map(|path| path.to_string()).collect())
}

const NO_EXTRA_ROOTS: &[&str] = &[];
const EMPTY_PYPROJECT: &str = r#"
[project]
name = "example"
"#;

const SETUPTOOLS_PACKAGE_DIR_FOR_ALL_PACKAGES: &str = r#"
[tool.setuptools.package-dir]
"" = "lib"
"#;

const SETUPTOOLS_PACKAGE_DIR_FOR_NAMED_PACKAGES: &str = r#"
[tool.setuptools.package-dir]
pkg = "python/pkg"
"other.sub" = "vendor/other/sub"
"#;

const SETUPTOOLS_PACKAGE_DIR_WITH_A_RENAMED_PACKAGE: &str = r#"
[tool.setuptools.package-dir]
pkg = "source"
"#;

const SETUPTOOLS_PACKAGE_DIR_WITH_A_PARENT_DIRECTORY: &str = r#"
[tool.setuptools.package-dir]
"" = "../shared/src"
"#;

const SETUPTOOLS_PACKAGE_DIR_FOR_A_NAMED_PACKAGE_IN_A_PARENT_DIRECTORY: &str = r#"
[tool.setuptools.package-dir]
pkg = "../shared/lib/pkg"
"#;

const SETUPTOOLS_PACKAGE_DIR_OUTSIDE_THE_REPOSITORY: &str = r#"
[tool.setuptools.package-dir]
"" = "../../../shared"
"#;

const SETUPTOOLS_PACKAGES_FIND_WHERE: &str = r#"
[tool.setuptools.packages.find]
where = ["python", "./tools/"]
"#;

const SETUP_CFG_PACKAGE_DIR_ON_CONTINUATION_LINES: &str = "
[metadata]
name = example

[options]
package_dir =
    = lib
packages = find:

[options.packages.find]
where = lib
";

const SETUP_CFG_PACKAGES_FIND_WHERE_FORMS: [&str; 2] = [
    "
[options]
packages = find:

[options.packages.find]
where =
    lib
    other
",
    "
[options]
packages = find:

[options.packages.find]
where = lib, other
",
];

const SETUP_CFG_WHERE_OUTSIDE_THE_PACKAGES_FIND_SECTION: &str = "
[options]
where = lib
";

const SETUP_CFG_PACKAGE_DIR_WITH_A_DASH: &str = "
[options]
package-dir =
    =lib
packages = pkg
";

const SETUP_CFG_WITH_AN_INDENTED_FIRST_KEY: [&str; 3] = [
    "
[options]
packages = find:
[options.packages.find]
  where = lib
",
    "
[options]
packages = find:

[options.packages.find]
  exclude = tests
  where = lib
",
    "
[options]
  package_dir =
      =lib
  packages = pkg
",
];

const SETUP_CFG_WITH_A_LINE_THAT_CONTINUES_ANOTHER_KEY: &str = "
[options.packages.find]
exclude = tests
  where = lib
";

const POETRY_PACKAGES: &str = r#"
[tool.poetry]
name = "example"
packages = [{ include = "pkg", from = "lib" }, { include = "flat" }]
"#;

const HATCH_WHEEL_PACKAGES: &str = r#"
[tool.hatch.build.targets.wheel]
packages = ["python/pkg", "flat"]
"#;

const MATURIN_PYTHON_SOURCE: &str = r#"
[tool.maturin]
python-source = "python"
"#;

const UV_BUILD_BACKEND_MODULE_ROOT: &str = r#"
[tool.uv.build-backend]
module-root = "lib"
"#;

const PDM_BUILD_PACKAGE_DIR: &str = r#"
[tool.pdm.build]
package-dir = "lib"
"#;

const SCIKIT_BUILD_WHEEL_PACKAGES: &str = r#"
[tool.scikit-build]
wheel.packages = ["python/pkg", "flat"]
"#;

const SCIKIT_BUILD_WITHOUT_WHEEL_PACKAGES: &str = r#"
[build-system]
build-backend = "scikit_build_core.build"
"#;

const SCIKIT_BUILD_WITH_WHEEL_PACKAGES: &str = r#"
[build-system]
build-backend = "scikit_build_core.build"

[tool.scikit-build]
wheel.packages = ["lib/pkg"]
"#;

const SCIKIT_BUILD_WHEEL_PACKAGES_TABLE: &str = r#"
[tool.scikit-build]
wheel.packages = { pkg = "lib/pkg" }
"#;

const HATCH_WHEEL_SOURCES: &str = r#"
[tool.hatch.build.targets.wheel]
sources = ["lib"]
"#;

const HATCH_BUILD_PACKAGES: &str = r#"
[tool.hatch.build]
packages = ["lib/pkg"]
"#;

const HATCH_BUILD_SOURCES: &str = r#"
[tool.hatch.build]
sources = ["lib"]
"#;

const HATCH_SOURCES_TABLES_WITH_AN_EMPTY_PREFIX: [&str; 2] = [
    r#"
[tool.hatch.build.sources]
"lib" = ""
"#,
    r#"
[tool.hatch.build.targets.wheel.sources]
"lib" = ""
"#,
];

const HATCH_SOURCES_TABLE_WITH_A_PREFIX: &str = r#"
[tool.hatch.build.targets.wheel.sources]
"lib" = "renamed"
"#;

const HATCH_SOURCES_TABLE_WITH_THE_PACKAGE_NAME: &str = r#"
[tool.hatch.build.targets.wheel.sources]
"lib/pkg" = "pkg"
"#;

const HATCH_TOML_TABLES_THAT_ADD_THE_PARENT_OF_THE_PACKAGE: [&str; 4] = [
    "[build.targets.wheel]\npackages = [\"lib/pkg\"]\n",
    "[build]\nsources = [\"lib\"]\n",
    "[build]\ndev-mode-dirs = [\"lib\"]\n",
    "[build.targets.wheel.force-include]\n\"lib/pkg\" = \"pkg\"\n",
];

const POETRY_PACKAGES_WITH_TO: &str = r#"
[tool.poetry]
packages = [{ include = "pkg", from = "lib", to = "ns" }]
"#;

const SETUP_CFG_WITH_UPPER_CASE_KEYS: [&str; 2] = [
    "
[options]
Package_Dir =
    =lib
packages = pkg
",
    "
[options]
packages = find:

[options.packages.find]
Where = lib
",
];

const HATCH_TABLE_PATHS: [&str; 2] = ["tool.hatch.build", "tool.hatch.build.targets.wheel"];

const HATCH_SOURCES_WITH_A_NORMALIZED_PREFIX: [(&str, &str); 3] =
    [("lib", "."), ("lib/pkg", "pkg/"), ("lib/pkg", "./pkg")];

const HATCHLING_PYPROJECT: &str = r#"
[build-system]
build-backend = "hatchling.build"
"#;

const PYTEST_PYTHONPATH: &str = r#"
[tool.pytest.ini_options]
pythonpath = ["lib"]
"#;

const HATCH_TOML_WHEEL_PACKAGES: &str = r#"
[build.targets.wheel]
packages = ["lib/pkg"]
"#;

const BUILD_BACKEND_THAT_SOLL_DOES_NOT_READ: &str = r#"
[build-system]
requires = ["meson-python"]
build-backend = "mesonpy"
"#;

const BUILD_BACKENDS_THAT_SOLL_READS: &[&str] = &[
    "setuptools.build_meta",
    "setuptools.build_meta:__legacy__",
    "poetry.core.masonry.api",
    "hatchling.build",
    "maturin",
    "uv_build",
    "pdm.backend",
    "scikit_build_core.build",
    "flit_core.buildapi",
];

const UV_WORKSPACE_MEMBERS: &str = r#"
[tool.uv.workspace]
members = ["packages/*", "tools/cli"]
"#;

const UV_WORKSPACE_MEMBER_WITH_AN_INVALID_PATTERN: &str = r#"
[tool.uv.workspace]
members = ["packages/["]
"#;

const SETUP_PY_WITH_PACKAGE_DIR: &str = r#"
from setuptools import setup
setup(name="example", package_dir={"": "lib"})
"#;

const SETUP_PY_WITHOUT_PACKAGE_DIR: &str = r#"
from setuptools import setup
setup(name="two")
"#;

const SAME_ROOT_IN_TWO_SETUPTOOLS_TABLES: &str = r#"
[tool.setuptools.package-dir]
"" = "src"

[tool.setuptools.packages.find]
where = ["src"]
"#;

const PACKAGES_FIND_WHERE_OUTSIDE_THE_REPOSITORY: &str = r#"
[tool.setuptools.packages.find]
where = ["../shared"]
"#;

mod python_roots {
    use super::*;

    #[test]
    fn repository_root_is_the_only_root_without_a_project_file() {
        let layout = discover(&[("app/main.py", "")], NO_EXTRA_ROOTS);

        assert_eq!(layout.roots(), [""]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn src_layout_makes_the_project_directory_and_its_src_directory_roots() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", EMPTY_PYPROJECT),
                ("proj/src/pkg/__init__.py", ""),
                ("proj/src/pkg/mod.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/src"]);
        assert_eq!(
            layout.resolve("app/main.py", "pkg.mod"),
            files(&["proj/src/pkg/__init__.py", "proj/src/pkg/mod.py"])
        );
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn project_without_a_src_directory_adds_only_the_project_directory() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", EMPTY_PYPROJECT),
                ("proj/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj"]);
    }

    #[test]
    fn setup_cfg_and_setup_py_mark_a_project_directory() {
        let layout = discover(
            &[
                ("one/setup.cfg", "[metadata]\nname = one\n"),
                ("one/src/first/__init__.py", ""),
                ("two/setup.py", SETUP_PY_WITHOUT_PACKAGE_DIR),
                ("two/second/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "one", "one/src", "two"]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn project_file_in_the_repository_root_adds_the_src_directory() {
        let layout = discover(
            &[
                ("pyproject.toml", EMPTY_PYPROJECT),
                ("src/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "src"]);
    }

    #[test]
    fn setuptools_package_dir_for_all_packages_adds_that_directory() {
        let layout = discover(
            &[
                (
                    "proj/pyproject.toml",
                    SETUPTOOLS_PACKAGE_DIR_FOR_ALL_PACKAGES,
                ),
                ("proj/lib/pkg/__init__.py", ""),
                ("proj/lib/pkg/mod.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
        assert_eq!(
            layout.resolve("app/main.py", "pkg.mod"),
            files(&["proj/lib/pkg/__init__.py", "proj/lib/pkg/mod.py"])
        );
    }

    #[test]
    fn setuptools_package_dir_for_one_package_adds_the_parent_of_the_package() {
        let layout = discover(
            &[
                (
                    "proj/pyproject.toml",
                    SETUPTOOLS_PACKAGE_DIR_FOR_NAMED_PACKAGES,
                ),
                ("proj/python/pkg/__init__.py", ""),
                ("proj/vendor/other/sub/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/vendor", "proj/python"]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn setuptools_package_dir_that_renames_a_package_gets_a_diagnostic() {
        let layout = discover(
            &[
                (
                    "proj/pyproject.toml",
                    SETUPTOOLS_PACKAGE_DIR_WITH_A_RENAMED_PACKAGE,
                ),
                ("proj/source/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj"]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("proj/pyproject.toml"));
        assert!(diagnostic.message.contains("pkg"));
        assert!(diagnostic.message.contains("source"));
    }

    #[test]
    fn setuptools_package_dir_with_a_parent_directory_adds_that_directory() {
        let layout = discover(
            &[
                (
                    "libs/foo/pyproject.toml",
                    SETUPTOOLS_PACKAGE_DIR_WITH_A_PARENT_DIRECTORY,
                ),
                ("libs/shared/src/pkg/__init__.py", ""),
                ("libs/shared/src/pkg/mod.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "libs/foo", "libs/shared/src"]);
        assert!(layout.discovered.diagnostics.is_empty());
        assert_eq!(
            layout.resolve("app/main.py", "pkg.mod"),
            files(&[
                "libs/shared/src/pkg/__init__.py",
                "libs/shared/src/pkg/mod.py"
            ])
        );
    }

    #[test]
    fn setuptools_package_dir_for_a_named_package_in_a_parent_directory_adds_its_parent() {
        let layout = discover(
            &[
                (
                    "libs/foo/pyproject.toml",
                    SETUPTOOLS_PACKAGE_DIR_FOR_A_NAMED_PACKAGE_IN_A_PARENT_DIRECTORY,
                ),
                ("libs/shared/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "libs/foo", "libs/shared/lib"]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn setuptools_package_dir_outside_the_repository_adds_no_root_and_no_diagnostic() {
        let layout = discover(
            &[
                (
                    "libs/foo/pyproject.toml",
                    SETUPTOOLS_PACKAGE_DIR_OUTSIDE_THE_REPOSITORY,
                ),
                ("libs/foo/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "libs/foo"]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn setuptools_packages_find_where_adds_each_directory() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", SETUPTOOLS_PACKAGES_FIND_WHERE),
                ("proj/python/pkg/__init__.py", ""),
                ("proj/python/pkg/mod.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/python", "proj/tools"]);
        assert_eq!(
            layout.resolve("app/main.py", "pkg.mod"),
            files(&["proj/python/pkg/__init__.py", "proj/python/pkg/mod.py"])
        );
    }

    #[test]
    fn setup_cfg_package_dir_on_continuation_lines_adds_that_directory() {
        let layout = discover(
            &[
                (
                    "proj/setup.cfg",
                    SETUP_CFG_PACKAGE_DIR_ON_CONTINUATION_LINES,
                ),
                ("proj/lib/pkg/__init__.py", ""),
                ("proj/lib/pkg/mod.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
        assert_eq!(
            layout.resolve("app/main.py", "pkg.mod"),
            files(&["proj/lib/pkg/__init__.py", "proj/lib/pkg/mod.py"])
        );
    }

    #[test]
    fn setup_cfg_package_dir_with_a_dash_adds_the_directory() {
        let layout = discover(
            &[
                ("setup.cfg", SETUP_CFG_PACKAGE_DIR_WITH_A_DASH),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
        assert_eq!(
            layout.resolve("tests/t.py", "pkg"),
            files(&["lib/pkg/__init__.py"])
        );
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn setup_cfg_keys_are_case_insensitive() {
        for setup_cfg in SETUP_CFG_WITH_UPPER_CASE_KEYS {
            let layout = discover(
                &[("setup.cfg", setup_cfg), ("lib/pkg/__init__.py", "")],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib"], "{setup_cfg}");
            assert_eq!(
                layout.resolve("tests/t.py", "pkg"),
                files(&["lib/pkg/__init__.py"]),
                "{setup_cfg}"
            );
        }
    }

    #[test]
    fn setup_cfg_indented_first_key_is_read() {
        for setup_cfg in SETUP_CFG_WITH_AN_INDENTED_FIRST_KEY {
            let layout = discover(
                &[("setup.cfg", setup_cfg), ("lib/pkg/__init__.py", "")],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib"], "{setup_cfg}");
            assert_eq!(
                layout.resolve("tests/t.py", "pkg"),
                files(&["lib/pkg/__init__.py"])
            );
        }
    }

    #[test]
    fn setup_cfg_line_with_more_indentation_than_its_key_is_a_continuation() {
        let layout = discover(
            &[
                (
                    "setup.cfg",
                    SETUP_CFG_WITH_A_LINE_THAT_CONTINUES_ANOTHER_KEY,
                ),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
    }

    #[test]
    fn setup_cfg_package_dir_on_one_line_adds_that_directory() {
        let layout = discover(
            &[
                ("proj/setup.cfg", "[options]\npackage_dir = =lib\n"),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
    }

    #[test]
    fn setup_cfg_package_dir_outside_the_options_section_adds_no_root() {
        let layout = discover(
            &[
                ("proj/setup.cfg", "[other]\npackage_dir = =lib\n"),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj"]);
    }

    #[test]
    fn setup_cfg_packages_find_where_adds_each_directory() {
        for setup_cfg in SETUP_CFG_PACKAGES_FIND_WHERE_FORMS {
            let layout = discover(
                &[
                    ("setup.cfg", setup_cfg),
                    ("lib/pkg/__init__.py", ""),
                    ("other/second/__init__.py", ""),
                ],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib", "other"], "{setup_cfg}");
            assert_eq!(
                layout.resolve("tests/test_pkg.py", "pkg"),
                files(&["lib/pkg/__init__.py"])
            );
            assert!(layout.discovered.diagnostics.is_empty());
        }
    }

    #[test]
    fn setup_cfg_packages_find_where_is_relative_to_the_project() {
        let layout = discover(
            &[
                ("proj/setup.cfg", SETUP_CFG_PACKAGES_FIND_WHERE_FORMS[0]),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib", "proj/other"]);
    }

    #[test]
    fn setup_cfg_where_outside_the_packages_find_section_adds_no_root() {
        let layout = discover(
            &[
                (
                    "proj/setup.cfg",
                    SETUP_CFG_WHERE_OUTSIDE_THE_PACKAGES_FIND_SECTION,
                ),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj"]);
    }

    #[test]
    fn poetry_packages_with_from_add_that_directory() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", POETRY_PACKAGES),
                ("proj/lib/pkg/__init__.py", ""),
                ("proj/lib/pkg/mod.py", ""),
                ("proj/flat/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
        assert_eq!(
            layout.resolve("app/main.py", "pkg.mod"),
            files(&["proj/lib/pkg/__init__.py", "proj/lib/pkg/mod.py"])
        );
    }

    #[test]
    fn poetry_packages_with_to_get_a_diagnostic() {
        let layout = discover(
            &[
                ("pyproject.toml", POETRY_PACKAGES_WITH_TO),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("pyproject.toml"));
        assert!(diagnostic.message.contains("ns/pkg"));
        assert!(diagnostic.message.contains("lib/pkg"));
        assert!(diagnostic.message.contains("different name"));
    }

    #[test]
    fn poetry_packages_with_a_dot_for_to_get_no_diagnostic() {
        let layout = discover(
            &[
                (
                    "pyproject.toml",
                    "[tool.poetry]\npackages = [{ include = \"pkg\", from = \"lib\", to = \".\" }]\n",
                ),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn hatch_wheel_packages_add_the_parent_of_each_package() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", HATCH_WHEEL_PACKAGES),
                ("proj/python/pkg/__init__.py", ""),
                ("proj/python/pkg/mod.py", ""),
                ("proj/flat/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/python"]);
        assert_eq!(
            layout.resolve("app/main.py", "pkg.mod"),
            files(&["proj/python/pkg/__init__.py", "proj/python/pkg/mod.py"])
        );
    }

    #[test]
    fn maturin_python_source_adds_that_directory() {
        let layout = discover(
            &[
                ("pyproject.toml", MATURIN_PYTHON_SOURCE),
                ("python/pkg/__init__.py", ""),
                ("python/pkg/m.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "python"]);
        assert_eq!(
            layout.resolve("tests/test_m.py", "pkg.m"),
            files(&["python/pkg/__init__.py", "python/pkg/m.py"])
        );
    }

    #[test]
    fn uv_build_backend_module_root_adds_that_directory() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", UV_BUILD_BACKEND_MODULE_ROOT),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
    }

    #[test]
    fn pdm_build_package_dir_adds_that_directory() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", PDM_BUILD_PACKAGE_DIR),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
    }

    #[test]
    fn scikit_build_wheel_packages_add_the_parent_of_each_package() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", SCIKIT_BUILD_WHEEL_PACKAGES),
                ("proj/python/pkg/__init__.py", ""),
                ("proj/flat/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/python"]);
    }

    #[test]
    fn scikit_build_default_python_directory_adds_a_root() {
        let layout = discover(
            &[
                ("pyproject.toml", SCIKIT_BUILD_WITHOUT_WHEEL_PACKAGES),
                ("python/pkg/__init__.py", ""),
                ("python/pkg/m.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "python"]);
        assert_eq!(
            layout.resolve("tests/test_m.py", "pkg.m"),
            files(&["python/pkg/__init__.py", "python/pkg/m.py"])
        );
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn scikit_build_default_python_directory_is_relative_to_the_project() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", SCIKIT_BUILD_WITHOUT_WHEEL_PACKAGES),
                ("proj/python/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/python"]);
    }

    #[test]
    fn scikit_build_wheel_packages_replace_the_default_python_directory() {
        let layout = discover(
            &[
                ("pyproject.toml", SCIKIT_BUILD_WITH_WHEEL_PACKAGES),
                ("lib/pkg/__init__.py", ""),
                ("python/other/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
    }

    #[test]
    fn scikit_build_wheel_packages_table_adds_the_directory_of_each_package() {
        let layout = discover(
            &[
                ("pyproject.toml", SCIKIT_BUILD_WHEEL_PACKAGES_TABLE),
                ("lib/pkg/__init__.py", ""),
                ("lib/pkg/m.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
        assert_eq!(
            layout.resolve("tests/test_m.py", "pkg.m"),
            files(&["lib/pkg/__init__.py", "lib/pkg/m.py"])
        );
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn hatch_wheel_sources_add_each_directory() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", HATCH_WHEEL_SOURCES),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
    }

    #[test]
    fn hatch_build_packages_add_the_parent_of_each_package() {
        let layout = discover(
            &[
                ("pyproject.toml", HATCH_BUILD_PACKAGES),
                ("lib/pkg/__init__.py", ""),
                ("lib/pkg/m.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
        assert_eq!(
            layout.resolve("tests/test_m.py", "pkg.m"),
            files(&["lib/pkg/__init__.py", "lib/pkg/m.py"])
        );
    }

    #[test]
    fn hatch_build_sources_add_each_directory() {
        let layout = discover(
            &[
                ("pyproject.toml", HATCH_BUILD_SOURCES),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
    }

    #[test]
    fn hatch_sources_table_with_an_empty_prefix_adds_that_directory() {
        for pyproject in HATCH_SOURCES_TABLES_WITH_AN_EMPTY_PREFIX {
            let layout = discover(
                &[
                    ("pyproject.toml", pyproject),
                    ("lib/pkg/__init__.py", ""),
                    ("lib/pkg/m.py", ""),
                ],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib"], "{pyproject}");
            assert_eq!(
                layout.resolve("tests/test_m.py", "pkg.m"),
                files(&["lib/pkg/__init__.py", "lib/pkg/m.py"])
            );
            assert!(layout.discovered.diagnostics.is_empty());
        }
    }

    #[test]
    fn hatch_sources_table_with_a_prefix_gets_a_diagnostic() {
        let layout = discover(
            &[
                ("pyproject.toml", HATCH_SOURCES_TABLE_WITH_A_PREFIX),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("pyproject.toml"));
        assert!(diagnostic.message.contains("renamed"));
        assert!(diagnostic.message.contains("lib"));
        assert!(diagnostic.message.contains("different name"));
    }

    #[test]
    fn hatch_sources_table_with_the_package_name_adds_the_parent_directory() {
        let layout = discover(
            &[
                ("pyproject.toml", HATCH_SOURCES_TABLE_WITH_THE_PACKAGE_NAME),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn hatch_force_include_directory_adds_the_parent() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}.force-include]\n\"lib/pkg\" = \"pkg\"\n");
            let layout = discover(
                &[
                    ("pyproject.toml", &pyproject),
                    ("lib/pkg/__init__.py", ""),
                    ("lib/pkg/m.py", ""),
                ],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib"], "{pyproject}");
            assert_eq!(
                layout.resolve("tests/t.py", "pkg.m"),
                files(&["lib/pkg/__init__.py", "lib/pkg/m.py"])
            );
            assert!(layout.discovered.diagnostics.is_empty());
        }
    }

    #[test]
    fn hatch_force_include_directory_is_relative_to_its_project() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}.force-include]\n\"lib/pkg\" = \"pkg\"\n");
            let layout = discover(
                &[
                    ("packages/app/pyproject.toml", &pyproject),
                    ("packages/app/lib/pkg/__init__.py", ""),
                ],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(
                layout.roots(),
                ["", "packages/app", "packages/app/lib"],
                "{pyproject}"
            );
            assert_eq!(
                layout.resolve("packages/app/tests/t.py", "pkg"),
                files(&["packages/app/lib/pkg/__init__.py"])
            );
            assert!(layout.discovered.diagnostics.is_empty());
        }
    }

    #[test]
    fn hatch_force_include_file_with_another_name_gets_a_diagnostic() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}.force-include]\n\"tools/v.py\" = \"pkg/v.py\"\n");
            let layout = discover(
                &[("pyproject.toml", &pyproject), ("tools/v.py", "")],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), [""], "{pyproject}");
            assert_eq!(layout.discovered.diagnostics.len(), 1, "{pyproject}");
            let message = layout.diagnostic_messages()[0];
            assert!(message.contains("pkg/v"));
            assert!(message.contains("tools/v"));
            assert!(message.contains("different name"));
        }
    }

    #[test]
    fn hatch_force_include_directory_with_another_name_gets_a_diagnostic() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}.force-include]\n\"lib/pkg\" = \"other\"\n");
            let layout = discover(
                &[("pyproject.toml", &pyproject), ("lib/pkg/__init__.py", "")],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), [""], "{pyproject}");
            assert_eq!(layout.discovered.diagnostics.len(), 1);
            let message = layout.diagnostic_messages()[0];
            assert!(message.contains("other"));
            assert!(message.contains("lib/pkg"));
            assert!(message.contains("different name"));
        }
    }

    #[test]
    fn hatch_force_include_file_with_the_same_name_adds_the_parent() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}.force-include]\n\"lib/m.py\" = \"m.py\"\n");
            let layout = discover(
                &[("pyproject.toml", &pyproject), ("lib/m.py", "")],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib"], "{pyproject}");
            assert_eq!(layout.resolve("tests/t.py", "m"), files(&["lib/m.py"]));
            assert!(layout.discovered.diagnostics.is_empty());
        }
    }

    #[test]
    fn hatch_force_include_of_a_data_file_adds_no_root_and_no_diagnostic() {
        let layout = discover(
            &[
                (
                    "pyproject.toml",
                    "[tool.hatch.build.force-include]\n\"LICENSE\" = \"pkg/LICENSE\"\n",
                ),
                ("LICENSE", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn hatch_force_include_of_a_data_directory_adds_no_root_and_no_diagnostic() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}.force-include]\n\"schemas\" = \"pkg/schemas\"\n");
            let layout = discover(
                &[("pyproject.toml", &pyproject), ("schemas/a.json", "")],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), [""], "{pyproject}");
            assert!(layout.discovered.diagnostics.is_empty(), "{pyproject}");
        }
    }

    #[test]
    fn hatch_force_include_of_a_directory_with_a_module_below_it_adds_the_parent() {
        let layout = discover(
            &[
                (
                    "pyproject.toml",
                    "[tool.hatch.build.force-include]\n\"lib/pkg\" = \"pkg\"\n",
                ),
                ("lib/pkg/sub/m.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "lib"]);
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn hatch_toml_build_settings_add_roots() {
        for hatch_toml in HATCH_TOML_TABLES_THAT_ADD_THE_PARENT_OF_THE_PACKAGE {
            let layout = discover(
                &[
                    ("pyproject.toml", HATCHLING_PYPROJECT),
                    ("hatch.toml", hatch_toml),
                    ("lib/pkg/__init__.py", ""),
                ],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib"], "{hatch_toml}");
            assert_eq!(
                layout.resolve("tests/t.py", "pkg"),
                files(&["lib/pkg/__init__.py"]),
                "{hatch_toml}"
            );
            assert!(layout.discovered.diagnostics.is_empty(), "{hatch_toml}");
        }
    }

    #[test]
    fn hatch_toml_is_relative_to_its_project() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", HATCHLING_PYPROJECT),
                ("proj/hatch.toml", HATCH_TOML_WHEEL_PACKAGES),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/lib"]);
    }

    #[test]
    fn hatch_toml_with_a_renamed_package_gets_a_diagnostic() {
        let layout = discover(
            &[
                ("pyproject.toml", HATCHLING_PYPROJECT),
                (
                    "hatch.toml",
                    "[build.targets.wheel.sources]\n\"lib\" = \"renamed\"\n",
                ),
                ("lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("hatch.toml"));
        assert!(diagnostic.message.contains("different name"));
    }

    #[test]
    fn hatch_toml_with_a_syntax_error_gets_a_diagnostic() {
        let layout = discover(
            &[
                ("pyproject.toml", HATCHLING_PYPROJECT),
                ("hatch.toml", "[build\npackages = "),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("hatch.toml"));
    }

    #[test]
    fn hatch_dev_mode_dirs_add_each_directory() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}]\ndev-mode-dirs = [\"lib\", \"./other/\"]\n");
            let layout = discover(
                &[
                    ("pyproject.toml", &pyproject),
                    ("lib/pkg/__init__.py", ""),
                    ("other/second/__init__.py", ""),
                ],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(layout.roots(), ["", "lib", "other"], "{pyproject}");
            assert_eq!(
                layout.resolve("tests/t.py", "pkg"),
                files(&["lib/pkg/__init__.py"])
            );
            assert!(layout.discovered.diagnostics.is_empty());
        }
    }

    #[test]
    fn hatch_dev_mode_dirs_are_relative_to_their_project() {
        for table in HATCH_TABLE_PATHS {
            let pyproject = format!("[{table}]\ndev-mode-dirs = [\"lib\"]\n");
            let layout = discover(
                &[
                    ("packages/app/pyproject.toml", &pyproject),
                    ("packages/app/lib/pkg/__init__.py", ""),
                ],
                NO_EXTRA_ROOTS,
            );

            assert_eq!(
                layout.roots(),
                ["", "packages/app", "packages/app/lib"],
                "{pyproject}"
            );
            assert_eq!(
                layout.resolve("packages/app/tests/t.py", "pkg"),
                files(&["packages/app/lib/pkg/__init__.py"])
            );
        }
    }

    #[test]
    fn hatch_sources_table_normalizes_the_prefix() {
        for table in HATCH_TABLE_PATHS {
            for (source, prefix) in HATCH_SOURCES_WITH_A_NORMALIZED_PREFIX {
                let pyproject = format!("[{table}.sources]\n\"{source}\" = \"{prefix}\"\n");
                let layout = discover(
                    &[
                        ("pyproject.toml", &pyproject),
                        ("lib/pkg/__init__.py", ""),
                        ("lib/pkg/m.py", ""),
                    ],
                    NO_EXTRA_ROOTS,
                );

                assert_eq!(layout.roots(), ["", "lib"], "{pyproject}");
                assert_eq!(
                    layout.resolve("tests/t.py", "pkg.m"),
                    files(&["lib/pkg/__init__.py", "lib/pkg/m.py"]),
                    "{pyproject}"
                );
                assert!(layout.discovered.diagnostics.is_empty(), "{pyproject}");
            }
        }
    }

    #[test]
    fn package_below_a_directory_that_is_not_a_root_is_unresolved() {
        let layout = discover(
            &[
                ("pyproject.toml", PYTEST_PYTHONPATH),
                ("lib/pkg/__init__.py", ""),
                ("tests/t.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
        assert_eq!(
            layout.resolve("tests/t.py", "pkg"),
            PythonResolution::Unresolved {
                reason: UnresolvedReason::PackageOutsideRoots,
                files: vec!["lib/pkg/__init__.py".to_string()],
                compiled: Vec::new(),
            }
        );
    }

    #[test]
    fn fallback_adds_a_package_outside_the_roots_when_a_root_has_the_same_name() {
        let layout = discover(
            &[
                ("services/api/pyproject.toml", EMPTY_PYPROJECT),
                ("services/api/app/__init__.py", ""),
                ("services/api/app/models.py", ""),
                ("services/worker/app/__init__.py", ""),
                ("services/worker/app/models.py", ""),
                ("services/worker/tests/test_job.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "services/api"]);
        assert_eq!(
            layout.resolve("services/worker/tests/test_job.py", "app.models"),
            files(&[
                "services/api/app/__init__.py",
                "services/api/app/models.py",
                "services/worker/app/__init__.py",
                "services/worker/app/models.py",
            ])
        );
        assert!(layout.discovered.diagnostics.is_empty());
    }

    #[test]
    fn build_backend_that_soll_does_not_read_gets_a_diagnostic() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", BUILD_BACKEND_THAT_SOLL_DOES_NOT_READ),
                ("proj/src/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/src"]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("proj/pyproject.toml"));
        assert!(diagnostic.message.contains("mesonpy"));
    }

    #[test]
    fn build_backend_that_soll_reads_gets_no_diagnostic() {
        for backend in BUILD_BACKENDS_THAT_SOLL_READS {
            let pyproject = format!("[build-system]\nbuild-backend = \"{backend}\"\n");
            let layout = discover(&[("proj/pyproject.toml", &pyproject)], NO_EXTRA_ROOTS);

            assert!(
                layout.discovered.diagnostics.is_empty(),
                "backend {backend} got a diagnostic"
            );
        }
    }

    #[test]
    fn uv_workspace_members_add_each_member_and_its_src_directory() {
        let layout = discover(
            &[
                ("pyproject.toml", UV_WORKSPACE_MEMBERS),
                ("packages/api/apilib/__init__.py", ""),
                ("packages/core/src/corelib/__init__.py", ""),
                ("packages/core/src/corelib/mod.py", ""),
                ("tools/cli/clilib/__init__.py", ""),
                ("tools/other/otherlib/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(
            layout.roots(),
            [
                "",
                "packages/api",
                "packages/core",
                "packages/core/src",
                "tools/cli"
            ]
        );
        assert_eq!(
            layout.resolve("app/main.py", "corelib.mod"),
            files(&[
                "packages/core/src/corelib/__init__.py",
                "packages/core/src/corelib/mod.py"
            ])
        );
    }

    #[test]
    fn setup_py_with_package_dir_gets_a_diagnostic() {
        let layout = discover(
            &[
                ("proj/setup.py", SETUP_PY_WITH_PACKAGE_DIR),
                ("proj/lib/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj"]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("proj/setup.py"));
        assert!(diagnostic.message.contains("package_dir"));
    }

    #[test]
    fn pyproject_with_a_syntax_error_gets_a_diagnostic_and_keeps_the_default_roots() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", "[tool.setuptools\npackage-dir = "),
                ("proj/src/pkg/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/src"]);
        assert_eq!(layout.discovered.diagnostics.len(), 1);
        let diagnostic = &layout.discovered.diagnostics[0];
        assert_eq!(diagnostic.code, ErrorCode::WorkspaceDiscoveryFailed);
        assert_eq!(diagnostic.file.as_deref(), Some("proj/pyproject.toml"));
    }

    #[test]
    fn project_file_that_the_file_system_does_not_have_gets_a_diagnostic() {
        let fs = MemoryFs::new();
        let tracked = ["proj/pyproject.toml"];

        let discovered = PythonRoots::discover(Path::new(""), &tracked, &fs, NO_EXTRA_ROOTS);

        assert_eq!(discovered.roots, ["", "proj"]);
        assert_eq!(discovered.diagnostics.len(), 1);
        assert_eq!(discovered.diagnostics[0].code, ErrorCode::IoError);
        assert_eq!(
            discovered.diagnostics[0].file.as_deref(),
            Some("proj/pyproject.toml")
        );
    }

    #[test]
    fn uv_workspace_member_with_an_invalid_pattern_gets_a_diagnostic() {
        let layout = discover(
            &[
                (
                    "pyproject.toml",
                    UV_WORKSPACE_MEMBER_WITH_AN_INVALID_PATTERN,
                ),
                ("packages/api/apilib/__init__.py", ""),
            ],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
        assert_eq!(layout.diagnostic_messages().len(), 1);
        assert!(layout.diagnostic_messages()[0].contains("packages/["));
    }

    #[test]
    fn extra_roots_from_the_caller_resolve_like_the_other_roots() {
        let layout = discover(
            &[
                ("tools/lib/helper.py", ""),
                ("tools/lib/shared/__init__.py", ""),
                ("tools/lib/shared/util.py", ""),
            ],
            &["./tools/lib/"],
        );

        assert_eq!(layout.roots(), ["", "tools/lib"]);
        assert_eq!(
            layout.resolve("app/main.py", "helper"),
            files(&["tools/lib/helper.py"])
        );
        assert_eq!(
            layout.resolve("app/main.py", "shared.util"),
            files(&["tools/lib/shared/__init__.py", "tools/lib/shared/util.py"])
        );
    }

    #[test]
    fn each_root_is_listed_one_time() {
        let layout = discover(
            &[
                ("proj/pyproject.toml", SAME_ROOT_IN_TWO_SETUPTOOLS_TABLES),
                ("proj/setup.cfg", "[options]\npackage_dir =\n    = src\n"),
                ("proj/src/pkg/__init__.py", ""),
            ],
            &["proj/src", "", "."],
        );

        assert_eq!(layout.roots(), ["", "proj", "proj/src"]);
    }

    #[test]
    fn explicit_directory_outside_the_repository_adds_no_root() {
        let layout = discover(
            &[("pyproject.toml", PACKAGES_FIND_WHERE_OUTSIDE_THE_REPOSITORY)],
            NO_EXTRA_ROOTS,
        );

        assert_eq!(layout.roots(), [""]);
    }
}

fn root_set(groups: &[&[&str]]) -> PythonRootSet {
    PythonRootSet::new(
        groups
            .iter()
            .map(|roots| {
                let roots = roots.iter().map(|root| root.to_string()).collect();
                Rc::new(PythonRootGroup::new(roots))
            })
            .collect(),
    )
}

#[test]
fn root_set_lists_a_directory_of_two_groups_once_in_the_order_of_its_first_group() {
    let roots = root_set(&[&["b", "a"], &["a", "c"], &["c", "b", "d"]]);

    let listed: Vec<&str> = roots.iter().collect();

    assert_eq!(listed, vec!["b", "a", "c", "d"]);
}

#[test]
fn root_set_lists_the_roots_of_one_group_in_the_order_of_the_group() {
    let roots = root_set(&[&["z", "", "a"]]);

    let listed: Vec<&str> = roots.iter().collect();

    assert_eq!(listed, vec!["z", "", "a"]);
}
