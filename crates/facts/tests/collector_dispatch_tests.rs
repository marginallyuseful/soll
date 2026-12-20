use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use soll_core::{category::Language, DiagnosticBag, FileId, Interner, MemoryFs};
use soll_facts::collection::{collect_facts, discover_preset_configs, CollectFactsContext};
use soll_facts::custom::jest_config::{JestConfigCollector, JEST_CONFIG};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};
use soll_facts::extract::extract_file_fact;
use soll_facts::types::FileFact;
use soll_jest_config::JestConfig;

#[derive(Debug)]
struct CountingCollector {
    language: Language,
    filter: Option<FileFilter>,
    calls: Arc<AtomicUsize>,
}

impl CountingCollector {
    fn new(language: Language, pattern: Option<&str>) -> (Self, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let collector = Self {
            language,
            filter: pattern.map(|p| FileFilter::Glob(vec![p.to_owned()])),
            calls: Arc::clone(&calls),
        };
        (collector, calls)
    }
}

impl FactCollector for CountingCollector {
    fn name(&self) -> &str {
        "Counting"
    }

    fn languages(&self) -> &[Language] {
        std::slice::from_ref(&self.language)
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn file_filter(&self) -> Option<&FileFilter> {
        self.filter.as_ref()
    }

    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        self.calls.fetch_add(1, Ordering::SeqCst);
        CollectorOutput::default()
    }
}

fn extract(rel: &str, content: &str, registry: &FactCollectorRegistry) -> Option<FileFact> {
    let mut fs = MemoryFs::new();
    let absolute = format!("/project/{rel}");
    fs.add_file(&absolute, content);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(&absolute));
    extract_file_fact(
        Path::new(&absolute),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        registry,
    )
}

fn calls_of(language: Language, rel: &str, content: &str, filter: &str) -> (usize, usize) {
    let (outside, outside_calls) = CountingCollector::new(language, Some(filter));
    let (everywhere, everywhere_calls) = CountingCollector::new(language, None);
    let registry = FactCollectorRegistry::new().add(outside).add(everywhere);
    assert!(extract(rel, content, &registry).is_some());
    (
        outside_calls.load(Ordering::SeqCst),
        everywhere_calls.load(Ordering::SeqCst),
    )
}

#[test]
fn vitest_only_repository_has_no_jest_config_annotation() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let fact = extract(
        "vitest.config.ts",
        "export default { test: { include: ['src/**/*.test.ts'] } };",
        &registry,
    )
    .expect("vitest.config.ts is a source file");
    assert!(!fact.annotations.has(&JEST_CONFIG));
}

#[test]
fn jest_config_file_keeps_its_jest_config_annotation() {
    let registry = FactCollectorRegistry::new().with_defaults();
    let fact = extract(
        "jest.config.ts",
        "export default { testMatch: ['**/*.spec.ts'] };",
        &registry,
    )
    .expect("jest.config.ts is a source file");
    let config: Option<JestConfig> = fact.annotations.get(&JEST_CONFIG);
    assert!(config.is_some());
}

#[test]
fn typescript_loop_skips_collector_with_non_matching_file_filter() {
    let (outside, everywhere) = calls_of(
        Language::TypeScript,
        "src/a.ts",
        "export const a = 1;",
        "only/**/*.ts",
    );
    assert_eq!((outside, everywhere), (0, 1));
}

#[test]
fn php_loop_skips_collector_with_non_matching_file_filter() {
    let (outside, everywhere) = calls_of(
        Language::Php,
        "src/A.php",
        "<?php\nclass A {}\n",
        "only/**/*.php",
    );
    assert_eq!((outside, everywhere), (0, 1));
}

#[test]
fn rust_loop_skips_collector_with_non_matching_file_filter() {
    let (outside, everywhere) = calls_of(
        Language::Rust,
        "src/lib.rs",
        "pub fn a() {}\n",
        "only/**/*.rs",
    );
    assert_eq!((outside, everywhere), (0, 1));
}

#[test]
fn collector_with_matching_file_filter_is_called_once() {
    let (inside, inside_calls) = CountingCollector::new(Language::TypeScript, Some("src/**/*.ts"));
    let registry = FactCollectorRegistry::new().add(inside);
    assert!(extract("src/a.ts", "export const a = 1;", &registry).is_some());
    assert_eq!(inside_calls.load(Ordering::SeqCst), 1);
}

const PRESET_CONFIG: &str = r#"module.exports = { preset: "./my-preset" };"#;

fn discover_presets(registry: &FactCollectorRegistry) -> (soll_facts::types::FactsMap, Interner) {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/jest.config.ts", PRESET_CONFIG);
    fs.add_file("/project/my-preset.ts", "module.exports = {};");
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let ctx = CollectFactsContext {
        root: Path::new("/project"),
        vfs: &fs,
        registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let files = vec![Path::new("/project/jest.config.ts").to_path_buf()];
    let (mut facts, _, _) = collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);
    discover_preset_configs(
        &mut facts,
        &mut interner,
        &fs,
        Path::new("/project"),
        registry,
        &mut diagnostics,
    );
    (facts, interner)
}

#[test]
fn preset_file_is_annotated_when_only_the_jest_collector_is_registered() {
    let registry = FactCollectorRegistry::new().add(JestConfigCollector::new());
    let (facts, mut interner) = discover_presets(&registry);
    let path = soll_core::path::RootRelativePath::from_forward_slash("my-preset.ts");
    let id = FileId::from_root_relative(&path, &mut interner);
    let fact = facts.get(id).expect("the preset file is extracted");
    assert!(fact.annotations.has(&JEST_CONFIG));
}

#[test]
fn preset_extraction_skips_collector_with_non_matching_file_filter() {
    let (outside, outside_calls) =
        CountingCollector::new(Language::TypeScript, Some("only/**/*.ts"));
    let registry = FactCollectorRegistry::new()
        .add(JestConfigCollector::new())
        .add(outside);
    let (facts, _) = discover_presets(&registry);
    assert_eq!(facts.len(), 2);
    assert_eq!(outside_calls.load(Ordering::SeqCst), 0);
}
