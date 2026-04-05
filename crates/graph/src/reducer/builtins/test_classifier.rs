//! EnrichmentReducer that classifies graph nodes as test files based on path patterns.
//!
//! Replaces the inline `is_test_file_path` logic from the old GraphBuilder.

use crate::reducer::traits::EnrichmentReducer;
use crate::reducer::types::ReducerContext;

/// EnrichmentReducer that sets `is_test_file` on FileNodes based on path patterns.
///
/// Matches: `*.test.ts`, `*.spec.ts`, `*.test.tsx`, `*.spec.tsx`, and any file
/// under a `__tests__/` directory.
#[derive(Debug)]
pub struct TestClassifierReducer;

impl TestClassifierReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for TestClassifierReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl EnrichmentReducer for TestClassifierReducer {
    fn name(&self) -> &str {
        "TestClassifier"
    }

    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        let test_ids: Vec<_> = ctx
            .graph
            .nodes()
            .filter(|n| is_test_file_path(n.path.as_str()))
            .map(|n| n.file_id)
            .collect();

        for fid in test_ids {
            if let Some(node) = ctx.graph.node_mut(fid) {
                node.is_test_file = true;
            }
        }
    }
}

/// Checks if a root-relative path string matches test file patterns.
///
/// Returns true for:
/// - Files under a `__tests__/` directory
/// - Files ending with `.test.ts`, `.spec.ts`, `.test.tsx`, `.spec.tsx`
///
/// Accepts a `&str` (the inner string of a `RootRelativePath`) so that callers
/// can pass `node.path.as_str()` without reconstructing a `PathBuf`.
pub fn is_test_file_path(path: &str) -> bool {
    if path.contains("/__tests__/") || path.starts_with("__tests__/") {
        return true;
    }

    // Extract the file name (last component after the final '/').
    let file_name = path.rsplit('/').next().unwrap_or(path);

    file_name.ends_with(".test.ts")
        || file_name.ends_with(".spec.ts")
        || file_name.ends_with(".test.tsx")
        || file_name.ends_with(".spec.tsx")
}
