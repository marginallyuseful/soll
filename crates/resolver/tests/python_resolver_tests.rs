use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use soll_core::vfs::MemoryFs;
use soll_resolver::python::{
    FollowedFile, FollowedImport, PythonResolution, PythonResolver, StringTargetKind,
    UnresolvedReason,
};
use soll_resolver::python_index::PythonModuleIndex;

type RecordProvider = Box<dyn Fn(&str) -> Option<FollowedFile>>;

struct Repository {
    index: PythonModuleIndex,
    roots: Vec<String>,
    contents: MemoryFs,
    records: RecordProvider,
}

fn fake_records(texts: HashMap<String, String>) -> RecordProvider {
    Box::new(move |path| {
        texts.get(path).map(|text| FollowedFile {
            imports: text
                .lines()
                .flat_map(|line| line.split(';'))
                .filter_map(|statement| fake_import(statement.trim()))
                .flatten()
                .collect(),
            repository_files: Vec::new(),
            opaque: false,
        })
    })
}

fn fake_import(statement: &str) -> Option<Vec<FollowedImport>> {
    if let Some(modules) = statement.strip_prefix("import ") {
        return Some(
            fake_names(modules)
                .into_iter()
                .map(|module| FollowedImport {
                    level: 0,
                    module,
                    names: Vec::new(),
                })
                .collect(),
        );
    }
    let (source, names) = statement.strip_prefix("from ")?.split_once(" import ")?;
    let module = source.trim().trim_start_matches('.');
    Some(vec![FollowedImport {
        level: source.trim().len() - module.len(),
        module: module.to_string(),
        names: fake_names(names),
    }])
}

fn fake_names(list: &str) -> Vec<String> {
    list.replace(['(', ')'], " ")
        .split(',')
        .filter_map(|item| item.split_whitespace().next())
        .filter(|name| *name != "*")
        .map(str::to_string)
        .collect()
}

fn repository(tracked: &[&str], roots: &[&str]) -> Repository {
    repository_with_contents(tracked, &[], roots)
}

fn repository_with_contents(
    tracked: &[&str],
    contents: &[(&str, &str)],
    roots: &[&str],
) -> Repository {
    let mut files = MemoryFs::new();
    let mut texts = HashMap::new();
    for path in tracked {
        files.add_file(path, "");
        texts.insert(path.to_string(), String::new());
    }
    for (path, content) in contents {
        files.add_file(path, content);
        texts.insert(path.to_string(), content.to_string());
    }
    Repository {
        index: PythonModuleIndex::build(tracked),
        roots: owned(roots),
        contents: files,
        records: fake_records(texts),
    }
}

impl Repository {
    fn resolver(&self) -> PythonResolver<'_> {
        PythonResolver::new(&self.index, self.roots.clone().into())
            .reading_files(Path::new(""), &self.contents)
            .with_import_records(&*self.records)
    }

    fn resolve(&self, importer: &str, specifier: &str, names: &[&str]) -> PythonResolution {
        self.resolver().resolve(importer, specifier, names)
    }

    fn resolve_star(&self, importer: &str, specifier: &str) -> PythonResolution {
        self.resolver().resolve_star(importer, specifier)
    }

    fn resolve_string_target(&self, importer: &str, dotted: &str) -> PythonResolution {
        self.resolve_target(importer, dotted, StringTargetKind::Attribute)
    }

    fn resolve_main_module(&self, importer: &str, dotted: &str) -> PythonResolution {
        self.resolver().resolve_main_module(importer, dotted)
    }

    fn resolve_module_target(&self, importer: &str, dotted: &str) -> PythonResolution {
        self.resolve_target(importer, dotted, StringTargetKind::Module)
    }

    fn resolve_target(
        &self,
        importer: &str,
        dotted: &str,
        kind: StringTargetKind,
    ) -> PythonResolution {
        self.resolver()
            .resolve_string_target(importer, dotted, kind)
    }
}

const EXTEND_PATH: &str = "__path__ = __import__('pkgutil').extend_path(__path__, __name__)";

fn path_set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

fn owned(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

fn files(paths: &[&str]) -> PythonResolution {
    PythonResolution::Files(owned(paths))
}

fn paths(resolution: &PythonResolution) -> BTreeSet<String> {
    match resolution {
        PythonResolution::Files(files) => files.iter().cloned().collect(),
        PythonResolution::Compiled { paths, files } => files.iter().chain(paths).cloned().collect(),
        PythonResolution::Unresolved {
            files, compiled, ..
        } => files.iter().chain(compiled).cloned().collect(),
        PythonResolution::External { .. } => BTreeSet::new(),
    }
}

fn compiled(paths: &[&str], files: &[&str]) -> PythonResolution {
    PythonResolution::Compiled {
        paths: owned(paths),
        files: owned(files),
    }
}

fn external(top_level: &str) -> PythonResolution {
    PythonResolution::External {
        top_level: top_level.to_string(),
    }
}

fn missing_module(module: &str, files: &[&str]) -> PythonResolution {
    missing_module_with_compiled(module, files, &[])
}

fn missing_module_with_compiled(
    module: &str,
    files: &[&str],
    compiled: &[&str],
) -> PythonResolution {
    PythonResolution::Unresolved {
        reason: UnresolvedReason::MissingModule {
            module: module.to_string(),
        },
        files: owned(files),
        compiled: owned(compiled),
    }
}

fn package_outside_roots(files: &[&str]) -> PythonResolution {
    package_outside_roots_with_compiled(files, &[])
}

fn package_outside_roots_with_compiled(files: &[&str], compiled: &[&str]) -> PythonResolution {
    PythonResolution::Unresolved {
        reason: UnresolvedReason::PackageOutsideRoots,
        files: owned(files),
        compiled: owned(compiled),
    }
}

fn beyond_top_level_package() -> PythonResolution {
    PythonResolution::Unresolved {
        reason: UnresolvedReason::BeyondTopLevelPackage,
        files: Vec::new(),
        compiled: Vec::new(),
    }
}

fn empty_module_name() -> PythonResolution {
    PythonResolution::Unresolved {
        reason: UnresolvedReason::EmptyModuleName,
        files: Vec::new(),
        compiled: Vec::new(),
    }
}

const REPOSITORY_ROOT: &[&str] = &[""];

mod python_resolver {
    use super::*;

    mod absolute_import {
        use super::*;

        const NESTED_PACKAGE: &[&str] = &[
            "a/__init__.py",
            "a/b/__init__.py",
            "a/b/c.py",
            "a/b/d.py",
            "a/other.py",
            "x/main.py",
        ];

        #[test]
        fn from_outside_the_package_returns_each_init_and_the_module() {
            let repository = repository(NESTED_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b.c", &[]),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/c.py"])
            );
        }

        #[test]
        fn from_inside_the_package_skips_the_init_of_the_package_that_contains_the_importer() {
            let repository = repository(NESTED_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/other.py", "a.b.c", &[]),
                files(&["a/b/__init__.py", "a/b/c.py"])
            );
        }

        #[test]
        fn skips_the_init_of_each_package_in_the_chain_of_the_importer() {
            let repository = repository(NESTED_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/d.py", "a.b.c", &[]),
                files(&["a/b/c.py"])
            );
        }

        #[test]
        fn of_the_importer_itself_returns_no_file() {
            let repository = repository(NESTED_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(repository.resolve("a/b/c.py", "a.b.c", &[]), files(&[]));
        }

        #[test]
        fn from_an_init_skips_that_init_and_the_init_of_each_parent_package() {
            let repository = repository(NESTED_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/__init__.py", "a.b.c", &[]),
                files(&["a/b/c.py"])
            );
        }

        #[test]
        fn from_a_directory_without_an_init_keeps_the_init_of_the_package_above() {
            let repository = repository(
                &["a/__init__.py", "a/b.py", "a/tests/test_b.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("a/tests/test_b.py", "a.b", &[]),
                files(&["a/__init__.py", "a/b.py"])
            );
        }

        #[test]
        fn skips_only_the_inits_below_a_directory_without_an_init() {
            let repository = repository(
                &[
                    "a/__init__.py",
                    "a/ns/sub/__init__.py",
                    "a/ns/sub/mod.py",
                    "a/ns/sub/other.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("a/ns/sub/mod.py", "a.ns.sub.other", &[]),
                files(&["a/__init__.py", "a/ns/sub/other.py"])
            );
        }

        #[test]
        fn ancestor_exception_stops_at_the_deepest_root_that_contains_the_importer() {
            let repository = repository(
                &[
                    "src/__init__.py",
                    "src/pkg/__init__.py",
                    "src/pkg/mod.py",
                    "src/pkg/other.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("src/pkg/mod.py", "src.pkg.other", &[]),
                files(&["src/__init__.py", "src/pkg/other.py"])
            );
        }

        #[test]
        fn of_a_package_returns_the_init_of_that_package() {
            let repository = repository(
                &["a/__init__.py", "a/b/__init__.py", "a/b/c/__init__.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("x/main.py", "a.b.c", &[]),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/c/__init__.py"])
            );
        }

        #[test]
        fn returns_the_module_file_and_the_package_when_both_have_the_same_name() {
            let repository = repository(
                &[
                    "a/__init__.py",
                    "a/b/__init__.py",
                    "a/b/c.py",
                    "a/b/c/__init__.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("x/main.py", "a.b.c", &[]),
                files(&[
                    "a/__init__.py",
                    "a/b/__init__.py",
                    "a/b/c.py",
                    "a/b/c/__init__.py"
                ])
            );
        }

        #[test]
        fn returns_the_candidates_of_each_root_that_has_the_name() {
            let repository = repository(
                &[
                    "first/pkg/__init__.py",
                    "first/pkg/mod.py",
                    "second/pkg/__init__.py",
                    "second/pkg/mod.py",
                ],
                &["", "first", "second"],
            );

            assert_eq!(
                repository.resolve("app/main.py", "pkg.mod", &[]),
                files(&[
                    "first/pkg/__init__.py",
                    "first/pkg/mod.py",
                    "second/pkg/__init__.py",
                    "second/pkg/mod.py"
                ])
            );
        }

        #[test]
        fn of_a_standard_library_module_is_external() {
            let repository = repository(NESTED_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(repository.resolve("x/main.py", "os", &[]), external("os"));
            assert_eq!(
                repository.resolve("x/main.py", "os.path", &[]),
                external("os")
            );
        }

        #[test]
        fn of_a_third_party_package_is_external() {
            let repository = repository(NESTED_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "requests", &[]),
                external("requests")
            );
            assert_eq!(
                repository.resolve("x/main.py", "requests.adapters", &["HTTPAdapter"]),
                external("requests")
            );
        }

        #[test]
        fn of_a_missing_submodule_of_a_regular_package_is_unresolved() {
            let repository = repository(&["a/__init__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.missing", &[]),
                missing_module("a.missing", &["a/__init__.py"])
            );
            assert_eq!(
                repository.resolve("x/main.py", "a.missing.deeper", &[]),
                missing_module("a.missing", &["a/__init__.py"])
            );
        }

        #[test]
        fn of_a_name_below_a_module_file_is_unresolved() {
            let repository = repository(&["a/__init__.py", "a/b.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b.c", &[]),
                missing_module("a.b.c", &["a/__init__.py", "a/b.py"])
            );
        }

        #[test]
        fn of_a_missing_submodule_from_inside_the_package_skips_the_init_of_that_package() {
            let repository = repository(&["a/__init__.py", "a/other.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/other.py", "a.missing", &[]),
                missing_module("a.missing", &[])
            );
        }

        #[test]
        fn of_a_missing_submodule_keeps_the_matched_files_of_each_root() {
            let repository = repository(
                &["first/pkg/__init__.py", "second/pkg/__init__.py"],
                &["", "first", "second"],
            );

            assert_eq!(
                repository.resolve("app/main.py", "pkg.missing", &[]),
                missing_module(
                    "pkg.missing",
                    &["first/pkg/__init__.py", "second/pkg/__init__.py"]
                )
            );
        }

        #[test]
        fn ignores_tracked_paths_that_python_does_not_run() {
            let repository = repository(
                &[
                    "a/__init__.py",
                    "a/data.json",
                    "a/typed.pyi",
                    "docs/guide.md",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("x/main.py", "a.data", &[]),
                missing_module("a.data", &["a/__init__.py"])
            );
            assert_eq!(
                repository.resolve("x/main.py", "a.typed", &[]),
                missing_module("a.typed", &["a/__init__.py"])
            );
            assert_eq!(
                repository.resolve("x/main.py", "docs", &[]),
                external("docs")
            );
        }

        #[test]
        fn of_a_directory_with_a_dot_in_its_name_is_external() {
            let repository = repository(&["a.b/__init__.py", "a.b/c.py"], REPOSITORY_ROOT);

            assert_eq!(repository.resolve("x/main.py", "a.b.c", &[]), external("a"));
            assert_eq!(repository.resolve("x/main.py", "a.b", &[]), external("a"));
        }
    }

    mod root_order {
        use super::*;

        const TWO_ROOTS_WITH_THE_SAME_PACKAGE: &[&str] = &[
            "z/pkg/__init__.py",
            "z/pkg/mod.py",
            "a/pkg/__init__.py",
            "a/pkg/mod.py",
            "x/main.py",
        ];

        const BOTH_PACKAGES_AND_MODULES: &[&str] = &[
            "a/pkg/__init__.py",
            "a/pkg/mod.py",
            "z/pkg/__init__.py",
            "z/pkg/mod.py",
        ];

        #[test]
        fn absolute_import_links_the_package_of_each_root_when_the_roots_are_z_then_a() {
            let repository = repository(TWO_ROOTS_WITH_THE_SAME_PACKAGE, &["z", "a"]);

            assert_eq!(
                paths(&repository.resolve("x/main.py", "pkg.mod", &[])),
                path_set(BOTH_PACKAGES_AND_MODULES)
            );
        }

        #[test]
        fn absolute_import_links_the_package_of_each_root_when_the_roots_are_a_then_z() {
            let repository = repository(TWO_ROOTS_WITH_THE_SAME_PACKAGE, &["a", "z"]);

            assert_eq!(
                paths(&repository.resolve("x/main.py", "pkg.mod", &[])),
                path_set(BOTH_PACKAGES_AND_MODULES)
            );
        }

        #[test]
        fn from_import_of_a_submodule_links_the_module_of_each_root() {
            let repository = repository(TWO_ROOTS_WITH_THE_SAME_PACKAGE, &["z", "a"]);

            assert_eq!(
                paths(&repository.resolve("x/main.py", "pkg", &["mod"])),
                path_set(BOTH_PACKAGES_AND_MODULES)
            );
        }

        #[test]
        fn relative_import_links_the_module_of_each_root_that_has_the_package() {
            let repository = repository(TWO_ROOTS_WITH_THE_SAME_PACKAGE, &["z", "a"]);

            assert_eq!(
                paths(&repository.resolve("z/pkg/__init__.py", ".", &["mod"])),
                path_set(&["a/pkg/mod.py", "z/pkg/mod.py"])
            );
        }
    }

    mod script_importer {
        use super::*;

        #[test]
        fn script_importer_resolves_a_sibling_module() {
            let repository =
                repository(&["scripts/tool.py", "scripts/helper.py"], &["", "scripts"]);

            assert_eq!(
                repository.resolve("scripts/tool.py", "helper", &[]),
                files(&["scripts/helper.py"])
            );
        }

        #[test]
        fn script_importer_keeps_the_init_of_each_package_above_its_directory() {
            let repository = repository(
                &["a/__init__.py", "a/b/__init__.py", "a/b/c.py", "a/b/d.py"],
                &["", "a/b"],
            );

            assert_eq!(
                repository.resolve("a/b/c.py", "a.b.d", &[]),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/d.py"])
            );
        }
    }

    mod from_import {
        use super::*;

        const PACKAGE_WITH_SUBMODULES: &[&str] = &[
            "a/__init__.py",
            "a/b/__init__.py",
            "a/b/c.py",
            "a/b/d.py",
            "a/b/sub/__init__.py",
        ];

        #[test]
        fn of_a_submodule_adds_the_submodule_file() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b", &["c"]),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/c.py"])
            );
        }

        #[test]
        fn of_a_subpackage_adds_the_init_of_the_subpackage() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b", &["sub"]),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/sub/__init__.py"])
            );
        }

        #[test]
        fn of_an_attribute_returns_only_the_package_chain() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b", &["Thing"]),
                files(&["a/__init__.py", "a/b/__init__.py"])
            );
        }

        #[test]
        fn of_submodules_and_attributes_returns_the_union() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b", &["c", "Thing", "d"]),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/c.py", "a/b/d.py"])
            );
        }

        #[test]
        fn of_an_attribute_of_a_module_returns_the_chain_and_the_module() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b.c", &["Thing"]),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/c.py"])
            );
        }

        #[test]
        fn plain_import_of_a_package_returns_only_the_package_chain() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.b", &[]),
                files(&["a/__init__.py", "a/b/__init__.py"])
            );
        }

        #[test]
        fn of_a_submodule_from_the_package_of_the_importer_returns_only_the_submodule() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/d.py", "a.b", &["c"]),
                files(&["a/b/c.py"])
            );
        }
    }

    mod star_import {
        use super::*;

        const PACKAGE_WITH_SUBMODULES: &[&str] = &[
            "a/__init__.py",
            "a/other.py",
            "a/b/__init__.py",
            "a/b/c.py",
            "a/b/d.py",
            "a/b/sub/__init__.py",
            "a/b/sub/leaf.py",
        ];

        #[test]
        fn of_a_package_returns_the_chain_and_each_direct_submodule() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("x/main.py", "a.b"),
                files(&[
                    "a/__init__.py",
                    "a/b/__init__.py",
                    "a/b/c.py",
                    "a/b/d.py",
                    "a/b/sub/__init__.py"
                ])
            );
        }

        #[test]
        fn of_a_module_file_returns_the_chain_and_the_module() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("x/main.py", "a.other"),
                files(&["a/__init__.py", "a/other.py"])
            );
        }

        #[test]
        fn from_inside_the_package_skips_the_importer_and_its_package_chain() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("a/b/c.py", "a.b"),
                files(&["a/b/d.py", "a/b/sub/__init__.py"])
            );
        }

        #[test]
        fn with_a_relative_specifier_returns_each_direct_submodule_of_that_package() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("a/b/c.py", "."),
                files(&["a/b/d.py", "a/b/sub/__init__.py"])
            );
            assert_eq!(
                repository.resolve_star("a/b/c.py", ".sub"),
                files(&["a/b/sub/__init__.py", "a/b/sub/leaf.py"])
            );
        }

        #[test]
        fn with_a_relative_specifier_adds_no_init_of_the_package_that_the_dots_name() {
            let repository = repository(
                &["a/__init__.py", "a/mod.py", "a/ns/inner.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve_star("a/ns/inner.py", ".."),
                files(&["a/mod.py"])
            );
            assert_eq!(
                repository.resolve("a/ns/inner.py", "..", &["mod"]),
                files(&["a/mod.py"])
            );
        }

        #[test]
        fn adds_no_file_for_a_subdirectory_without_an_init() {
            let repository =
                repository(&["a/__init__.py", "a/mod.py", "a/ns/x.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("x/main.py", "a"),
                files(&["a/__init__.py", "a/mod.py"])
            );
        }

        #[test]
        fn returns_the_submodules_of_each_root_that_has_the_package() {
            let repository = repository(
                &[
                    "first/pkg/__init__.py",
                    "first/pkg/one.py",
                    "second/pkg/__init__.py",
                    "second/pkg/two.py",
                ],
                &["", "first", "second"],
            );

            assert_eq!(
                repository.resolve_star("app/main.py", "pkg"),
                files(&[
                    "first/pkg/__init__.py",
                    "first/pkg/one.py",
                    "second/pkg/__init__.py",
                    "second/pkg/two.py"
                ])
            );
        }

        #[test]
        fn reports_each_compiled_submodule() {
            let repository = repository(
                &["a/__init__.py", "a/fast.pyx", "a/slow.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve_star("x/main.py", "a"),
                compiled(&["a/fast.pyx"], &["a/__init__.py", "a/slow.py"])
            );
        }

        #[test]
        fn of_a_namespace_directory_adds_no_submodule() {
            let repository = repository(&["a/__init__.py", "a/ns/x.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("x/main.py", "a.ns"),
                files(&["a/__init__.py"])
            );
        }

        #[test]
        fn of_only_a_top_level_namespace_directory_is_external() {
            let repository = repository(&["docker/entrypoint.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("x/main.py", "docker"),
                external("docker")
            );
        }

        #[test]
        fn of_a_third_party_package_is_external() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("x/main.py", "requests"),
                external("requests")
            );
        }

        #[test]
        fn of_a_missing_module_is_unresolved_with_the_files_of_the_matched_prefix() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("x/main.py", "a.missing"),
                missing_module("a.missing", &["a/__init__.py"])
            );
        }

        #[test]
        fn above_the_top_level_package_is_unresolved() {
            let repository = repository(PACKAGE_WITH_SUBMODULES, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("a/b/c.py", "...."),
                beyond_top_level_package()
            );
        }
    }

    mod namespace_package {
        use super::*;

        #[test]
        fn resolves_each_submodule_in_the_root_that_has_it() {
            let repository = repository(
                &["first/ns/x.py", "second/ns/y.py"],
                &["", "first", "second"],
            );

            assert_eq!(
                repository.resolve("app/main.py", "ns.x", &[]),
                files(&["first/ns/x.py"])
            );
            assert_eq!(
                repository.resolve("app/main.py", "ns.y", &[]),
                files(&["second/ns/y.py"])
            );
            assert_eq!(
                repository.resolve("app/main.py", "ns", &["x", "y"]),
                files(&["first/ns/x.py", "second/ns/y.py"])
            );
        }

        #[test]
        fn relative_import_finds_a_submodule_in_another_portion_of_the_namespace_package() {
            let repository = repository(
                &["first/ns/x.py", "second/ns/y.py"],
                &["", "first", "second"],
            );

            assert_eq!(
                repository.resolve("first/ns/x.py", ".", &["y"]),
                files(&["second/ns/y.py"])
            );
        }

        #[test]
        fn relative_star_import_returns_the_submodules_of_each_portion_of_the_package() {
            let repository = repository(
                &[
                    "first/pkg/__init__.py",
                    "first/pkg/x.py",
                    "second/pkg/__init__.py",
                    "second/pkg/y.py",
                ],
                &["", "first", "second"],
            );

            assert_eq!(
                repository.resolve_star("first/pkg/x.py", "."),
                files(&["second/pkg/y.py"])
            );
        }

        #[test]
        fn miss_below_a_top_level_namespace_directory_is_external() {
            let repository = repository(&["ns/x.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("app/main.py", "ns.missing", &[]),
                external("ns")
            );
        }

        #[test]
        fn import_of_only_a_top_level_namespace_directory_is_external() {
            let repository = repository(&["docker/entrypoint.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("app/main.py", "docker", &[]),
                external("docker")
            );
        }

        #[test]
        fn missing_name_from_a_top_level_namespace_directory_is_external() {
            let repository = repository(&["docker/entrypoint.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("app/main.py", "docker", &["APIClient"]),
                external("docker")
            );
        }

        #[test]
        fn miss_below_a_regular_package_in_a_namespace_directory_is_unresolved() {
            let repository = repository(&["ns/sub/__init__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("app/main.py", "ns.sub.missing", &[]),
                missing_module("ns.sub.missing", &["ns/sub/__init__.py"])
            );
        }

        #[test]
        fn missing_name_from_a_namespace_directory_in_a_regular_package_is_unresolved() {
            let repository = repository(&["a/__init__.py", "a/ns/x.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("app/main.py", "a.ns", &["missing"]),
                missing_module("a.ns.missing", &["a/__init__.py"])
            );
        }

        #[test]
        fn from_namespace_package_reports_the_first_missing_name() {
            let repository = repository(&["a/__init__.py", "a/ns/x.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("m.py", "a.ns", &["x", "m1", "m2"]),
                missing_module("a.ns.m1", &["a/__init__.py", "a/ns/x.py"])
            );
        }

        #[test]
        fn namespace_directory_in_a_regular_package_adds_no_file() {
            let repository = repository(&["a/__init__.py", "a/ns/x.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("app/main.py", "a.ns.x", &[]),
                files(&["a/__init__.py", "a/ns/x.py"])
            );
            assert_eq!(
                repository.resolve("app/main.py", "a", &["ns"]),
                files(&["a/__init__.py"])
            );
        }
    }

    mod relative_import {
        use super::*;

        const DEEP_PACKAGE: &[&str] = &[
            "a/__init__.py",
            "a/level_three.py",
            "a/b/__init__.py",
            "a/b/level_two.py",
            "a/b/c/__init__.py",
            "a/b/c/mod.py",
            "a/b/c/level_one.py",
            "a/b/c/sub/__init__.py",
            "a/b/c/sub/leaf.py",
        ];

        #[test]
        fn with_one_dot_from_a_module_resolves_in_the_package_of_the_module() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/mod.py", ".", &["level_one"]),
                files(&["a/b/c/level_one.py"])
            );
        }

        #[test]
        fn with_two_dots_from_a_module_resolves_in_the_parent_package() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/mod.py", "..", &["level_two"]),
                files(&["a/b/level_two.py"])
            );
        }

        #[test]
        fn with_three_dots_from_a_module_resolves_two_packages_up() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/mod.py", "...", &["level_three"]),
                files(&["a/level_three.py"])
            );
        }

        #[test]
        fn with_one_dot_from_an_init_resolves_in_the_package_of_that_init() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/__init__.py", ".", &["level_one"]),
                files(&["a/b/c/level_one.py"])
            );
        }

        #[test]
        fn with_two_dots_from_an_init_resolves_in_the_parent_package() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/__init__.py", "..", &["level_two"]),
                files(&["a/b/level_two.py"])
            );
        }

        #[test]
        fn with_three_dots_from_an_init_resolves_two_packages_up() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/__init__.py", "...", &["level_three"]),
                files(&["a/level_three.py"])
            );
        }

        #[test]
        fn with_a_module_path_after_the_dots_resolves_that_module() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/mod.py", "..level_two", &["Thing"]),
                files(&["a/b/level_two.py"])
            );
            assert_eq!(
                repository.resolve("a/b/c/mod.py", ".sub", &["leaf"]),
                files(&["a/b/c/sub/__init__.py", "a/b/c/sub/leaf.py"])
            );
            assert_eq!(
                repository.resolve("a/b/level_two.py", ".c.sub.leaf", &["Thing"]),
                files(&[
                    "a/b/c/__init__.py",
                    "a/b/c/sub/__init__.py",
                    "a/b/c/sub/leaf.py"
                ])
            );
        }

        #[test]
        fn above_the_top_level_package_is_unresolved() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/mod.py", "....", &["anything"]),
                beyond_top_level_package()
            );
            assert_eq!(
                repository.resolve("a/b/c/__init__.py", "....", &["anything"]),
                beyond_top_level_package()
            );
            assert_eq!(
                repository.resolve("a/b/c/mod.py", ".....far", &["anything"]),
                beyond_top_level_package()
            );
        }

        #[test]
        fn from_a_module_in_a_root_directory_is_unresolved() {
            let repository = repository(&["main.py", "helper.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("main.py", ".", &["helper"]),
                beyond_top_level_package()
            );
        }

        #[test]
        fn resolves_when_one_root_makes_the_target_directory_a_package() {
            let repository = repository(
                &[
                    "tests/__init__.py",
                    "tests/helpers.py",
                    "tests/unit/__init__.py",
                    "tests/unit/test_a.py",
                ],
                &["", "tests"],
            );

            assert_eq!(
                repository.resolve("tests/unit/test_a.py", "..", &["helpers"]),
                files(&["tests/helpers.py"])
            );
        }

        #[test]
        fn of_an_attribute_of_the_package_of_the_importer_returns_no_file() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/mod.py", ".", &["CONSTANT"]),
                files(&[])
            );
        }

        #[test]
        fn of_a_missing_module_is_unresolved() {
            let repository = repository(DEEP_PACKAGE, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("a/b/c/mod.py", ".missing", &["Thing"]),
                missing_module(".missing", &[])
            );
            assert_eq!(
                repository.resolve("a/b/c/mod.py", "..level_two.deeper", &["Thing"]),
                missing_module("..level_two.deeper", &["a/b/level_two.py"])
            );
        }

        #[test]
        fn of_a_missing_name_from_a_directory_without_an_init_is_unresolved() {
            let repository = repository(&["scripts/tool.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("scripts/tool.py", ".", &["helper"]),
                missing_module(".helper", &[])
            );
        }
    }

    mod compiled_module {
        use super::*;

        #[test]
        fn cython_source_without_a_python_file_is_compiled() {
            let repository = repository(&["a/__init__.py", "a/fast.pyx"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.fast", &[]),
                compiled(&["a/fast.pyx"], &["a/__init__.py"])
            );
        }

        #[test]
        fn extension_file_with_an_interpreter_tag_is_compiled() {
            let repository = repository(
                &["a/__init__.py", "a/fast.cpython-312-x86_64-linux-gnu.so"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("x/main.py", "a.fast", &[]),
                compiled(
                    &["a/fast.cpython-312-x86_64-linux-gnu.so"],
                    &["a/__init__.py"]
                )
            );
        }

        #[test]
        fn each_extension_suffix_is_a_compiled_candidate() {
            for extension_file in [
                "a/fast.abi3.so",
                "a/fast.so",
                "a/fast.pyd",
                "a/fast.cp312-win_amd64.pyd",
            ] {
                let repository = repository(&["a/__init__.py", extension_file], REPOSITORY_ROOT);

                assert_eq!(
                    repository.resolve("x/main.py", "a.fast", &[]),
                    compiled(&[extension_file], &["a/__init__.py"])
                );
            }
        }

        #[test]
        fn extension_file_next_to_a_python_file_keeps_the_python_file() {
            let repository = repository(
                &[
                    "a/__init__.py",
                    "a/fast.py",
                    "a/fast.cpython-312-x86_64-linux-gnu.so",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("x/main.py", "a.fast", &[]),
                compiled(
                    &["a/fast.cpython-312-x86_64-linux-gnu.so"],
                    &["a/__init__.py", "a/fast.py"]
                )
            );
        }

        #[test]
        fn each_compiled_candidate_of_one_module_is_reported() {
            let repository = repository(
                &[
                    "a/__init__.py",
                    "a/fast.pyx",
                    "a/fast.cpython-312-x86_64-linux-gnu.so",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("x/main.py", "a.fast", &[]),
                compiled(
                    &["a/fast.cpython-312-x86_64-linux-gnu.so", "a/fast.pyx"],
                    &["a/__init__.py"]
                )
            );
        }

        #[test]
        fn from_import_of_a_compiled_submodule_keeps_the_other_names() {
            let repository = repository(
                &["a/__init__.py", "a/fast.pyx", "a/slow.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("x/main.py", "a", &["fast", "slow"]),
                compiled(&["a/fast.pyx"], &["a/__init__.py", "a/slow.py"])
            );
        }

        #[test]
        fn compiled_init_of_a_package_is_reported() {
            let repository = repository(&["a/__init__.pyx", "a/mod.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.mod", &[]),
                compiled(&["a/__init__.pyx"], &["a/mod.py"])
            );
        }

        #[test]
        fn miss_below_a_compiled_module_is_unresolved() {
            let repository = repository(&["a/__init__.py", "a/fast.pyx"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.fast.inner", &[]),
                missing_module_with_compiled("a.fast.inner", &["a/__init__.py"], &["a/fast.pyx"])
            );
        }

        #[test]
        fn miss_below_a_compiled_init_keeps_the_compiled_candidate() {
            let repository = repository(&["a/__init__.pyx"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.missing", &[]),
                missing_module_with_compiled("a.missing", &[], &["a/__init__.pyx"])
            );
        }

        #[test]
        fn shared_library_with_a_version_suffix_is_not_a_module() {
            let repository = repository(&["a/__init__.py", "a/fast.so.1"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("x/main.py", "a.fast", &[]),
                missing_module("a.fast", &["a/__init__.py"])
            );
        }
    }

    mod string_target {
        use super::*;

        #[test]
        fn resolves_the_longest_prefix_that_is_a_module() {
            let repository = repository(&["a/__init__.py", "a/b.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_b.py", "a.b.C.method"),
                files(&["a/__init__.py", "a/b.py"])
            );
        }

        #[test]
        fn adds_the_module_file_of_each_prefix_that_exists() {
            let repository = repository(
                &["a/__init__.py", "a/pk2/__init__.py", "a/pk2/K.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve_string_target("tests/test_k.py", "a.pk2.K.f"),
                files(&["a/__init__.py", "a/pk2/K.py", "a/pk2/__init__.py"])
            );
        }

        #[test]
        fn treats_the_names_after_the_last_module_as_attributes() {
            let repository = repository(&["a/__init__.py", "a/pk2/__init__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_k.py", "a.pk2.K.f"),
                files(&["a/__init__.py", "a/pk2/__init__.py"])
            );
        }

        #[test]
        fn keeps_the_module_file_and_the_package_of_the_same_prefix() {
            let repository = repository(
                &["a/__init__.py", "a/b.py", "a/b/__init__.py", "a/b/C.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve_string_target("tests/test_b.py", "a.b.C.method"),
                files(&["a/__init__.py", "a/b.py", "a/b/C.py", "a/b/__init__.py"])
            );
        }

        #[test]
        fn without_a_first_party_top_level_name_is_external() {
            let repository = repository(&["a/__init__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "os.path.join"),
                external("os")
            );
        }

        #[test]
        fn below_only_a_top_level_namespace_directory_is_external() {
            let repository = repository(&["docker/entrypoint.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "docker.APIClient.build"),
                external("docker")
            );
        }

        #[test]
        fn below_a_namespace_directory_in_a_regular_package_is_unresolved() {
            let repository = repository(&["a/__init__.py", "a/ns/x.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "a.ns.Thing"),
                missing_module("a.ns.Thing", &["a/__init__.py"])
            );
        }

        #[test]
        fn skips_the_importer_and_the_init_of_its_package() {
            let repository = repository(&["tests/__init__.py", "tests/test_a.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "tests.test_a.helper"),
                files(&[])
            );
        }

        #[test]
        fn from_a_directory_without_an_init_keeps_the_init_of_the_package_above() {
            let repository = repository(
                &["a/__init__.py", "a/b.py", "a/tests/test_b.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve_string_target("a/tests/test_b.py", "a.b.run"),
                files(&["a/__init__.py", "a/b.py"])
            );
        }

        #[test]
        fn accepts_a_directory_with_a_dash_in_its_name() {
            let repository = repository(&["my-pkg/__init__.py", "my-pkg/mod.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "my-pkg.mod"),
                files(&["my-pkg/__init__.py", "my-pkg/mod.py"])
            );
        }

        #[test]
        fn does_not_accept_a_directory_with_a_dot_in_its_name() {
            let repository = repository(&["a.b/__init__.py", "a.b/c.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "a.b.c"),
                external("a")
            );
        }

        #[test]
        fn import_module_target_with_a_missing_tail_is_unresolved() {
            let repository = repository(&["a/__init__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_module_target("tests/test_a.py", "a.missing"),
                missing_module("a.missing", &["a/__init__.py"])
            );
            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "a.missing"),
                files(&["a/__init__.py"])
            );
        }

        #[test]
        fn import_module_target_returns_the_files_of_the_module() {
            let repository = repository(&["a/__init__.py", "a/b.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_module_target("tests/test_a.py", "a.b"),
                files(&["a/__init__.py", "a/b.py"])
            );
        }

        #[test]
        fn import_module_target_below_a_module_file_is_unresolved() {
            let repository = repository(&["a/__init__.py", "a/b.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_module_target("tests/test_a.py", "a.b.C"),
                missing_module("a.b.C", &["a/__init__.py", "a/b.py"])
            );
        }

        #[test]
        fn string_target_with_a_leading_dot_resolves_relative_to_the_importer() {
            let repository = repository(&["a/__init__.py", "a/c.py", "a/m.py"], REPOSITORY_ROOT);

            for kind in [StringTargetKind::Module, StringTargetKind::Attribute] {
                assert_eq!(
                    repository.resolve_target("a/m.py", ".c", kind),
                    files(&["a/c.py"])
                );
                assert_eq!(
                    repository.resolve_target("a/m.py", ".missing", kind),
                    missing_module(".missing", &[])
                );
            }
        }

        #[test]
        fn colon_target_resolves_the_module_before_the_colon() {
            let repository = repository(&["a/__init__.py", "a/b.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/t.py", "a.b:C.f"),
                files(&["a/__init__.py", "a/b.py"])
            );
            assert_eq!(
                repository.resolve_string_target("tests/t.py", "a.missing:C.f"),
                missing_module("a.missing", &["a/__init__.py"])
            );
        }

        #[test]
        fn colon_target_with_an_empty_module_is_not_external() {
            let repository = repository(&["a/__init__.py"], REPOSITORY_ROOT);

            for target in [":C", ":C.f"] {
                assert_eq!(
                    repository.resolve_string_target("tests/t.py", target),
                    empty_module_name(),
                    "{target}"
                );
            }
        }

        #[test]
        fn empty_target_is_not_external() {
            let repository = repository(&["a/__init__.py"], REPOSITORY_ROOT);

            for kind in [StringTargetKind::Module, StringTargetKind::Attribute] {
                assert_eq!(
                    repository.resolve_target("tests/t.py", "", kind),
                    empty_module_name()
                );
            }
        }

        #[test]
        fn reports_a_compiled_module_and_keeps_the_python_files() {
            let repository = repository(&["a/__init__.py", "a/fast.pyx"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_string_target("tests/test_a.py", "a.fast.run"),
                compiled(&["a/fast.pyx"], &["a/__init__.py"])
            );
        }
    }

    mod main_module {
        use super::*;

        #[test]
        fn main_module_of_a_package_adds_its_main_file() {
            let repository = repository(&["tool/__init__.py", "tool/__main__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_main_module("tests/test_cli.py", "tool"),
                files(&["tool/__init__.py", "tool/__main__.py"])
            );
        }

        #[test]
        fn of_a_subpackage_adds_only_the_main_file_of_the_subpackage() {
            let repository = repository(
                &[
                    "a/__init__.py",
                    "a/__main__.py",
                    "a/b/__init__.py",
                    "a/b/__main__.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve_main_module("tests/test_cli.py", "a.b"),
                files(&["a/__init__.py", "a/b/__init__.py", "a/b/__main__.py"])
            );
        }

        #[test]
        fn of_a_module_file_adds_no_main_file() {
            let repository = repository(
                &["a/__init__.py", "a/__main__.py", "a/b.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve_main_module("tests/test_cli.py", "a.b"),
                files(&["a/__init__.py", "a/b.py"])
            );
        }

        #[test]
        fn of_a_namespace_package_adds_its_main_file() {
            let repository = repository(&["ns/__main__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_main_module("tests/test_cli.py", "ns"),
                files(&["ns/__main__.py"])
            );
        }

        #[test]
        fn of_a_compiled_main_file_is_reported() {
            let repository =
                repository(&["tool/__init__.py", "tool/__main__.pyx"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_main_module("tests/test_cli.py", "tool"),
                compiled(&["tool/__main__.pyx"], &["tool/__init__.py"])
            );
        }

        #[test]
        fn of_a_missing_module_is_unresolved() {
            let repository = repository(&["a/__init__.py", "a/__main__.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_main_module("tests/test_cli.py", "a.missing"),
                missing_module("a.missing", &["a/__init__.py"])
            );
        }
    }

    mod identifier_normalization {
        use super::*;

        const FULLWIDTH_FOO: &str = "ｆｏｏ";
        const FULLWIDTH_PKG: &str = "ｐkg";
        const FULLWIDTH_MOD: &str = "ｍod";
        const FULLWIDTH_NUMPY: &str = "ｎｕｍｐｙ";

        fn repository_with_foo_and_pkg() -> Repository {
            repository(
                &["foo.py", "pkg/__init__.py", "pkg/mod.py"],
                REPOSITORY_ROOT,
            )
        }

        #[test]
        fn statement_names_use_nfkc_and_string_targets_do_not() {
            let repository = repository_with_foo_and_pkg();

            assert_eq!(
                repository.resolve("m.py", FULLWIDTH_FOO, &[]),
                files(&["foo.py"])
            );
            assert_eq!(
                repository.resolve("m.py", FULLWIDTH_PKG, &[FULLWIDTH_MOD]),
                files(&["pkg/__init__.py", "pkg/mod.py"])
            );
            assert_eq!(
                repository.resolve_module_target("m.py", FULLWIDTH_FOO),
                external(FULLWIDTH_FOO)
            );
        }

        #[test]
        fn string_targets_of_each_kind_keep_the_name_unchanged() {
            let repository = repository_with_foo_and_pkg();
            let colon_target = format!("{FULLWIDTH_FOO}:C");
            let dotted_target = format!("{FULLWIDTH_PKG}.mod.C");

            assert_eq!(
                repository.resolve_string_target("m.py", FULLWIDTH_FOO),
                external(FULLWIDTH_FOO)
            );
            assert_eq!(
                repository.resolve_string_target("m.py", &colon_target),
                external(FULLWIDTH_FOO)
            );
            assert_eq!(
                repository.resolve_string_target("m.py", &dotted_target),
                external(FULLWIDTH_PKG)
            );
            assert_eq!(
                repository.resolve_main_module("m.py", FULLWIDTH_FOO),
                external(FULLWIDTH_FOO)
            );
        }

        #[test]
        fn star_import_uses_nfkc() {
            let repository = repository_with_foo_and_pkg();

            assert_eq!(
                repository.resolve_star("m.py", FULLWIDTH_PKG),
                files(&["pkg/__init__.py", "pkg/mod.py"])
            );
        }

        #[test]
        fn relative_import_uses_nfkc() {
            let repository = repository_with_foo_and_pkg();
            let specifier = format!(".{FULLWIDTH_MOD}");

            assert_eq!(
                repository.resolve("pkg/__init__.py", &specifier, &[]),
                files(&["pkg/mod.py"])
            );
        }

        #[test]
        fn external_import_reports_the_normalized_top_level_name() {
            let repository = repository_with_foo_and_pkg();

            assert_eq!(
                repository.resolve("m.py", FULLWIDTH_NUMPY, &[]),
                external("numpy")
            );
        }
    }

    mod package_outside_roots {
        use super::*;

        const PACKAGE_IN_A_LIBRARY_DIRECTORY: &[&str] = &[
            "lib/pkg/__init__.py",
            "lib/pkg/sub/__init__.py",
            "lib/pkg/sub/m.py",
            "lib/pkg/other.py",
            "tests/t.py",
        ];

        #[test]
        fn import_of_a_package_below_a_directory_that_is_not_a_root_is_unresolved() {
            let repository = repository(&["lib/pkg/__init__.py", "tests/t.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "pkg", &[]),
                package_outside_roots(&["lib/pkg/__init__.py"])
            );
        }

        #[test]
        fn returns_the_init_chain_and_the_leaf() {
            let repository = repository(PACKAGE_IN_A_LIBRARY_DIRECTORY, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "pkg.sub.m", &[]),
                package_outside_roots(&[
                    "lib/pkg/__init__.py",
                    "lib/pkg/sub/__init__.py",
                    "lib/pkg/sub/m.py"
                ])
            );
        }

        #[test]
        fn returns_the_files_that_run_before_a_missing_module() {
            let repository = repository(PACKAGE_IN_A_LIBRARY_DIRECTORY, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "pkg.sub.missing", &[]),
                package_outside_roots(&["lib/pkg/__init__.py", "lib/pkg/sub/__init__.py"])
            );
        }

        #[test]
        fn returns_the_files_of_each_candidate_directory() {
            let repository = repository(
                &[
                    "lib/pkg/__init__.py",
                    "vendor/pkg/__init__.py",
                    "vendor/pkg/m.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/t.py", "pkg.m", &[]),
                package_outside_roots(&[
                    "lib/pkg/__init__.py",
                    "vendor/pkg/__init__.py",
                    "vendor/pkg/m.py"
                ])
            );
        }

        #[test]
        fn returns_the_submodule_of_a_from_import_name() {
            let repository = repository(PACKAGE_IN_A_LIBRARY_DIRECTORY, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "pkg", &["other", "attribute"]),
                package_outside_roots(&["lib/pkg/__init__.py", "lib/pkg/other.py"])
            );
        }

        #[test]
        fn returns_each_submodule_of_a_star_import() {
            let repository = repository(PACKAGE_IN_A_LIBRARY_DIRECTORY, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_star("tests/t.py", "pkg"),
                package_outside_roots(&[
                    "lib/pkg/__init__.py",
                    "lib/pkg/other.py",
                    "lib/pkg/sub/__init__.py"
                ])
            );
        }

        #[test]
        fn applies_to_a_module_target_an_attribute_target_and_a_main_module() {
            let repository = repository(PACKAGE_IN_A_LIBRARY_DIRECTORY, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve_module_target("tests/t.py", "pkg.other"),
                package_outside_roots(&["lib/pkg/__init__.py", "lib/pkg/other.py"])
            );
            assert_eq!(
                repository.resolve_string_target("tests/t.py", "pkg.other.function"),
                package_outside_roots(&["lib/pkg/__init__.py", "lib/pkg/other.py"])
            );
            assert_eq!(
                repository.resolve_main_module("tests/t.py", "pkg.sub"),
                package_outside_roots(&["lib/pkg/__init__.py", "lib/pkg/sub/__init__.py"])
            );
        }

        #[test]
        fn returns_the_compiled_candidates_of_the_package() {
            let repository = repository(
                &["lib/pkg/__init__.py", "lib/pkg/fast.so", "lib/pkg/fast.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/t.py", "pkg.fast", &[]),
                package_outside_roots_with_compiled(
                    &["lib/pkg/__init__.py", "lib/pkg/fast.py"],
                    &["lib/pkg/fast.so"]
                )
            );
        }

        #[test]
        fn skips_the_init_of_the_package_chain_of_the_importer() {
            let repository = repository(
                &["lib/pkg/__init__.py", "lib/pkg/a.py", "lib/pkg/b.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("lib/pkg/a.py", "pkg.b", &[]),
                package_outside_roots(&["lib/pkg/b.py"])
            );
        }

        #[test]
        fn namespace_package_outside_the_roots_is_unresolved_when_the_path_reaches_code() {
            let repository = repository(
                &["backend/app/api/routes.py", "backend/tests/test_routes.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("backend/tests/test_routes.py", "app.api.routes", &[]),
                package_outside_roots(&["backend/app/api/routes.py"])
            );
        }

        #[test]
        fn namespace_package_outside_the_roots_stays_external_when_the_path_reaches_no_code() {
            let repository = repository(
                &["backend/app/api/routes.py", "backend/tests/test_routes.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("backend/tests/test_routes.py", "app.api", &[]),
                external("app")
            );
            assert_eq!(
                repository.resolve("backend/tests/test_routes.py", "app", &[]),
                external("app")
            );
        }

        #[test]
        fn module_file_in_an_ancestor_directory_is_unresolved() {
            let repository = repository(
                &["backend/main.py", "backend/tests/test_api.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("backend/tests/test_api.py", "main", &["app"]),
                package_outside_roots(&["backend/main.py"])
            );
        }

        #[test]
        fn merges_the_files_of_an_ancestor_directory_into_a_result_with_a_diagnostic() {
            let repository = repository(
                &[
                    "app/__init__.py",
                    "tests/app/__init__.py",
                    "tests/app/extra.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/t.py", "app.extra", &[]),
                missing_module(
                    "app.extra",
                    &[
                        "app/__init__.py",
                        "tests/app/__init__.py",
                        "tests/app/extra.py"
                    ]
                )
            );
        }

        #[test]
        fn merges_the_compiled_paths_of_an_ancestor_directory() {
            let repository = repository(
                &[
                    "pkg/__init__.py",
                    "pkg/fast.py",
                    "tests/pkg/__init__.py",
                    "tests/pkg/fast.so",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/t.py", "pkg.fast", &[]),
                compiled(
                    &["tests/pkg/fast.so"],
                    &["pkg/__init__.py", "pkg/fast.py", "tests/pkg/__init__.py"]
                )
            );
        }

        #[test]
        fn searches_an_ancestor_directory_that_is_a_regular_package() {
            let repository = repository(
                &["tests/__init__.py", "tests/helpers.py", "tests/test_a.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/test_a.py", "helpers", &[]),
                package_outside_roots(&["tests/helpers.py"])
            );
        }

        #[test]
        fn module_file_in_the_working_directory_package_is_unresolved() {
            let repository = repository(
                &[
                    "backend/__init__.py",
                    "backend/main.py",
                    "backend/tests/test_api.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("backend/tests/test_api.py", "main", &[]),
                package_outside_roots(&["backend/main.py"])
            );
        }

        #[test]
        fn package_in_a_directory_with_init_outside_the_roots_is_unresolved() {
            let repository = repository(
                &[
                    "apps/__init__.py",
                    "apps/users/__init__.py",
                    "apps/users/models.py",
                    "tests/test_users.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/test_users.py", "users.models", &[]),
                package_outside_roots(&["apps/users/__init__.py", "apps/users/models.py"])
            );
        }

        #[test]
        fn package_below_the_working_directory_package_of_the_importer_is_unresolved() {
            let repository = repository(
                &[
                    "services/api/__init__.py",
                    "services/api/app/__init__.py",
                    "services/api/app/models.py",
                    "services/api/tests/test_a.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("services/api/tests/test_a.py", "app.models", &[]),
                package_outside_roots(&[
                    "services/api/app/__init__.py",
                    "services/api/app/models.py"
                ])
            );
        }

        #[test]
        fn keeps_the_package_outside_the_roots_when_an_ancestor_has_the_same_name() {
            let repository = repository(
                &[
                    "libs/common/__init__.py",
                    "services/a/common.py",
                    "services/a/tests/test_x.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("services/a/tests/test_x.py", "common", &[]),
                package_outside_roots(&["libs/common/__init__.py", "services/a/common.py"])
            );
        }

        #[test]
        fn searches_a_standard_library_name_in_an_ancestor_directory() {
            let repository = repository(
                &["backend/json/__init__.py", "backend/tests/t.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("backend/tests/t.py", "json", &[]),
                package_outside_roots(&["backend/json/__init__.py"])
            );
        }

        #[test]
        fn subpackage_with_a_third_party_name_is_unresolved() {
            let repository = repository(
                &[
                    "pkg/__init__.py",
                    "pkg/integrations/__init__.py",
                    "pkg/integrations/celery/__init__.py",
                    "tests/test_tasks.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/test_tasks.py", "celery", &[]),
                package_outside_roots(&["pkg/integrations/celery/__init__.py"])
            );
        }

        #[test]
        fn import_inside_a_subpackage_with_a_third_party_name_is_external() {
            let repository = repository(
                &[
                    "pkg/__init__.py",
                    "pkg/integrations/__init__.py",
                    "pkg/integrations/celery/__init__.py",
                    "pkg/integrations/celery/tasks.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("pkg/integrations/celery/tasks.py", "celery", &[]),
                external("celery")
            );
        }

        #[test]
        fn reports_a_package_with_a_standard_library_name() {
            let repository = repository(
                &["tools/json/__init__.py", "tools/json/m.py"],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/t.py", "json", &[]),
                package_outside_roots(&["tools/json/__init__.py"])
            );
            assert_eq!(
                repository.resolve("tests/t.py", "json.decoder", &["JSONDecoder"]),
                package_outside_roots(&["tools/json/__init__.py"])
            );
        }

        #[test]
        fn reports_a_package_in_a_hidden_directory_site_packages_or_node_modules() {
            for tracked in [
                ".venv/lib/python3.13/site-packages/pkg/__init__.py",
                "env/lib/python3.13/site-packages/pkg/__init__.py",
                "node_modules/tool/pkg/__init__.py",
                ".hidden/pkg/__init__.py",
                "tools/.cache/pkg/__init__.py",
            ] {
                let repository = repository(&[tracked], REPOSITORY_ROOT);

                assert_eq!(
                    repository.resolve("tests/t.py", "pkg", &[]),
                    package_outside_roots(&[tracked]),
                    "{tracked}"
                );
            }
        }

        #[test]
        fn reports_a_module_file_and_a_namespace_directory_that_reach_code() {
            let repository =
                repository(&["lib/single.py", "lib/namespace/part.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "single", &[]),
                package_outside_roots(&["lib/single.py"])
            );
            assert_eq!(
                repository.resolve("tests/t.py", "namespace.part", &[]),
                package_outside_roots(&["lib/namespace/part.py"])
            );
            assert_eq!(
                repository.resolve("tests/t.py", "namespace", &["part"]),
                package_outside_roots(&["lib/namespace/part.py"])
            );
        }

        #[test]
        fn reports_a_compiled_module_outside_the_roots() {
            let repository = repository(&["lib/fast.so"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "fast", &[]),
                package_outside_roots_with_compiled(&[], &["lib/fast.so"])
            );
        }

        #[test]
        fn reports_a_module_file_and_a_package_with_the_same_name_once() {
            let repository = repository(
                &[
                    "lib/shared.py",
                    "lib/shared/__init__.py",
                    "vendor/shared.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("tests/t.py", "shared", &[]),
                package_outside_roots(&[
                    "lib/shared.py",
                    "lib/shared/__init__.py",
                    "vendor/shared.py"
                ])
            );
        }

        #[test]
        fn leaves_a_namespace_directory_and_a_stub_only_directory_external() {
            let repository = repository(
                &["lib/namespace/part.py", "lib/pkg/__init__.pyi"],
                REPOSITORY_ROOT,
            );

            for name in ["namespace", "pkg"] {
                assert_eq!(
                    repository.resolve("tests/t.py", name, &[]),
                    external(name),
                    "{name}"
                );
            }
        }

        #[test]
        fn does_not_change_an_import_that_a_root_resolves() {
            let repository = repository(
                &["lib/pkg/__init__.py", "vendor/pkg/__init__.py"],
                &["", "lib"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "pkg", &[]),
                files(&["lib/pkg/__init__.py"])
            );
        }

        #[test]
        fn adds_the_package_outside_the_roots_to_a_missing_module_of_a_root() {
            let repository = repository(
                &["lib/pkg/__init__.py", "vendor/pkg/__init__.py"],
                &["", "lib"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "pkg.missing", &[]),
                missing_module(
                    "pkg.missing",
                    &["lib/pkg/__init__.py", "vendor/pkg/__init__.py"]
                )
            );
        }

        #[test]
        fn does_not_change_a_package_that_is_directly_below_a_root() {
            let repository = repository(&["lib/pkg/__init__.py"], &["", "lib"]);

            assert_eq!(
                repository.resolve("tests/t.py", "pkg", &[]),
                files(&["lib/pkg/__init__.py"])
            );
        }

        #[test]
        fn does_not_change_a_name_without_a_package() {
            let repository = repository(PACKAGE_IN_A_LIBRARY_DIRECTORY, REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "requests", &[]),
                external("requests")
            );
        }

        #[test]
        fn merges_a_namespace_portion_outside_the_roots_into_a_missing_module() {
            let repository = repository(&["ns/a.py", "lib/ns/b.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "ns", &["a", "b"]),
                missing_module("ns.b", &["lib/ns/b.py", "ns/a.py"])
            );
        }

        #[test]
        fn merges_a_nested_namespace_portion_outside_the_roots_into_a_missing_module() {
            let repository = repository(&["ns/sub/a.py", "lib/ns/sub/b.py"], REPOSITORY_ROOT);

            assert_eq!(
                repository.resolve("tests/t.py", "ns.sub", &["a", "b"]),
                missing_module("ns.sub.b", &["lib/ns/sub/b.py", "ns/sub/a.py"])
            );
        }

        #[test]
        fn merges_a_namespace_portion_outside_the_roots_when_a_source_root_has_the_other_portion() {
            let repository = repository(&["src/acme/core.py", "plugins/acme/ext.py"], &["", "src"]);

            assert_eq!(
                repository.resolve("tests/t.py", "acme", &["core", "ext"]),
                missing_module("acme.ext", &["plugins/acme/ext.py", "src/acme/core.py"])
            );
        }

        #[test]
        fn adds_a_portion_outside_the_roots_to_a_from_import_of_a_regular_package() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/ext.py",
                ],
                &["", "src"],
            );
            let expected = files(&[
                "plugins/acme/__init__.py",
                "plugins/acme/ext.py",
                "src/acme/__init__.py",
            ]);

            assert_eq!(repository.resolve("tests/t.py", "acme", &["ext"]), expected);
            assert_eq!(
                repository.resolve_string_target("tests/t.py", "acme.ext.V"),
                expected
            );
        }

        #[test]
        fn adds_a_portion_outside_the_roots_to_a_from_import_below_a_regular_package() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/sub/__init__.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/sub/__init__.py",
                    "plugins/acme/sub/ext.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "acme.sub", &["ext"]),
                files(&[
                    "plugins/acme/__init__.py",
                    "plugins/acme/sub/__init__.py",
                    "plugins/acme/sub/ext.py",
                    "src/acme/__init__.py",
                    "src/acme/sub/__init__.py",
                ])
            );
        }

        #[test]
        fn leaves_a_from_import_of_a_regular_package_without_a_portion_that_has_the_name() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/other.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "acme", &["ext"]),
                files(&["src/acme/__init__.py"])
            );
            assert_eq!(
                repository.resolve_string_target("tests/t.py", "acme.ext.V"),
                files(&["src/acme/__init__.py"])
            );
        }

        #[test]
        fn relative_import_finds_a_portion_outside_the_roots() {
            let repository = repository(&["src/acme/core.py", "plugins/acme/ext.py"], &["", "src"]);

            assert!(
                paths(&repository.resolve("plugins/acme/ext.py", ".core", &["V"]))
                    .contains("src/acme/core.py")
            );
            assert!(
                paths(&repository.resolve("src/acme/core.py", ".", &["ext"]))
                    .contains("plugins/acme/ext.py")
            );
        }

        #[test]
        fn relative_import_in_a_regular_package_finds_a_portion_outside_the_roots() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/ext.py",
                ],
                &["", "src"],
            );

            assert!(
                paths(&repository.resolve("src/acme/core.py", ".ext", &["V"]))
                    .contains("plugins/acme/ext.py")
            );
        }

        #[test]
        fn relative_star_import_and_string_target_find_a_portion_outside_the_roots() {
            let repository = repository(&["src/acme/core.py", "plugins/acme/ext.py"], &["", "src"]);

            assert!(
                paths(&repository.resolve_star("plugins/acme/ext.py", ".core"))
                    .contains("src/acme/core.py")
            );
            assert!(
                paths(&repository.resolve_module_target("plugins/acme/ext.py", ".core"))
                    .contains("src/acme/core.py")
            );
            assert!(
                paths(&repository.resolve_string_target("plugins/acme/ext.py", ".core.V"))
                    .contains("src/acme/core.py")
            );
        }

        #[test]
        fn leaves_a_relative_miss_without_a_portion_outside_the_roots_unchanged() {
            let repository = repository(&["src/acme/core.py", "plugins/acme/ext.py"], &["", "src"]);

            assert_eq!(
                repository.resolve("src/acme/core.py", ".missing", &[]),
                missing_module(".missing", &[])
            );
        }

        #[test]
        fn relative_from_import_in_a_regular_package_finds_a_portion_outside_the_roots() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/ext.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("src/acme/core.py", ".", &["ext"]),
                files(&["plugins/acme/__init__.py", "plugins/acme/ext.py"])
            );
        }

        #[test]
        fn relative_from_import_in_a_portion_outside_the_roots_finds_the_portion_in_a_root() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/ext.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/core.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("plugins/acme/core.py", ".", &["ext"]),
                files(&["src/acme/__init__.py", "src/acme/ext.py"])
            );
        }

        #[test]
        fn leaves_a_relative_from_import_without_a_portion_that_has_the_name_unchanged() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "src/acme/main.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/other.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("src/acme/main.py", ".core", &["V"]),
                files(&["src/acme/core.py"])
            );
            assert_eq!(
                repository.resolve("src/acme/main.py", ".", &["CONSTANT"]),
                files(&[])
            );
        }

        #[test]
        fn adds_the_module_of_a_sibling_package_with_the_same_name_that_extends_its_path() {
            let repository = repository_with_contents(
                &[
                    "src/app/pkg0/__init__.py",
                    "src/app/pkg0/sub/__init__.py",
                    "src/app/pkg0/sub/a.py",
                    "src/app/pkg0/sub/b.py",
                    "src/app/pkg1/__init__.py",
                    "src/app/pkg1/sub/__init__.py",
                    "src/app/pkg1/sub/a.py",
                ],
                &[("src/app/pkg1/sub/__init__.py", EXTEND_PATH)],
                &["", "src"],
            );

            assert_eq!(
                paths(&repository.resolve("src/app/pkg0/sub/b.py", ".a", &["Name"])),
                path_set(&[
                    "src/app/pkg0/sub/a.py",
                    "src/app/pkg1/sub/__init__.py",
                    "src/app/pkg1/sub/a.py",
                ])
            );
        }

        fn repository_with_an_extending_package_before_the_importer(
            tools_init: &str,
            vendor_init: &str,
        ) -> Repository {
            repository_with_contents(
                &[
                    "plugins/acme/__init__.py",
                    "plugins/acme/core.py",
                    "plugins/acme/ext.py",
                    "src/other.py",
                    "tools/acme/__init__.py",
                    "tools/acme/ext.py",
                    "vendor/acme/__init__.py",
                    "vendor/acme/ext.py",
                ],
                &[
                    ("tools/acme/__init__.py", tools_init),
                    ("vendor/acme/__init__.py", vendor_init),
                ],
                &["", "src"],
            )
        }

        #[test]
        fn relative_import_adds_the_module_of_a_package_outside_the_roots_that_extends_its_path() {
            let repository = repository_with_contents(
                &[
                    "plugins/acme/__init__.py",
                    "plugins/acme/core.py",
                    "plugins/acme/ext.py",
                    "src/other.py",
                    "tools/acme/__init__.py",
                    "tools/acme/ext.py",
                ],
                &[("tools/acme/__init__.py", EXTEND_PATH)],
                &["", "src"],
            );

            assert!(
                paths(&repository.resolve("plugins/acme/core.py", ".", &["ext"]))
                    .contains("tools/acme/ext.py")
            );
            assert!(
                paths(&repository.resolve_star("plugins/acme/core.py", ".ext"))
                    .contains("tools/acme/ext.py")
            );
            assert!(
                paths(&repository.resolve("plugins/acme/core.py", ".ext", &["V"]))
                    .contains("tools/acme/ext.py")
            );
            assert!(
                paths(&repository.resolve_module_target("plugins/acme/core.py", ".ext"))
                    .contains("tools/acme/ext.py")
            );
        }

        #[test]
        fn relative_import_adds_only_the_package_outside_the_roots_that_extends_its_path() {
            let repository = repository_with_an_extending_package_before_the_importer(
                "from pkgutil import extend_path",
                "V = 0",
            );

            let found = paths(&repository.resolve("plugins/acme/core.py", ".", &["ext"]));

            assert!(found.contains("tools/acme/ext.py"));
            assert!(found.contains("vendor/acme/ext.py"));
        }

        #[test]
        fn relative_import_adds_each_later_portion_after_a_directory_that_extends_the_path() {
            let repository = repository_with_contents(
                &[
                    "a/acme/__init__.py",
                    "b/acme/__init__.py",
                    "b/acme/core.py",
                    "b/acme/ext.py",
                    "c/acme/__init__.py",
                    "c/acme/ext.py",
                    "src/other.py",
                ],
                &[
                    ("a/acme/__init__.py", EXTEND_PATH),
                    ("c/acme/__init__.py", "X = 0"),
                ],
                &["", "src"],
            );

            assert!(paths(&repository.resolve("b/acme/core.py", ".", &["ext"]))
                .contains("c/acme/ext.py"));
            assert!(paths(&repository.resolve("b/acme/core.py", ".ext", &["V"]))
                .contains("c/acme/ext.py"));
            assert!(
                paths(&repository.resolve_star("b/acme/core.py", ".ext")).contains("c/acme/ext.py")
            );
        }

        fn repository_with_a_path_helper(tools_init: &str, helpers: &[(&str, &str)]) -> Repository {
            let mut tracked = vec![
                "plugins/acme/__init__.py",
                "plugins/acme/core.py",
                "plugins/acme/ext.py",
                "src/other.py",
                "tools/acme/__init__.py",
                "tools/acme/ext.py",
            ];
            tracked.extend(helpers.iter().map(|(path, _)| *path));
            let mut contents = vec![("tools/acme/__init__.py", tools_init)];
            contents.extend_from_slice(helpers);
            repository_with_contents(&tracked, &contents, &["", "src"])
        }

        const WIDEN: &str = "import pkgutil, sys\ndef widen(name):\n    module = sys.modules[name]\n    module.__path__ = pkgutil.extend_path(module.__path__, name)\n";

        fn finds_the_portion_before_the_importer(repository: &Repository) -> bool {
            [
                repository.resolve("plugins/acme/core.py", ".", &["ext"]),
                repository.resolve("plugins/acme/core.py", ".ext", &["V"]),
                repository.resolve_star("plugins/acme/core.py", ".ext"),
            ]
            .iter()
            .all(|resolution| paths(resolution).contains("tools/acme/ext.py"))
        }

        #[test]
        fn relative_import_counts_a_repository_module_that_the_init_imports_to_extend_the_path() {
            for init in [
                "from ._widen import widen\nwiden(__name__)",
                "from . import _widen\n_widen.widen(__name__)",
                "from acme._widen import widen\nwiden(__name__)",
                "import acme._widen as w\nw.widen(__name__)",
            ] {
                let repository =
                    repository_with_a_path_helper(init, &[("tools/acme/_widen.py", WIDEN)]);

                assert!(finds_the_portion_before_the_importer(&repository), "{init}");
            }
        }

        fn chain_of_helpers(length: usize) -> Vec<(String, String)> {
            (1..=length)
                .map(|step| {
                    let text = if step == length {
                        WIDEN.to_string()
                    } else {
                        format!("from ._step{} import widen", step + 1)
                    };
                    (format!("tools/acme/_step{step}.py"), text)
                })
                .collect()
        }

        fn repository_with_a_chain_of_helpers(length: usize) -> Repository {
            let chain = chain_of_helpers(length);
            let helpers: Vec<(&str, &str)> = chain
                .iter()
                .map(|(path, text)| (path.as_str(), text.as_str()))
                .collect();
            repository_with_a_path_helper("from ._step1 import widen\nwiden(__name__)", &helpers)
        }

        #[test]
        fn relative_import_follows_the_imports_of_the_init_to_a_depth_of_four() {
            assert!(finds_the_portion_before_the_importer(
                &repository_with_a_chain_of_helpers(4)
            ));
            assert!(!finds_the_portion_before_the_importer(
                &repository_with_a_chain_of_helpers(5)
            ));
        }

        #[test]
        fn relative_import_does_not_follow_a_helper_that_the_repository_does_not_have() {
            let repository = repository_with_a_path_helper(
                "from widen_helper import widen\nwiden(__name__)",
                &[],
            );

            assert!(!finds_the_portion_before_the_importer(&repository));
        }

        #[test]
        fn relative_import_counts_each_mention_of_a_path_extension() {
            for mention in [
                "# __path__",
                "'declare_namespace'",
                "x = extend_path",
                "__spec__.submodule_search_locations.append(x)",
            ] {
                let repository =
                    repository_with_an_extending_package_before_the_importer(mention, mention);

                let found = paths(&repository.resolve("plugins/acme/core.py", ".", &["ext"]));

                assert!(found.contains("tools/acme/ext.py"), "{mention}");
                assert!(found.contains("vendor/acme/ext.py"), "{mention}");
            }
        }

        #[test]
        fn relative_import_without_readable_files_adds_each_package_outside_the_roots() {
            let repository = repository_with_an_extending_package_before_the_importer("", "");
            let resolver = PythonResolver::new(&repository.index, repository.roots.clone().into());

            let found = paths(&resolver.resolve("plugins/acme/core.py", ".", &["ext"]));

            assert!(found.contains("tools/acme/ext.py"));
            assert!(found.contains("vendor/acme/ext.py"));
        }

        #[test]
        fn relative_import_below_a_root_adds_the_module_that_an_ancestor_directory_has() {
            let repository = repository(
                &[
                    "x/acme/__init__.py",
                    "x/acme/ext.py",
                    "x/src/acme/__init__.py",
                    "x/src/acme/core.py",
                    "x/src/acme/ext.py",
                ],
                &["", "x/src"],
            );

            assert!(
                paths(&repository.resolve("x/src/acme/core.py", ".", &["ext"]))
                    .contains("x/acme/ext.py")
            );
            assert!(
                paths(&repository.resolve_star("x/src/acme/core.py", ".ext"))
                    .contains("x/acme/ext.py")
            );
        }

        #[test]
        fn adds_a_portion_outside_the_roots_to_a_star_import_of_a_regular_package() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/ext.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve_star("tests/t.py", "acme"),
                files(&[
                    "plugins/acme/__init__.py",
                    "plugins/acme/ext.py",
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                ])
            );
        }

        #[test]
        fn leaves_a_star_import_without_a_portion_that_has_the_package_unchanged() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/sub/__init__.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/other.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve_star("tests/t.py", "acme.sub"),
                files(&["src/acme/__init__.py", "src/acme/sub/__init__.py"])
            );
        }

        #[test]
        fn relative_star_import_in_a_regular_package_finds_a_portion_outside_the_roots() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/ext.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve_star("src/acme/core.py", "."),
                files(&["plugins/acme/__init__.py", "plugins/acme/ext.py"])
            );
        }

        #[test]
        fn adds_a_main_module_from_a_portion_outside_the_roots() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/__main__.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve_main_module("tests/t.py", "acme"),
                files(&[
                    "plugins/acme/__init__.py",
                    "plugins/acme/__main__.py",
                    "src/acme/__init__.py",
                ])
            );
        }

        #[test]
        fn leaves_a_main_module_without_a_portion_that_has_the_main_file_unchanged() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/other.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve_main_module("tests/t.py", "acme"),
                files(&["src/acme/__init__.py"])
            );
        }

        #[test]
        fn adds_a_regular_package_outside_the_roots_to_a_namespace_package_of_the_roots() {
            let repository = repository(
                &["src/acme/core.py", "plugins/acme/__init__.py"],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "acme.core", &[]),
                files(&["plugins/acme/__init__.py", "src/acme/core.py"])
            );
        }

        #[test]
        fn adds_a_regular_package_outside_the_roots_for_each_form_of_a_namespace_import() {
            let repository = repository(
                &["src/acme/core.py", "plugins/acme/__init__.py"],
                &["", "src"],
            );
            let expected = files(&["plugins/acme/__init__.py", "src/acme/core.py"]);

            assert_eq!(
                repository.resolve("tests/t.py", "acme", &["core"]),
                expected
            );
            assert_eq!(repository.resolve_star("tests/t.py", "acme.core"), expected);
            assert_eq!(
                repository.resolve_module_target("tests/t.py", "acme.core"),
                expected
            );
            assert_eq!(
                repository.resolve_string_target("tests/t.py", "acme.core.C"),
                expected
            );
            assert_eq!(
                repository.resolve_main_module("tests/t.py", "acme.core"),
                expected
            );
        }

        #[test]
        fn adds_a_regular_package_outside_the_roots_to_a_namespace_directory_in_a_regular_package()
        {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/sub/core.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/sub/__init__.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "acme.sub.core", &[]),
                files(&[
                    "plugins/acme/__init__.py",
                    "plugins/acme/sub/__init__.py",
                    "src/acme/__init__.py",
                    "src/acme/sub/core.py",
                ])
            );
        }

        #[test]
        fn leaves_a_namespace_directory_in_a_regular_package_without_a_portion_that_has_it() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/sub/core.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/other.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "acme.sub.core", &[]),
                files(&["src/acme/__init__.py", "src/acme/sub/core.py"])
            );
        }

        #[test]
        fn relative_import_in_a_namespace_package_finds_a_regular_package_outside_the_roots() {
            let repository = repository(
                &[
                    "src/acme/core.py",
                    "src/acme/util.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/util.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("src/acme/core.py", ".util", &["F"]),
                files(&[
                    "plugins/acme/__init__.py",
                    "plugins/acme/util.py",
                    "src/acme/util.py",
                ])
            );
        }

        #[test]
        fn relative_import_in_a_regular_package_outside_the_roots_adds_the_module_of_the_roots() {
            let repository = repository(
                &[
                    "plugins/acme/__init__.py",
                    "plugins/acme/core.py",
                    "plugins/acme/ext.py",
                    "src/acme/__init__.py",
                    "src/acme/ext.py",
                ],
                &["", "src"],
            );
            let expected = files(&[
                "plugins/acme/ext.py",
                "src/acme/__init__.py",
                "src/acme/ext.py",
            ]);

            assert_eq!(
                repository.resolve("plugins/acme/core.py", ".", &["ext"]),
                expected
            );
        }

        #[test]
        fn relative_star_import_in_a_regular_package_outside_the_roots_adds_the_module_of_the_roots(
        ) {
            let repository = repository(
                &[
                    "plugins/acme/__init__.py",
                    "plugins/acme/core.py",
                    "plugins/acme/ext.py",
                    "src/acme/__init__.py",
                    "src/acme/ext.py",
                ],
                &["", "src"],
            );
            let expected = files(&[
                "plugins/acme/ext.py",
                "src/acme/__init__.py",
                "src/acme/ext.py",
            ]);

            assert_eq!(
                repository.resolve_star("plugins/acme/core.py", ".ext"),
                expected
            );
        }

        #[test]
        fn relative_import_in_a_regular_package_below_a_root_adds_the_module_of_the_roots() {
            let repository = repository(
                &[
                    "src/x/acme/__init__.py",
                    "src/x/acme/core.py",
                    "src/x/acme/ext.py",
                    "src/acme/__init__.py",
                    "src/acme/ext.py",
                ],
                &["", "src"],
            );
            let expected = files(&[
                "src/acme/__init__.py",
                "src/acme/ext.py",
                "src/x/acme/ext.py",
            ]);

            assert_eq!(
                repository.resolve("src/x/acme/core.py", ".", &["ext"]),
                expected
            );
        }

        #[test]
        fn relative_star_import_in_a_regular_package_below_a_root_adds_the_module_of_the_roots() {
            let repository = repository(
                &[
                    "src/x/acme/__init__.py",
                    "src/x/acme/core.py",
                    "src/x/acme/ext.py",
                    "src/acme/__init__.py",
                    "src/acme/ext.py",
                ],
                &["", "src"],
            );
            let expected = files(&[
                "src/acme/__init__.py",
                "src/acme/ext.py",
                "src/x/acme/ext.py",
            ]);

            assert_eq!(
                repository.resolve_star("src/x/acme/core.py", ".ext"),
                expected
            );
        }

        #[test]
        fn adds_a_regular_package_outside_the_roots_to_a_from_import_of_a_namespace_directory() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "src/acme/sub/x.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/sub/__init__.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "acme", &["sub"]),
                files(&[
                    "plugins/acme/__init__.py",
                    "plugins/acme/sub/__init__.py",
                    "src/acme/__init__.py",
                ])
            );
        }

        #[test]
        fn relative_from_import_of_a_namespace_directory_adds_a_regular_package_outside_the_roots()
        {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "src/acme/sub/x.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/sub/__init__.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("src/acme/core.py", ".", &["sub"]),
                files(&["plugins/acme/__init__.py", "plugins/acme/sub/__init__.py"])
            );
        }

        #[test]
        fn leaves_a_from_import_of_a_namespace_directory_without_a_portion_that_has_it() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/acme/core.py",
                    "src/acme/sub/x.py",
                    "plugins/acme/__init__.py",
                    "plugins/acme/other.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("tests/t.py", "acme", &["sub"]),
                files(&["src/acme/__init__.py"])
            );
            assert_eq!(
                repository.resolve("src/acme/core.py", ".", &["sub"]),
                files(&[])
            );
        }

        fn repository_with_a_portion_in_two_directories_outside_the_roots(
            extra: &[&str],
        ) -> Repository {
            let mut tracked = vec![
                "plugins/acme/__init__.py",
                "plugins/acme/core.py",
                "plugins/acme/ext.py",
                "src/acme/__init__.py",
                "tools/acme/ext.py",
            ];
            tracked.extend_from_slice(extra);
            repository(&tracked, &["", "src"])
        }

        fn each_form_of_a_relative_import_of_ext(
            repository: &Repository,
            importer: &str,
        ) -> [PythonResolution; 4] {
            [
                repository.resolve(importer, ".", &["ext"]),
                repository.resolve_star(importer, ".ext"),
                repository.resolve(importer, ".ext", &["V"]),
                repository.resolve_module_target(importer, ".ext"),
            ]
        }

        #[test]
        fn relative_import_outside_the_roots_adds_the_portion_that_the_absolute_import_finds() {
            let repository = repository_with_a_portion_in_two_directories_outside_the_roots(&[]);
            let expected = files(&[
                "plugins/acme/ext.py",
                "src/acme/__init__.py",
                "tools/acme/ext.py",
            ]);

            for resolution in
                each_form_of_a_relative_import_of_ext(&repository, "plugins/acme/core.py")
            {
                assert_eq!(resolution, expected);
            }
        }

        #[test]
        fn relative_import_outside_the_roots_keeps_out_a_portion_behind_the_module_of_the_roots() {
            let repository = repository_with_a_portion_in_two_directories_outside_the_roots(&[
                "src/acme/ext.py",
            ]);
            let expected = files(&[
                "plugins/acme/ext.py",
                "src/acme/__init__.py",
                "src/acme/ext.py",
            ]);

            for resolution in
                each_form_of_a_relative_import_of_ext(&repository, "plugins/acme/core.py")
            {
                assert_eq!(resolution, expected);
            }
        }

        #[test]
        fn relative_import_below_a_root_adds_the_portion_that_the_absolute_import_finds() {
            let repository = repository(
                &[
                    "src/acme/__init__.py",
                    "src/x/acme/__init__.py",
                    "src/x/acme/core.py",
                    "src/x/acme/ext.py",
                    "tools/acme/ext.py",
                ],
                &["", "src"],
            );

            for resolution in
                each_form_of_a_relative_import_of_ext(&repository, "src/x/acme/core.py")
            {
                assert!(
                    paths(&resolution).contains("tools/acme/ext.py"),
                    "{resolution:?}"
                );
            }
        }

        #[test]
        fn relative_from_import_of_a_namespace_directory_adds_the_package_that_the_absolute_import_finds(
        ) {
            let repository = repository(
                &[
                    "plugins/acme/__init__.py",
                    "plugins/acme/core.py",
                    "plugins/acme/sub/__init__.py",
                    "src/acme/__init__.py",
                    "src/acme/sub/x.py",
                    "tools/acme/sub/__init__.py",
                ],
                &["", "src"],
            );

            assert!(
                paths(&repository.resolve("plugins/acme/core.py", ".", &["sub"]))
                    .contains("tools/acme/sub/__init__.py")
            );
        }

        #[test]
        fn leaves_a_relative_miss_unchanged_when_a_sibling_package_has_the_same_name() {
            let repository = repository(
                &[
                    "src/app/pkg0/__init__.py",
                    "src/app/pkg0/sub/__init__.py",
                    "src/app/pkg0/sub/b.py",
                    "src/app/pkg1/__init__.py",
                    "src/app/pkg1/sub/__init__.py",
                    "src/app/pkg1/sub/a.py",
                ],
                &["", "src"],
            );

            assert_eq!(
                repository.resolve("src/app/pkg0/sub/b.py", ".missing", &["Name"]),
                missing_module(".missing", &[])
            );
        }

        #[test]
        fn relative_miss_keeps_a_sibling_package_that_has_the_first_module_of_the_path() {
            let repository = repository(
                &[
                    "pkga/utils/__init__.py",
                    "pkga/utils/m1.py",
                    "pkga/utils/sub/__init__.py",
                    "pkgb/utils/__init__.py",
                    "pkgb/utils/sub/__init__.py",
                ],
                REPOSITORY_ROOT,
            );

            assert_eq!(
                repository.resolve("pkga/utils/m1.py", ".sub.missing", &[]),
                missing_module(
                    ".sub.missing",
                    &[
                        "pkga/utils/sub/__init__.py",
                        "pkgb/utils/__init__.py",
                        "pkgb/utils/sub/__init__.py",
                    ]
                )
            );
        }

        #[test]
        fn leaves_a_module_that_python_loads_at_startup_external() {
            for name in [
                "sys",
                "time",
                "errno",
                "itertools",
                "builtins",
                "_io",
                "zipimport",
                "__main__",
            ] {
                for (tracked, importer) in [
                    (
                        vec![
                            "pandas/__init__.py".to_string(),
                            format!("pandas/{name}/__init__.py"),
                        ],
                        "pandas/core/frame.py",
                    ),
                    (vec![format!("lib/{name}/__init__.py")], "tests/t.py"),
                    (vec![format!("tools/{name}.py")], "tests/t.py"),
                ] {
                    let tracked: Vec<&str> = tracked.iter().map(String::as_str).collect();
                    let repository = repository(&tracked, REPOSITORY_ROOT);

                    assert_eq!(
                        repository.resolve(importer, name, &[]),
                        external(name),
                        "{name} {tracked:?}"
                    );
                }
            }
        }

        #[test]
        fn keeps_a_module_that_python_loads_from_a_repository_directory() {
            for name in [
                "json", "types", "io", "os", "abc", "codecs", "stat", "zlib", "math",
            ] {
                let tracked = [format!("lib/{name}/__init__.py")];
                let tracked: Vec<&str> = tracked.iter().map(String::as_str).collect();
                let repository = repository(&tracked, REPOSITORY_ROOT);

                assert_eq!(
                    repository.resolve("tests/t.py", name, &[]),
                    package_outside_roots(&[&format!("lib/{name}/__init__.py")]),
                    "{name}"
                );
            }
        }

        #[test]
        fn leaves_a_module_file_next_to_the_importer_external() {
            let repository = repository(&["app/cache/redis.py"], &[]);

            assert_eq!(
                repository.resolve("app/cache/redis.py", "redis", &[]),
                external("redis")
            );
        }

        #[test]
        fn keeps_a_compiled_module_next_to_the_importer() {
            let repository = repository(&["app/cache/redis.py", "app/cache/redis.so"], &[]);

            assert_eq!(
                repository.resolve("app/cache/redis.py", "redis", &[]),
                package_outside_roots_with_compiled(&[], &["app/cache/redis.so"])
            );
        }
    }

    mod unresolved_reason {
        use super::*;

        #[test]
        fn names_the_missing_module() {
            let reason = UnresolvedReason::MissingModule {
                module: "a.missing".to_string(),
            };

            assert_eq!(
                reason.to_string(),
                "the repository has no module `a.missing`"
            );
        }

        #[test]
        fn names_the_empty_module_name() {
            assert_eq!(
                UnresolvedReason::EmptyModuleName.to_string(),
                "the module name is empty"
            );
        }

        #[test]
        fn names_the_package_outside_the_roots() {
            assert_eq!(
                UnresolvedReason::PackageOutsideRoots.to_string(),
                "the repository has a package or module with this name in a directory that is not a root"
            );
        }

        #[test]
        fn names_the_relative_import_above_the_top_level_package() {
            assert_eq!(
                UnresolvedReason::BeyondTopLevelPackage.to_string(),
                "the relative import goes above the top-level package"
            );
        }
    }
}
