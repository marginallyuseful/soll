//! JSON Vitest workspace config parser (`vitest.workspace.json`).
//!
//! This module implements extraction from a pre-parsed `serde_json::Value`
//! representing a `vitest.workspace.json` file. The caller is responsible for
//! reading and JSON-parsing the file; this module only performs the structural
//! extraction.
//!
//! # Design
//!
//! All extraction is purely structural — no evaluation, no environment access.
//! Non-string array elements are recorded as [`SkippedConfigKey`] entries
//! rather than silently dropped.
//!
//! This module currently contains a stub; full implementation follows in VCONF-003.

use crate::types::VitestWorkspace;

/// Extract Vitest workspace configuration metadata from a pre-parsed JSON value.
///
/// `value` should be the top-level `serde_json::Value` of a
/// `vitest.workspace.json` file. The JSON workspace format is an array of
/// strings or objects. Non-array values are treated as empty workspace configs.
///
/// Returns an empty [`VitestWorkspace`] with no projects or skipped entries.
///
/// Full implementation is provided by VCONF-003.
pub fn parse_workspace_json(_value: &serde_json::Value) -> VitestWorkspace {
    VitestWorkspace {
        project_globs: vec![],
        inline_projects: vec![],
        skipped: vec![],
    }
}
