//! JS/TS Vitest config parser (`vitest.config.js`, `vitest.config.ts`, etc.).
//!
//! This module walks an oxc AST `Program` to extract Vitest configuration from
//! `export default defineConfig(...)` or `export default { ... }` object literals.
//! It supports string literals, arrays, and alias objects.
//!
//! # Design
//!
//! All extraction is purely structural — no evaluation, no environment access.
//! Dynamic values (computed expressions, template literals, spread elements)
//! are recorded as [`SkippedConfigKey`] entries rather than silently dropped.
//!
//! This module currently contains stubs; full implementation follows in VCONF-002.

use crate::types::{VitestConfig, VitestWorkspace};

/// Extract Vitest configuration metadata from a parsed JS/TS AST.
///
/// Walks the `program.body` statements looking for config export patterns:
///
/// 1. `export default defineConfig({ ... })` — ESM with defineConfig wrapper
/// 2. `export default { ... }` — ESM direct object
/// 3. `export default defineConfig(() => ({ ... }))` — ESM with factory function
///
/// Returns `None` when no recognisable config export pattern is found in the
/// AST. This prevents non-config files from producing spurious `VitestConfig`
/// annotations when the collector runs on all TypeScript files.
///
/// Full implementation is provided by VCONF-002.
pub fn parse_js(_program: &oxc_ast::ast::Program<'_>) -> Option<VitestConfig> {
    None
}

/// Extract Vitest workspace configuration metadata from a parsed JS/TS AST.
///
/// Walks the `program.body` statements looking for workspace export patterns:
///
/// 1. `export default defineWorkspace([...])` — ESM with defineWorkspace wrapper
/// 2. `export default [...]` — ESM direct array
///
/// Returns `None` when no recognisable workspace export pattern is found in the
/// AST. This prevents non-workspace files from producing spurious `VitestWorkspace`
/// annotations.
///
/// Full implementation is provided by VCONF-003.
pub fn parse_workspace_js(_program: &oxc_ast::ast::Program<'_>) -> Option<VitestWorkspace> {
    None
}
