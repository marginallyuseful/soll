# `getFileFacts` NAPI Method Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add `soll.getFileFacts(paths, options?)` to the NAPI layer, returning resolved import/export facts for any file on disk — including untracked files not in the git index.

**Architecture:** A new `SollInner::get_file_facts` method drives per-file extraction. Each path is either served from the blob cache (when `useCache: true` and content unchanged) or freshly extracted via `extract_file_fact`. Import specifiers are resolved using the existing specifier-reducer chain wrapped in a new `Pipeline::resolve_specifier_for_file` method. A discriminated union return type (`status: "ok" | "not_found"`) surfaces per-file errors without poisoning the batch.

**Tech Stack:** Rust, napi-rs 2, `soll_facts::extract::extract_file_fact`, `soll_graph::compose::compose_pipeline`, `soll_graph::reducer::pipeline::Pipeline`, `soll_store::types::CachedFileFact`, TypeScript

---

## File Map

| File | Change |
|------|--------|
| `crates/graph/src/reducer/pipeline.rs` | Add `Pipeline::resolve_specifier_for_file` |
| `crates/napi/src/conversions.rs` | Add `JsGetFileFactsOptions`, `JsResolvedImport`, `JsExportRecord`, `JsFileFactsEntry` |
| `crates/napi/src/graph_api.rs` | Add `SollInner::get_file_facts`, `SollInner::get_single_file_facts`, helpers, `Soll::get_file_facts` |
| `crates/napi/src/index.ts` | Add `ResolvedImport`, `ExportRecord`, `FileFactsEntry` types and `getFileFacts` method |
| `crates/napi/tests/get_file_facts_tests.rs` | Unit tests for `SollInner::get_file_facts` |

---

### Task 1: Add `Pipeline::resolve_specifier_for_file`

**Files:**
- Modify: `crates/graph/src/reducer/pipeline.rs`

- [ ] **Step 1: Write the failing test**

Add to the bottom of `crates/graph/src/reducer/pipeline.rs`:

```rust
#[cfg(test)]
mod tests {
    use std::path::Path;

    use soll_core::vfs::MemoryFs;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::{DiagnosticBag, Interner};
    use soll_facts::types::FactsMap;

    use crate::reducer::cache::ReducerCache;
    use crate::types::ImportGraph;

    use super::*;

    fn make_ctx<'a>(
        graph: &'a mut ImportGraph,
        facts: &'a FactsMap,
        interner: &'a mut Interner,
        diagnostics: &'a mut DiagnosticBag,
        topology: &'a WorkspaceTopology,
        reducer_cache: &'a mut ReducerCache,
        vfs: &'a MemoryFs,
        root: &'a Path,
    ) -> ReducerContext<'a> {
        ReducerContext {
            graph,
            facts,
            interner,
            vfs,
            root,
            diagnostics,
            topology,
            file_set: None,
            extension_index: None,
            config: None,
            reducer_cache,
        }
    }

    #[test]
    fn empty_pipeline_returns_unresolved_for_any_specifier() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::new();
        let mut interner = Interner::default();
        let mut diagnostics = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let mut reducer_cache = ReducerCache::new();
        let vfs = MemoryFs::new();
        let root = Path::new("project");

        let pipeline = Pipeline::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &mut diagnostics,
            &topology,
            &mut reducer_cache,
            &vfs,
            root,
        );

        let result = pipeline.resolve_specifier_for_file(
            "./foo",
            Path::new("project/index.ts"),
            &mut ctx,
        );
        assert_eq!(result, SpecifierResolution::Unresolved);
    }
}
```

- [ ] **Step 2: Run to confirm failure**

```bash
cargo nextest-soll run -p soll-graph --test-threads 1 2>&1 | grep "resolve_specifier_for_file"
```

Expected: compile error — method `resolve_specifier_for_file` not found.

- [ ] **Step 3: Implement `Pipeline::resolve_specifier_for_file`**

Add the following method inside `impl Pipeline` in `crates/graph/src/reducer/pipeline.rs`, after `add_enrichment_reducer_boxed`. Note that `Path` is already available via `use std::path::Path` (check existing imports; add `use std::path::Path;` at the top if absent).

```rust
/// Resolve a single import specifier using the specifier reducer chain.
///
/// Iterates the registered specifier reducers in order and returns the first
/// non-[`SpecifierResolution::Skip`] result. Returns
/// [`SpecifierResolution::Unresolved`] when no reducer claims the specifier.
///
/// Lighter-weight than [`Pipeline::execute`] — suitable for single-file
/// queries that do not need the full graph build machinery.
pub fn resolve_specifier_for_file(
    &self,
    specifier: &str,
    from_file: &std::path::Path,
    ctx: &mut ReducerContext<'_>,
) -> SpecifierResolution {
    for reducer in &self.specifier_reducers {
        let result = reducer.resolve_specifier(specifier, from_file, ctx);
        if result != SpecifierResolution::Skip {
            return result;
        }
    }
    SpecifierResolution::Unresolved
}
```

- [ ] **Step 4: Run test to verify it passes**

```bash
cargo nextest-soll run -p soll-graph --test-threads 1 2>&1 | grep -E "PASS|FAIL|error"
```

Expected: `empty_pipeline_returns_unresolved_for_any_specifier` PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/graph/src/reducer/pipeline.rs
git commit -m "feat(graph): add Pipeline::resolve_specifier_for_file for single-file queries"
```

---

### Task 2: Add JS-facing types to `conversions.rs`

**Files:**
- Modify: `crates/napi/src/conversions.rs`

- [ ] **Step 1: Write the failing test**

Create `crates/napi/tests/get_file_facts_tests.rs` with just the type-smoke test:

```rust
//! Tests for SollInner::get_file_facts.

use soll_napi::conversions::{JsExportRecord, JsFileFactsEntry, JsGetFileFactsOptions, JsResolvedImport};

#[test]
fn types_compile_and_default() {
    let opts = JsGetFileFactsOptions { use_cache: Some(false) };
    assert_eq!(opts.use_cache, Some(false));

    let entry = JsFileFactsEntry {
        status: "not_found".to_string(),
        path: "src/foo.ts".to_string(),
        imports: vec![],
        exports: vec![],
        annotations: vec![],
    };
    assert_eq!(entry.status, "not_found");

    let imp = JsResolvedImport {
        specifier: "./utils".to_string(),
        resolved_path: Some("utils.ts".to_string()),
        external_package: None,
        kind: "resolved".to_string(),
        is_type_only: false,
    };
    assert_eq!(imp.kind, "resolved");

    let exp = JsExportRecord {
        kind: "named".to_string(),
        names: vec!["foo".to_string()],
        source: None,
        is_type_only: false,
    };
    assert_eq!(exp.kind, "named");
}
```

- [ ] **Step 2: Run to confirm failure**

```bash
cargo nextest-soll run -p soll-napi --test get_file_facts_tests 2>&1 | head -20
```

Expected: compile error — types not found.

- [ ] **Step 3: Add new types to `crates/napi/src/conversions.rs`**

Append the following at the end of the file:

```rust
/// Options for the `getFileFacts` NAPI method.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq)]
pub struct JsGetFileFactsOptions {
    /// When `true`, attempt to serve facts from the blob cache before parsing.
    ///
    /// Defaults to `false` — always parse fresh. Only set to `true` when the
    /// caller can tolerate a stale result in exchange for lower latency.
    pub use_cache: Option<bool>,
}

/// A resolved import statement, as returned by `getFileFacts`.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq)]
pub struct JsResolvedImport {
    /// The original import specifier string (e.g. `"./utils"` or `"react"`).
    pub specifier: String,
    /// Root-relative path to the resolved file, or `None` for external/unresolved imports.
    pub resolved_path: Option<String>,
    /// Package name for external imports (e.g. `"react"`), or `None` otherwise.
    pub external_package: Option<String>,
    /// Classification of the import: `"resolved"`, `"unresolved"`, `"external"`,
    /// `"type_only"`, `"dynamic"`, or `"side_effect"`.
    pub kind: String,
    /// Whether this import is `import type { … }` or `import { type … }`.
    pub is_type_only: bool,
}

/// A single export declaration, as returned by `getFileFacts`.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq)]
pub struct JsExportRecord {
    /// Export kind: `"named"`, `"default"`, `"re_export_named"`,
    /// `"re_export_wildcard"`, or `"re_export_namespace"`.
    pub kind: String,
    /// Exported binding names (the names visible to importers).
    pub names: Vec<String>,
    /// Source specifier for re-exports; `None` for local exports.
    pub source: Option<String>,
    /// Whether this is `export type { … }`.
    pub is_type_only: bool,
}

/// One entry in the `getFileFacts` result, parallel to the input `paths` array.
///
/// `status == "ok"` means the file was found and parsed successfully.
/// `status == "not_found"` means the file does not exist on disk; `imports`,
/// `exports`, and `annotations` are always empty in that case.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq)]
pub struct JsFileFactsEntry {
    /// `"ok"` or `"not_found"`.
    pub status: String,
    /// The path as supplied by the caller (or normalised to root-relative).
    pub path: String,
    /// Resolved imports for this file. Empty when `status == "not_found"`.
    pub imports: Vec<JsResolvedImport>,
    /// Exports for this file. Empty when `status == "not_found"`.
    pub exports: Vec<JsExportRecord>,
    /// Raw postcard-serialised annotation entries. Empty when `status == "not_found"`.
    pub annotations: Vec<JsAnnotation>,
}
```

Also update the `pub use` at the top of `graph_api.rs` imports:

```rust
use crate::conversions::{
    diagnostics_to_js, JsAffectedFile, JsAffectedResult, JsAnnotation, JsFileFactsEntry,
    JsGetFileFactsOptions, JsGraphResult,
};
```

(The new types will be used in `graph_api.rs` in Task 3; they just need to exist here first.)

- [ ] **Step 4: Run test to verify it passes**

```bash
cargo nextest-soll run -p soll-napi --test get_file_facts_tests 2>&1 | grep -E "PASS|FAIL|error"
```

Expected: `types_compile_and_default` PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/conversions.rs crates/napi/tests/get_file_facts_tests.rs
git commit -m "feat(napi): add JsFileFactsEntry, JsResolvedImport, JsExportRecord, JsGetFileFactsOptions types"
```

---

### Task 3: Implement `SollInner::get_file_facts`

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Modify: `crates/napi/tests/get_file_facts_tests.rs`

- [ ] **Step 1: Write failing tests**

Replace the content of `crates/napi/tests/get_file_facts_tests.rs` with:

```rust
//! Tests for SollInner::get_file_facts.

use soll_core::vfs::MemoryFs;
use soll_napi::conversions::{JsExportRecord, JsFileFactsEntry, JsGetFileFactsOptions, JsResolvedImport};
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, fs);
    inner
}

#[test]
fn types_compile_and_default() {
    let opts = JsGetFileFactsOptions { use_cache: Some(false) };
    assert_eq!(opts.use_cache, Some(false));

    let entry = JsFileFactsEntry {
        status: "not_found".to_string(),
        path: "src/foo.ts".to_string(),
        imports: vec![],
        exports: vec![],
        annotations: vec![],
    };
    assert_eq!(entry.status, "not_found");

    let imp = JsResolvedImport {
        specifier: "./utils".to_string(),
        resolved_path: Some("utils.ts".to_string()),
        external_package: None,
        kind: "resolved".to_string(),
        is_type_only: false,
    };
    assert_eq!(imp.kind, "resolved");

    let exp = JsExportRecord {
        kind: "named".to_string(),
        names: vec!["foo".to_string()],
        source: None,
        is_type_only: false,
    };
    assert_eq!(exp.kind, "named");
}

#[test]
fn get_file_facts_not_found_for_missing_file() {
    let fs = MemoryFs::new();
    let mut inner = build(&fs, "project", &[]);

    let result = inner.get_file_facts(&["project/missing.ts".to_string()], false, &fs);

    assert_eq!(result.len(), 1);
    assert_eq!(result[0].status, "not_found");
    assert_eq!(result[0].path, "project/missing.ts");
    assert!(result[0].imports.is_empty());
}

#[test]
fn get_file_facts_resolves_imports_for_untracked_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "export function greet() {}");
    let mut inner = build(&fs, "project", &["project/utils.ts"]);

    // Add an untracked file that imports utils
    fs.add_file("project/index.ts", "import { greet } from './utils';");

    let result = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);

    assert_eq!(result.len(), 1);
    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports.len(), 1);
    assert_eq!(result[0].imports[0].specifier, "./utils");
    assert_eq!(result[0].imports[0].resolved_path, Some("utils.ts".to_string()));
    assert_eq!(result[0].imports[0].kind, "resolved");
    assert!(!result[0].imports[0].is_type_only);
}

#[test]
fn get_file_facts_marks_external_package_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { useState } from 'react';");
    let mut inner = build(&fs, "project", &["project/index.ts"]);

    let result = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports[0].specifier, "react");
    assert_eq!(result[0].imports[0].kind, "external");
    assert_eq!(result[0].imports[0].external_package, Some("react".to_string()));
    assert!(result[0].imports[0].resolved_path.is_none());
}

#[test]
fn get_file_facts_mixed_batch_ok_and_not_found() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    let result = inner.get_file_facts(
        &[
            "project/a.ts".to_string(),
            "project/missing.ts".to_string(),
        ],
        false,
        &fs,
    );

    assert_eq!(result.len(), 2);
    assert_eq!(result[0].status, "ok");
    assert_eq!(result[1].status, "not_found");
}

#[test]
fn get_file_facts_use_cache_false_produces_same_result_as_default() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { foo } from './utils';");
    fs.add_file("project/utils.ts", "export function foo() {}");
    let mut inner = build(&fs, "project", &["project/index.ts", "project/utils.ts"]);

    let without_cache = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);
    let with_cache_opt = inner.get_file_facts(&["project/index.ts".to_string()], true, &fs);

    // Both paths should return the same logical result
    assert_eq!(without_cache[0].status, with_cache_opt[0].status);
    assert_eq!(without_cache[0].imports.len(), with_cache_opt[0].imports.len());
    assert_eq!(
        without_cache[0].imports[0].specifier,
        with_cache_opt[0].imports[0].specifier
    );
}

#[test]
fn get_file_facts_type_only_import_sets_kind_and_flag() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import type { Foo } from './types';");
    fs.add_file("project/types.ts", "export type Foo = string;");
    let mut inner = build(&fs, "project", &["project/types.ts"]);

    let result = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports[0].kind, "type_only");
    assert!(result[0].imports[0].is_type_only);
}
```

- [ ] **Step 2: Run to confirm failures**

```bash
cargo nextest-soll run -p soll-napi --test get_file_facts_tests 2>&1 | head -30
```

Expected: compile error — `get_file_facts` not found on `SollInner`.

- [ ] **Step 3: Add imports to `graph_api.rs`**

After the existing `use` block in `crates/napi/src/graph_api.rs`, add:

```rust
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;
use soll_facts::types::{ContentHash, FactsMap};
use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::reducer::pipeline::Pipeline;
use soll_graph::ImportGraph;
use soll_parser::types::ExportKind;
use soll_store::types::{CachedExportKind, CachedFileFact};

use crate::conversions::{JsExportRecord, JsFileFactsEntry, JsGetFileFactsOptions, JsResolvedImport};
```

Update the existing `use crate::conversions::{...}` line to also include the new types (merge with the above `JsFileFactsEntry`, `JsGetFileFactsOptions` etc. into the existing import block).

- [ ] **Step 4: Add helper free functions before `impl SollInner`**

Add these private helper functions in `crates/napi/src/graph_api.rs` before the `impl SollInner` block:

```rust
fn import_kind_str(is_side_effect: bool, is_dynamic: bool, is_type_only: bool, resolution: &SpecifierResolution) -> &'static str {
    if is_side_effect {
        "side_effect"
    } else if is_dynamic {
        "dynamic"
    } else if is_type_only {
        "type_only"
    } else {
        match resolution {
            SpecifierResolution::Resolved { .. } => "resolved",
            SpecifierResolution::External { .. } => "external",
            _ => "unresolved",
        }
    }
}

fn resolution_to_path_and_package(resolution: &SpecifierResolution, interner: &soll_core::Interner) -> (Option<String>, Option<String>) {
    match resolution {
        SpecifierResolution::Resolved { file_id } => {
            let path = interner.get(file_id.0).map(|s| s.to_owned());
            (path, None)
        }
        SpecifierResolution::External { package_name } => (None, Some(package_name.clone())),
        _ => (None, None),
    }
}

fn export_record_to_js(exp: &soll_parser::types::ExportRecord, interner: &soll_core::Interner) -> JsExportRecord {
    let (kind_str, source) = match &exp.kind {
        ExportKind::Named => ("named", None),
        ExportKind::Default => ("default", None),
        ExportKind::ReExportNamed { source } => {
            ("re_export_named", Some(interner.resolve(source.0).to_owned()))
        }
        ExportKind::ReExportWildcard { source } => {
            ("re_export_wildcard", Some(interner.resolve(source.0).to_owned()))
        }
        ExportKind::ReExportNamespace { source, .. } => {
            ("re_export_namespace", Some(interner.resolve(source.0).to_owned()))
        }
    };
    JsExportRecord {
        kind: kind_str.to_owned(),
        names: exp.names.iter().map(|n| interner.resolve(n.exported.0).to_owned()).collect(),
        source,
        is_type_only: exp.is_type_only,
    }
}

fn cached_export_to_js(exp: &soll_store::types::CachedExportRecord) -> JsExportRecord {
    let (kind_str, source) = match &exp.kind {
        CachedExportKind::Named => ("named", None),
        CachedExportKind::Default => ("default", None),
        CachedExportKind::ReExportNamed { source } => ("re_export_named", Some(source.clone())),
        CachedExportKind::ReExportWildcard { source } => ("re_export_wildcard", Some(source.clone())),
        CachedExportKind::ReExportNamespace { source, .. } => {
            ("re_export_namespace", Some(source.clone()))
        }
    };
    JsExportRecord {
        kind: kind_str.to_owned(),
        names: exp.names.iter().map(|n| n.exported.clone()).collect(),
        source,
        is_type_only: exp.is_type_only,
    }
}
```

- [ ] **Step 5: Add `SollInner::get_file_facts` and helpers**

Inside `impl SollInner` in `crates/napi/src/graph_api.rs`, add the following methods. Insert them after `get_test_files` (search for `pub fn get_test_files`):

```rust
/// Return resolved import/export facts for each path in `paths`.
///
/// `paths` may be absolute or root-relative. The result is parallel to the
/// input: index N of the result corresponds to index N of `paths`.
///
/// When `use_cache` is `false` (the default), every file is freshly parsed
/// and resolved. When `use_cache` is `true`, files whose content hash
/// matches the last build's manifest are served from the blob cache without
/// re-parsing; all others fall back to fresh extraction.
///
/// Files that do not exist on disk are returned as `{ status: "not_found" }`
/// rather than causing an error. The graph is never mutated.
pub fn get_file_facts(
    &mut self,
    paths: &[String],
    use_cache: bool,
    vfs: &dyn Vfs,
) -> Vec<JsFileFactsEntry> {
    let pipeline = compose_pipeline(&self.config, PluginReducers::empty());
    let mut results = Vec::with_capacity(paths.len());
    for path in paths {
        let entry = self.get_single_file_facts(path, use_cache, vfs, &pipeline);
        results.push(entry);
    }
    results
}

fn get_single_file_facts(
    &mut self,
    path: &str,
    use_cache: bool,
    vfs: &dyn Vfs,
    pipeline: &Pipeline,
) -> JsFileFactsEntry {
    let rel_path = to_root_relative(path, &self.root);
    let abs_path = if std::path::Path::new(path).is_absolute() {
        normalize_path(std::path::Path::new(path))
    } else {
        normalize_path(&self.root.join(path))
    };

    if use_cache {
        if let Some(entry) = self.try_cache_hit(&rel_path, &abs_path, vfs, pipeline) {
            return entry;
        }
    }

    self.extract_fresh(path, &rel_path, &abs_path, vfs, pipeline)
}

fn try_cache_hit(
    &mut self,
    rel_path: &str,
    abs_path: &std::path::Path,
    vfs: &dyn Vfs,
    pipeline: &Pipeline,
) -> Option<JsFileFactsEntry> {
    // Requires a blob cache (only present for git-backed builds).
    let git_cache = self.git_cache.as_ref().map(std::sync::Arc::clone)?;

    // Check if this file was part of the last build.
    let stored_hash = self
        .result
        .content_hashes
        .iter()
        .find(|(p, _)| p == rel_path)
        .map(|(_, h)| *h)?;

    // Hash the file on disk and compare.
    let content = vfs.read(abs_path).ok()?;
    let current_hash = ContentHash::from_bytes(&content).0;
    if current_hash != stored_hash {
        return None;
    }

    // Cache hit: fetch specifiers from blob store.
    let cached = git_cache.get(&stored_hash)?;

    let exports = cached.exports.iter().map(cached_export_to_js).collect();
    let annotations = cached.annotations.iter().map(|a| JsAnnotation {
        key: a.key.clone(),
        value: a.value.clone(),
    }).collect();

    // Resolve specifiers from cached string data.
    let mut imports = Vec::with_capacity(cached.imports.len());
    for imp in &cached.imports {
        let mut temp_graph = ImportGraph::new();
        let empty_facts = FactsMap::new();
        let mut temp_diag = DiagnosticBag::new();
        let mut ctx = ReducerContext {
            graph: &mut temp_graph,
            facts: &empty_facts,
            interner: &mut self.result.interner,
            vfs,
            root: &self.root,
            diagnostics: &mut temp_diag,
            topology: &self.topology,
            file_set: Some(&self.file_set),
            extension_index: Some(&self.extension_index),
            config: Some(&self.config),
            reducer_cache: &mut self.reducer_cache,
        };
        let resolution = pipeline.resolve_specifier_for_file(&imp.specifier, abs_path, &mut ctx);
        let (resolved_path, external_package) =
            resolution_to_path_and_package(&resolution, &self.result.interner);
        imports.push(JsResolvedImport {
            specifier: imp.specifier.clone(),
            resolved_path,
            external_package,
            kind: import_kind_str(imp.is_side_effect, imp.is_dynamic, imp.is_type_only, &resolution).to_owned(),
            is_type_only: imp.is_type_only,
        });
    }

    Some(JsFileFactsEntry {
        status: "ok".to_string(),
        path: rel_path.to_string(),
        imports,
        exports,
        annotations,
    })
}

fn extract_fresh(
    &mut self,
    original_path: &str,
    rel_path: &str,
    abs_path: &std::path::Path,
    vfs: &dyn Vfs,
    pipeline: &Pipeline,
) -> JsFileFactsEntry {
    if vfs.read(abs_path).is_err() {
        return JsFileFactsEntry {
            status: "not_found".to_string(),
            path: original_path.to_string(),
            imports: vec![],
            exports: vec![],
            annotations: vec![],
        };
    }

    let rel = RootRelativePath::new(rel_path);
    let file_id = FileId::from_root_relative(&rel, &mut self.result.interner);

    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();

    let fact = match extract_file_fact(
        abs_path,
        &self.root,
        file_id,
        &mut self.result.interner,
        vfs,
        &mut diagnostics,
        &registry,
    ) {
        Some(f) => f,
        None => {
            return JsFileFactsEntry {
                status: "not_found".to_string(),
                path: original_path.to_string(),
                imports: vec![],
                exports: vec![],
                annotations: vec![],
            };
        }
    };

    let exports = fact
        .parsed
        .exports
        .iter()
        .map(|e| export_record_to_js(e, &self.result.interner))
        .collect();
    let annotations = fact.annotations.raw_entries().iter().map(|a| JsAnnotation {
        key: a.key.clone(),
        value: a.value.clone(),
    }).collect();

    let mut imports = Vec::with_capacity(fact.parsed.imports.len());
    for imp in &fact.parsed.imports {
        let specifier = self.result.interner.resolve(imp.specifier.0).to_owned();
        let mut temp_graph = ImportGraph::new();
        let empty_facts = FactsMap::new();
        let mut temp_diag = DiagnosticBag::new();
        let mut ctx = ReducerContext {
            graph: &mut temp_graph,
            facts: &empty_facts,
            interner: &mut self.result.interner,
            vfs,
            root: &self.root,
            diagnostics: &mut temp_diag,
            topology: &self.topology,
            file_set: Some(&self.file_set),
            extension_index: Some(&self.extension_index),
            config: Some(&self.config),
            reducer_cache: &mut self.reducer_cache,
        };
        let resolution = pipeline.resolve_specifier_for_file(&specifier, abs_path, &mut ctx);
        let (resolved_path, external_package) =
            resolution_to_path_and_package(&resolution, &self.result.interner);
        imports.push(JsResolvedImport {
            specifier,
            resolved_path,
            external_package,
            kind: import_kind_str(imp.is_side_effect, imp.is_dynamic, imp.is_type_only, &resolution).to_owned(),
            is_type_only: imp.is_type_only,
        });
    }

    JsFileFactsEntry {
        status: "ok".to_string(),
        path: rel_path.to_string(),
        imports,
        exports,
        annotations,
    }
}
```

Note on the `DiagnosticBag` import: `DiagnosticBag` is already imported in the file via `soll_core`. The `JsAnnotation` import is also already in scope. The new uses of `FactCollectorRegistry` etc. come from the imports added in Step 3.

- [ ] **Step 6: Run tests to verify they pass**

```bash
cargo nextest-soll run -p soll-napi --test get_file_facts_tests 2>&1 | grep -E "PASS|FAIL|error"
```

Expected: all 7 tests PASS.

- [ ] **Step 7: Run full napi test suite to check for regressions**

```bash
cargo nextest-soll run -p soll-napi 2>&1 | tail -10
```

Expected: all PASS.

- [ ] **Step 8: Commit**

```bash
git add crates/napi/src/graph_api.rs crates/napi/tests/get_file_facts_tests.rs
git commit -m "feat(napi): implement SollInner::get_file_facts with fresh extraction and cache-hit path"
```

---

### Task 4: Add `Soll::get_file_facts` NAPI wrapper

**Files:**
- Modify: `crates/napi/src/graph_api.rs`

- [ ] **Step 1: Add the NAPI wrapper inside `impl Soll`**

In `crates/napi/src/graph_api.rs`, locate the `impl Soll` block (inside `#[cfg(not(test))]`). Add the following method after `rebuild`:

```rust
/// Return resolved import/export facts for each path in `paths`.
///
/// `paths` may be absolute or root-relative. The result array is parallel
/// to `paths`: index N of the result corresponds to index N of `paths`.
///
/// Files that do not exist on disk return `{ status: "not_found" }` rather
/// than causing an error. The graph is never mutated.
///
/// `options.useCache` defaults to `false`. When `true`, files whose content
/// hash matches the last build are served from the blob cache without
/// re-parsing.
#[napi]
pub fn get_file_facts(
    &mut self,
    paths: Vec<String>,
    options: Option<JsGetFileFactsOptions>,
) -> napi::Result<Vec<JsFileFactsEntry>> {
    let use_cache = options.and_then(|o| o.use_cache).unwrap_or(false);
    Ok(self.inner.get_file_facts(&paths, use_cache, &OsFs))
}
```

- [ ] **Step 2: Verify it compiles**

```bash
cargo build -p soll-napi 2>&1 | grep -E "^error|warning\[" | head -20
```

Expected: no errors. (Warnings about unused imports are fine — they'll be resolved once the TypeScript layer is done.)

- [ ] **Step 3: Run full napi test suite**

```bash
cargo nextest-soll run -p soll-napi 2>&1 | tail -10
```

Expected: all PASS.

- [ ] **Step 4: Commit**

```bash
git add crates/napi/src/graph_api.rs
git commit -m "feat(napi): expose Soll::get_file_facts NAPI method"
```

---

### Task 5: Add TypeScript types and `getFileFacts` to `index.ts`

**Files:**
- Modify: `crates/napi/src/index.ts`

- [ ] **Step 1: Locate the existing interface in `index.ts`**

Open `crates/napi/src/index.ts`. Find the `SollInstance` interface and the last exported interface/type above it to know where to insert the new types.

- [ ] **Step 2: Add the new interfaces before `SollInstance`**

Add the following TypeScript definitions before the `SollInstance` interface (or after `JsAnnotation` if it exists in the file):

```ts
export interface ResolvedImport {
  /** The original import specifier string (e.g. `"./utils"` or `"react"`). */
  specifier: string
  /** Root-relative path to the resolved file, or `null` for external/unresolved. */
  resolvedPath: string | null
  /** Package name for external imports (e.g. `"react"`), or `null` otherwise. */
  externalPackage: string | null
  /** Import classification. */
  kind: 'resolved' | 'unresolved' | 'external' | 'type_only' | 'dynamic' | 'side_effect'
  /** Whether this is `import type { … }` or `import { type … }`. */
  isTypeOnly: boolean
}

export interface ExportRecord {
  /** Export kind. */
  kind: 'named' | 'default' | 're_export_named' | 're_export_wildcard' | 're_export_namespace'
  /** Exported binding names visible to importers. */
  names: string[]
  /** Source specifier for re-exports; `null` for local exports. */
  source: string | null
  /** Whether this is `export type { … }`. */
  isTypeOnly: boolean
}

export type FileFactsEntry =
  | { status: 'ok'; path: string; imports: ResolvedImport[]; exports: ExportRecord[]; annotations: JsAnnotation[] }
  | { status: 'not_found'; path: string; imports: []; exports: []; annotations: [] }
```

- [ ] **Step 3: Add `getFileFacts` to `SollInstance`**

Inside the `SollInstance` interface, add:

```ts
getFileFacts(paths: string[], options?: { useCache?: boolean }): FileFactsEntry[]
```

- [ ] **Step 4: Run typecheck**

```bash
bun run --filter './packages/*' build && bun run typecheck 2>&1 | tail -20
```

Expected: no type errors.

- [ ] **Step 5: Run full verification**

```bash
cargo xtask verify 2>&1 | tail -20
```

Expected: all checks pass (fmt, clippy, nextest, bun build, typecheck, bun test).

- [ ] **Step 6: Commit**

```bash
git add crates/napi/src/index.ts
git commit -m "feat(napi): add TypeScript types and getFileFacts to SollInstance interface"
```

---

## Self-Review

**Spec coverage:**

| Spec requirement | Covered by |
|-----------------|-----------|
| `paths` absolute or root-relative | `to_root_relative` + `normalize_path` in `get_single_file_facts` |
| Result array parallel to input | `for path in paths` collects in order |
| `useCache: false` default — always fresh | `options.and_then(|o| o.use_cache).unwrap_or(false)` |
| `useCache: true` — cache hit path | `try_cache_hit` checks `content_hashes` + `git_cache` |
| Per-file `not_found` status | `vfs.read(abs_path).is_err()` returns `not_found` entry |
| No graph mutation | Temp `ImportGraph::new()` passed to `ReducerContext` |
| No cache writes | No `git_cache.put()` or `git_cache.flush()` calls |
| Specifier resolution uses instance context | `ReducerContext` uses `self.topology`, `self.file_set`, `self.extension_index`, `self.config` |
| `JsAnnotation[]` annotations (raw postcard bytes) | `fact.annotations.raw_entries()` → `JsAnnotation { key, value }` |
| TypeScript discriminated union | `FileFactsEntry` in `index.ts` |

**Placeholder scan:** No TBDs or TODOs found.

**Type consistency:** `JsFileFactsEntry`, `JsResolvedImport`, `JsExportRecord` defined in Task 2 and used consistently in Tasks 3, 4, 5. `Pipeline::resolve_specifier_for_file` defined in Task 1 and used in Task 3.
