//! Registry that owns and composes [`FactCollector`] instances.
//!
//! The registry is the composition point for the fact collector pipeline.
//! Callers build a registry by chaining [`add`](FactCollectorRegistry::add)
//! calls or by calling [`with_defaults`](FactCollectorRegistry::with_defaults)
//! to register the fourteen built-in collectors at once.

use rustc_hash::FxHashSet;
use soll_core::{category::Language, RootRelativePath};

use crate::custom::{
    bun_config::BunConfigCollector,
    css_pipeline::CssPipelineCollector,
    dynamic_require::DynamicRequireCollector,
    jest_config::JestConfigCollector,
    jest_mock::JestMockCollector,
    php_exports::PhpExportCollector,
    playwright_config::PlaywrightConfigCollector,
    react_lazy::ReactLazyCollector,
    read_inputs::ReadInputsCollector,
    rust_cfg::RustCfgCollector,
    rust_includes::RustIncludeCollector,
    rust_macro_use::RustMacroUseCollector,
    rust_path_refs::RustPathRefCollector,
    rust_test::RustTestDetector,
    rust_visibility::RustVisibilityCollector,
    traits::{AstRequirement, FactCollector},
    tsconfig_dep::TsconfigDepCollector,
    vite_config::ViteConfigCollector,
    vitest_config::VitestConfigCollector,
    vitest_in_source::VitestInSourceCollector,
    vitest_mock::VitestMockCollector,
};

/// Owns an ordered list of [`FactCollector`] instances and provides iteration.
///
/// Callers compose the set they need at pipeline construction time.
/// Different entry points slot in different collectors:
///
/// - The CLI default uses `with_defaults()` (all 14 built-in collectors).
/// - The Jest adapter uses `TestCaseCollector` + `JestMockCollector`.
/// - A bundler analysis might use only `ReactLazyCollector`.
/// - A CI lint scope needs no collectors (core import/export edges suffice).
///
/// The registry is passed into `extract_file_fact` and `collect_facts`
/// after FC-005 threads it through the pipeline.
#[derive(Debug, Default)]
pub struct FactCollectorRegistry {
    /// The ordered list of collectors to run for each file.
    collectors: Vec<Box<dyn FactCollector>>,
}

impl FactCollectorRegistry {
    /// Creates an empty registry with no collectors registered.
    ///
    /// Use [`add`](Self::add) to register individual collectors or
    /// [`with_defaults`](Self::with_defaults) to register all fourteen built-in
    /// collectors at once.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a collector to the registry and returns `self` for chaining.
    ///
    /// Collectors run in the order they are added. The generic bound
    /// `FactCollector + 'static` is required so the collector can be stored
    /// as a trait object without borrowing from the caller's stack.
    ///
    /// The name `add` is intentional — it mirrors the builder idiom used
    /// throughout the pipeline (e.g. `Pipeline::add_specifier_reducer`).
    /// The `should_implement_trait` lint is suppressed because implementing
    /// `std::ops::Add` here would be semantically misleading.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, collector: impl FactCollector + 'static) -> Self {
        self.collectors.push(Box::new(collector));
        self
    }

    /// Appends a boxed collector to the registry and returns `self` for chaining.
    ///
    /// This variant accepts a pre-boxed trait object, used by [`PluginRegistry`]
    /// when assembling collectors from multiple plugins.
    pub fn add_boxed(mut self, collector: Box<dyn FactCollector>) -> Self {
        self.collectors.push(collector);
        self
    }

    /// Registers the built-in collectors and returns `self` for chaining.
    ///
    /// Adds the following collectors in order:
    /// 1. [`JestMockCollector`] — detects `jest.requireActual()` calls
    /// 2. [`JestConfigCollector`] — extracts Jest configuration from `jest.config.*` files
    /// 3. [`VitestConfigCollector`] — extracts Vitest configuration from `vitest.config.*` and `vitest.workspace.*` files
    /// 4. [`VitestMockCollector`] — detects `vi.mock()` and related Vitest calls
    /// 5. [`VitestInSourceCollector`] — detects `import.meta.vitest` and `@vitest-environment`
    /// 6. [`BunConfigCollector`] — extracts Bun configuration from `bunfig.toml` files
    /// 7. [`ViteConfigCollector`] — marks `vite.config.*` files with a `'vite_config'` annotation
    /// 8. [`CssPipelineCollector`] — marks `postcss.config.*` and `tailwind.config.*` files with a `'css_pipeline_config'` annotation
    /// 9. [`PlaywrightConfigCollector`] — marks `playwright.config.*` files with `'playwright_config'` and setup/teardown files with `'playwright_setup'`
    /// 10. [`TsconfigDepCollector`] — marks `tsconfig*.json` files and records `extends` path
    /// 11. [`DynamicRequireCollector`] — detects `require()` calls
    /// 12. [`ReactLazyCollector`] — detects `import()` expressions
    /// 13. [`PhpExportCollector`] — extracts PHP top-level declarations
    /// 14. [`RustCfgCollector`] — propagates `#[cfg(test)]` to block-level imports
    /// 15. [`RustTestDetector`] — detects `#[cfg(test)] mod` blocks and `#[test]` functions
    /// 16. [`RustMacroUseCollector`] — detects `#[macro_use]` on mod and extern crate items
    /// 17. [`RustVisibilityCollector`] — extracts visibility modifiers from nested module bodies
    /// 18. [`ReadInputsCollector`]: records the files that a test or a source module reads without an import
    /// 19. [`RustIncludeCollector`]: records the files that a Rust file pulls in with `include!`, `include_str!` and `include_bytes!`
    ///
    /// This is the recommended setup for the CLI and full-featured adapters.
    pub fn with_defaults(self) -> Self {
        self.add(JestMockCollector::new())
            .add(JestConfigCollector::new())
            .add(VitestConfigCollector::new())
            .add(VitestMockCollector::new())
            .add(VitestInSourceCollector::new())
            .add(BunConfigCollector::new())
            .add(ViteConfigCollector::new())
            .add(CssPipelineCollector::new())
            .add(PlaywrightConfigCollector::new())
            .add(TsconfigDepCollector::new())
            .add(DynamicRequireCollector::new())
            .add(ReactLazyCollector::new())
            .add(PhpExportCollector::new())
            .add(RustCfgCollector::new())
            .add(RustTestDetector::new())
            .add(RustMacroUseCollector::new())
            .add(RustVisibilityCollector::new())
            .add(ReadInputsCollector::new())
            .add(RustIncludeCollector::new())
            .add(RustPathRefCollector::new())
    }

    /// Returns a slice of all registered collectors.
    ///
    /// Use this to iterate over collectors during fact extraction. The slice
    /// preserves insertion order so collectors run deterministically.
    pub fn collectors(&self) -> &[Box<dyn FactCollector>] {
        &self.collectors
    }

    /// Returns `true` when no collectors have been registered.
    ///
    /// An empty registry is valid: the pipeline runs only the core
    /// import/export extraction and produces no test cases or dynamic imports.
    pub fn is_empty(&self) -> bool {
        self.collectors.is_empty()
    }

    /// The highest AST requirement across all registered collectors.
    ///
    /// If empty or all collectors return `None`, the pipeline can skip
    /// the full parse. This is the hook for a future partial-parse
    /// optimisation.
    pub fn max_ast_requirement(&self) -> AstRequirement {
        self.collectors
            .iter()
            .map(|c| c.ast_requirement())
            .max()
            .unwrap_or(AstRequirement::None)
    }

    /// Returns `true` when at least one registered collector needs deep AST
    /// parsing for the file at `path` with the given `language`.
    ///
    /// A collector "needs deep parse" for a file when all three conditions hold:
    /// 1. The file's `language` is in the collector's [`languages`] slice.
    /// 2. The collector's [`ast_requirement`] is [`AstRequirement::FullAst`].
    /// 3. The collector has no [`file_filter`], **or** the filter matches `path`.
    ///
    /// This replaces the old `!registry.is_empty()` guard in `extract_file_fact`,
    /// enabling per-file skipping of the expensive oxc re-parse when no collector
    /// needs the AST for that particular file.
    ///
    /// [`languages`]: crate::custom::traits::FactCollector::languages
    /// [`ast_requirement`]: crate::custom::traits::FactCollector::ast_requirement
    /// [`file_filter`]: crate::custom::traits::FactCollector::file_filter
    pub fn needs_deep_parse(&self, path: &RootRelativePath, language: Language) -> bool {
        self.collectors.iter().any(|c| {
            c.languages().contains(&language)
                && c.ast_requirement() == AstRequirement::FullAst
                && c.file_filter().is_none_or(|f| f.matches(path))
        })
    }

    /// Returns `true` when at least one registered collector wants to process
    /// the data file at `path` as a pre-parsed JSON value.
    ///
    /// A collector "needs data file parse" for a path when its
    /// [`data_file_filter`] is `Some` and the filter matches `path`.
    ///
    /// This gates the read + `serde_json::from_str` step in
    /// `extract_file_fact` for `FileCategory::Data(DataLanguage::Json)` files.
    /// Files for which no collector has a matching `data_file_filter` are
    /// not read or parsed — preserving the previous behaviour where JSON files
    /// returned `None` from `extract_file_fact`.
    ///
    /// [`data_file_filter`]: crate::custom::traits::FactCollector::data_file_filter
    pub fn needs_data_file_parse(&self, path: &RootRelativePath) -> bool {
        self.collectors
            .iter()
            .any(|c| c.data_file_filter().is_some_and(|f| f.matches(path)))
    }

    /// Returns `true` when at least one registered collector wants to process
    /// the oversized file at `path`.
    ///
    /// A collector "wants oversized file processing" for a path when its
    /// [`oversized_file_filter`] is `Some` and the filter matches `path`.
    ///
    /// This gates the collector invocation in `extract_file_fact` for files
    /// that exceed `MAX_PARSE_SIZE`. Files for which no collector has a
    /// matching `oversized_file_filter` are included as leaf nodes with a
    /// content hash only — preserving the previous behaviour.
    ///
    /// [`oversized_file_filter`]: crate::custom::traits::FactCollector::oversized_file_filter
    pub fn needs_oversized_file_collect(&self, path: &RootRelativePath) -> bool {
        self.collectors
            .iter()
            .any(|c| c.oversized_file_filter().is_some_and(|f| f.matches(path)))
    }

    /// Returns `true` when a registered collector names `path` in one of its
    /// glob filters.
    ///
    /// The check covers [`file_filter`], [`data_file_filter`] and
    /// [`oversized_file_filter`]. A collector without a filter does not claim
    /// a path, even though it runs on every file of its languages. A caller
    /// uses the answer to find the files that a collector reads for a reason
    /// other than their imports, such as a config file.
    ///
    /// [`file_filter`]: crate::custom::traits::FactCollector::file_filter
    /// [`data_file_filter`]: crate::custom::traits::FactCollector::data_file_filter
    /// [`oversized_file_filter`]: crate::custom::traits::FactCollector::oversized_file_filter
    pub fn claims_path(&self, path: &RootRelativePath) -> bool {
        self.collectors.iter().any(|c| {
            [
                c.file_filter(),
                c.data_file_filter(),
                c.oversized_file_filter(),
            ]
            .into_iter()
            .flatten()
            .any(|filter| filter.matches(path))
        })
    }

    /// Returns the annotation key names that the registered collectors declare
    /// through [`writes_cross_file_annotations`].
    ///
    /// [`writes_cross_file_annotations`]: crate::custom::traits::FactCollector::writes_cross_file_annotations
    pub fn cross_file_annotation_keys(&self) -> FxHashSet<&'static str> {
        self.collectors
            .iter()
            .flat_map(|c| c.writes_cross_file_annotations().iter().copied())
            .collect()
    }

    /// Computes an 8-byte fingerprint of the active collector set.
    ///
    /// The fingerprint is an xxHash3-64 digest of sorted collector names
    /// joined by NUL bytes. This ensures that enabling or disabling a
    /// collector changes the fingerprint, which in turn invalidates
    /// per-file caches that may be missing annotations from the
    /// newly-enabled collector.
    ///
    /// The sort ensures that registration order does not affect the
    /// fingerprint — only the set of active collector names matters.
    pub fn fingerprint(&self) -> [u8; 8] {
        let mut names: Vec<&str> = self.collectors.iter().map(|c| c.name()).collect();
        names.sort();
        let joined = names.join("\0");
        xxhash_rust::xxh3::xxh3_64(joined.as_bytes()).to_le_bytes()
    }
}
