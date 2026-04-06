//! Registry that owns and composes [`FactCollector`] instances.
//!
//! The registry is the composition point for the fact collector pipeline.
//! Callers build a registry by chaining [`add`](FactCollectorRegistry::add)
//! calls or by calling [`with_defaults`](FactCollectorRegistry::with_defaults)
//! to register the four built-in collectors at once.

use crate::custom::{
    dynamic_require::DynamicRequireCollector,
    jest_mock::JestMockCollector,
    react_lazy::ReactLazyCollector,
    traits::{AstRequirement, FactCollector},
};

/// Owns an ordered list of [`FactCollector`] instances and provides iteration.
///
/// Callers compose the set they need at pipeline construction time.
/// Different entry points slot in different collectors:
///
/// - The CLI default uses `with_defaults()` (all 4 built-in collectors).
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
    /// [`with_defaults`](Self::with_defaults) to register all four built-in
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

    /// Registers the built-in collectors and returns `self` for chaining.
    ///
    /// Adds the following collectors in order:
    /// 1. [`JestMockCollector`] — detects `jest.mock()` calls
    /// 2. [`DynamicRequireCollector`] — detects `require()` calls
    /// 3. [`ReactLazyCollector`] — detects `import()` expressions
    ///
    /// This is the recommended setup for the CLI and full-featured adapters.
    pub fn with_defaults(self) -> Self {
        self.add(JestMockCollector::new())
            .add(DynamicRequireCollector::new())
            .add(ReactLazyCollector::new())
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
