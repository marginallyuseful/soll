//! EnrichmentReducer that classifies graph nodes as test files based on path patterns.
//!
//! Replaces the inline `is_test_file_path` logic from the old GraphBuilder.

use std::path::Path;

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
    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        let test_ids: Vec<_> = ctx
            .graph
            .nodes()
            .filter(|n| is_test_file_path(&n.path))
            .map(|n| n.file_id)
            .collect();

        for fid in test_ids {
            if let Some(node) = ctx.graph.node_mut(fid) {
                node.is_test_file = true;
            }
        }
    }
}

/// Checks if a path matches test file patterns.
///
/// Returns true for:
/// - Files under a `__tests__/` directory
/// - Files ending with `.test.ts`, `.spec.ts`, `.test.tsx`, `.spec.tsx`
pub fn is_test_file_path(path: &Path) -> bool {
    let path_str = path.to_string_lossy();

    if path_str.contains("__tests__") {
        return true;
    }

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();

    file_name.ends_with(".test.ts")
        || file_name.ends_with(".spec.ts")
        || file_name.ends_with(".test.tsx")
        || file_name.ends_with(".spec.tsx")
}
