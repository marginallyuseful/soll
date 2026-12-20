use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::category::Language;
use soll_core::{DiagnosticBag, Interner};
use soll_facts::custom::jest_config::JEST_CONFIG;
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};
use soll_graph::dirty_overlay::{overlay_edit_blocker, OverlayFallback};
use tempfile::TempDir;

#[derive(Debug)]
struct RepositoryConfigCollector {
    filter: FileFilter,
}

impl FactCollector for RepositoryConfigCollector {
    fn name(&self) -> &str {
        "RepositoryConfig"
    }

    fn languages(&self) -> &[Language] {
        &[Language::TypeScript]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.filter)
    }

    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        CollectorOutput::default()
    }
}

const FILES: &[&str] = &[
    "src/lib/index.ts",
    "src/app/main.tsx",
    "jest.config.ts",
    "apps/web/vitest.config.mts",
    "tooling/base.ts",
    "tooling/repo.conf.ts",
    "package.json",
    "README.md",
];

fn repository() -> (TempDir, FxHashSet<String>) {
    let directory = TempDir::new().unwrap();
    for path in FILES {
        let full = directory.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, "export {};\n").unwrap();
    }
    (
        directory,
        FILES.iter().map(|path| (*path).to_owned()).collect(),
    )
}

fn blocker(
    root: &Path,
    file_set: &FxHashSet<String>,
    collectors: &FactCollectorRegistry,
    path: &str,
) -> Option<OverlayFallback> {
    overlay_edit_blocker(root, file_set, collectors, path)
}

#[test]
fn an_ordinary_source_file_has_no_blocker() {
    let (directory, file_set) = repository();
    let collectors = FactCollectorRegistry::new().with_defaults();

    for path in ["src/lib/index.ts", "src/app/main.tsx", "tooling/base.ts"] {
        assert_eq!(
            blocker(directory.path(), &file_set, &collectors, path),
            None,
            "{path}"
        );
    }
}

#[test]
fn a_file_that_a_default_collector_claims_is_a_config_input() {
    let (directory, file_set) = repository();
    let collectors = FactCollectorRegistry::new().with_defaults();

    for path in ["jest.config.ts", "apps/web/vitest.config.mts"] {
        assert_eq!(
            blocker(directory.path(), &file_set, &collectors, path),
            Some(OverlayFallback::ConfigInput),
            "{path}"
        );
    }
}

#[test]
fn a_file_that_a_registered_collector_claims_is_a_config_input() {
    let (directory, file_set) = repository();
    let defaults = FactCollectorRegistry::new().with_defaults();
    let extended = FactCollectorRegistry::new()
        .with_defaults()
        .add(RepositoryConfigCollector {
            filter: FileFilter::Glob(vec!["tooling/*.conf.ts".to_owned()]),
        });

    assert_eq!(
        blocker(
            directory.path(),
            &file_set,
            &defaults,
            "tooling/repo.conf.ts"
        ),
        None
    );
    assert_eq!(
        blocker(
            directory.path(),
            &file_set,
            &extended,
            "tooling/repo.conf.ts"
        ),
        Some(OverlayFallback::ConfigInput)
    );
}

#[test]
fn a_file_without_a_source_extension_is_not_a_source_edit() {
    let (directory, file_set) = repository();
    let collectors = FactCollectorRegistry::new().with_defaults();

    for path in ["package.json", "README.md", "src/missing.ts"] {
        assert_eq!(
            blocker(directory.path(), &file_set, &collectors, path),
            Some(OverlayFallback::NotSourceEdit),
            "{path}"
        );
    }
}

fn declared_keys() -> FxHashSet<&'static str> {
    FactCollectorRegistry::new()
        .with_defaults()
        .cross_file_annotation_keys()
}

#[test]
fn the_default_collectors_declare_the_annotations_that_read_other_files() {
    let keys = declared_keys();
    assert!(keys.contains(JEST_CONFIG.name));
    for name in [
        "jest_config",
        "vitest_config",
        "vitest_workspace",
        "vitest_aliases",
        "bun_config",
        "playwright_config",
        "playwright_setup",
        "tsconfig_dep",
        "tsconfig_extends",
    ] {
        assert!(keys.contains(name), "{name}");
    }
    assert!(!keys.contains("barrel"));
}

#[test]
fn the_markers_that_every_parsed_file_carries_are_not_declared() {
    let keys = declared_keys();
    assert!(!keys.contains("vite_config"));
    assert!(!keys.contains("css_pipeline_config"));
}

#[test]
fn an_empty_registry_declares_no_annotation() {
    assert!(FactCollectorRegistry::new()
        .cross_file_annotation_keys()
        .is_empty());
}
