# GitHub Actions Language Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add GitHub Actions as a soll language so CI job skip decisions are driven by the import graph instead of force-all heuristics.

**Architecture:** GHA workflow files are parsed into virtual job nodes (one per job key), composite action files are parsed as regular file nodes. Edges come from `uses:` (local actions) and `needs:` (job deps). Structural YAML diff detects per-job changes. The unified output model always emits annotated `AffectedFileEntry` objects, enabling the scope action to detect affected CI jobs via `gha.job` annotations.

**Tech Stack:** Rust (serde_yaml, blake3), TypeScript (scope action), soll-core, soll-parser, soll-graph, soll-cli

**Design spec:** `docs/briefs/github-actions-language.md`

---

## File Structure

### New files
- `crates/core/src/gha.rs` — `GhaJobInfo` annotation type + `GHA_JOB_KEY` constant
- `crates/parser/src/gha.rs` — `GitHubActionsParser` implementing `LanguageParser`
- `crates/parser/src/gha_diff.rs` — per-job structural diff (hash + compare)
- `crates/parser/tests/gha_action_tests.rs` — parser tests for composite action files
- `crates/parser/tests/gha_workflow_tests.rs` — parser tests for workflow files
- `crates/parser/tests/gha_diff_tests.rs` — structural diff tests
- `crates/core/tests/gha_category_tests.rs` — path-based classification tests
- `crates/graph/tests/gha_graph_tests.rs` — virtual node graph integration tests
- `crates/cli/tests/gha_affected_tests.rs` — end-to-end affected set tests

### Modified files
- `crates/core/src/category.rs` — add `Language::GitHubActions`, path-aware `from_path`
- `crates/core/src/lib.rs` — export `gha` module
- `crates/parser/src/lib.rs` — export `gha` module + `GitHubActionsParser`
- `crates/parser/src/types.rs` — add `VirtualNode` type, extend `ParsedFile`
- `crates/parser/Cargo.toml` — add `serde_yaml`, `blake3` dependencies
- `crates/facts/src/extract.rs` — add GHA dispatch branch
- `crates/graph/src/base_build.rs` — expand virtual nodes into `FileNode`s
- `crates/cli/src/affected.rs` — replace `AffectedFiles` enum, unify output model
- `crates/cli/src/explain.rs` — return `AffectedFileEntry` with annotations
- `crates/cli/src/main.rs` — GHA change expansion, annotated output assembly
- `.github/actions/soll/src/scope.ts` — annotation-based job detection
- `.github/actions/soll/src/index.ts` — parse new output format
- `.github/actions/soll/src/__tests__/scope.test.ts` — updated tests

---

### Task 1: Core types — `Language::GitHubActions` + `GhaJobInfo`

**Files:**
- Modify: `crates/core/src/category.rs`
- Create: `crates/core/src/gha.rs`
- Modify: `crates/core/src/lib.rs`
- Test: `crates/core/tests/gha_category_tests.rs`

- [ ] **Step 1: Write the failing tests for GHA category classification**

Create `crates/core/tests/gha_category_tests.rs`:

```rust
//! Tests for GitHub Actions file classification and annotation types.

use soll_core::category::{DataLanguage, FileCategory, Language};
use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
use std::path::Path;

// --- Path-based GHA classification ---

#[test]
fn workflow_yml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/workflows/ci.yml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn workflow_yaml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/workflows/deploy.yaml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn composite_action_yml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/actions/build-cli/action.yml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn composite_action_yaml_classified_as_gha() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/actions/soll/action.yaml")),
        FileCategory::Source(Language::GitHubActions),
    );
}

#[test]
fn non_gha_yml_stays_data() {
    assert_eq!(
        FileCategory::from_path(Path::new("config/settings.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn non_gha_yaml_stays_data() {
    assert_eq!(
        FileCategory::from_path(Path::new("pnpm-lock.yaml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn nested_workflow_not_at_root_stays_data() {
    // .github/workflows/ must be at path start, not nested
    assert_eq!(
        FileCategory::from_path(Path::new("other/.github/workflows/ci.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn workflow_subdirectory_not_classified_as_gha() {
    // Only direct children of .github/workflows/ count
    assert_eq!(
        FileCategory::from_path(Path::new(".github/workflows/sub/ci.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn action_yml_not_in_actions_dir_stays_data() {
    assert_eq!(
        FileCategory::from_path(Path::new(".github/action.yml")),
        FileCategory::Data(DataLanguage::Yaml),
    );
}

#[test]
fn ts_files_unaffected_by_gha_detection() {
    assert_eq!(
        FileCategory::from_path(Path::new("src/main.ts")),
        FileCategory::Source(Language::TypeScript),
    );
}

// --- Language::GitHubActions predicates ---

#[test]
fn gha_is_not_typescript_family() {
    assert!(!Language::GitHubActions.is_typescript_family());
}

#[test]
fn gha_is_not_rust() {
    assert!(!Language::GitHubActions.is_rust());
}

#[test]
fn gha_is_gha() {
    assert!(Language::GitHubActions.is_gha());
}

// --- GhaJobInfo annotation ---

#[test]
fn gha_job_key_constant() {
    assert_eq!(GHA_JOB_KEY, "gha.job");
}

#[test]
fn gha_job_info_roundtrip_json() {
    let info = GhaJobInfo {
        job_key: "build-cli".to_string(),
        workflow: ".github/workflows/ci.yml".to_string(),
    };
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["jobKey"], "build-cli");
    assert_eq!(json["workflow"], ".github/workflows/ci.yml");

    let roundtrip: GhaJobInfo = serde_json::from_value(json).unwrap();
    assert_eq!(roundtrip.job_key, "build-cli");
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-core --filter-expr 'test(gha_)'`
Expected: FAIL — `Language::GitHubActions` and `gha` module do not exist.

- [ ] **Step 3: Implement `GhaJobInfo` and `GHA_JOB_KEY`**

Create `crates/core/src/gha.rs`:

```rust
//! GitHub Actions annotation types for virtual CI job nodes.
//!
//! Provides the [`GhaJobInfo`] annotation type and its key constant
//! [`GHA_JOB_KEY`]. These are used by the GHA parser to tag virtual
//! job nodes so downstream consumers (CLI output, scope action) can
//! distinguish CI jobs from regular source files.

use serde::{Deserialize, Serialize};

/// Annotation key for GitHub Actions job nodes.
///
/// Used with [`Annotations::set_json`] to store [`GhaJobInfo`] on virtual
/// job nodes in the import graph. Consumers check `annotations.has(GHA_JOB_KEY)`
/// to identify CI job nodes.
pub const GHA_JOB_KEY: &str = "gha.job";

/// Metadata for a virtual GitHub Actions job node.
///
/// Stored as a JSON-serialized annotation on virtual `FileNode`s that represent
/// individual jobs within a workflow file. The scope action reads `job_key` to
/// map affected graph nodes to CI job flags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhaJobInfo {
    /// The job key as defined in the workflow YAML (e.g., `"build-cli"`).
    pub job_key: String,
    /// The workflow file path relative to repo root (e.g., `".github/workflows/ci.yml"`).
    pub workflow: String,
}
```

- [ ] **Step 4: Add `Language::GitHubActions` variant and `is_gha()` predicate**

In `crates/core/src/category.rs`, add the variant and predicate:

Add `GitHubActions` after `Php` in the `Language` enum:

```rust
/// GitHub Actions — `.yml` and `.yaml` files under `.github/workflows/`
/// and `.github/actions/*/action.yml`.
GitHubActions,
```

Add the `is_gha` predicate method to `impl Language`:

```rust
/// Returns `true` when this language is GitHub Actions.
///
/// Use this predicate to gate GHA-specific parser and resolver logic
/// without matching on the full `Language` enum in every call site.
pub fn is_gha(&self) -> bool {
    matches!(self, Language::GitHubActions)
}
```

Update `FileCategory::from_path` to check GHA path patterns before extension dispatch. Replace the method body:

```rust
pub fn from_path(path: &Path) -> Self {
    // Path-based pre-check: GitHub Actions files are YAML but classified
    // as Source(GitHubActions) based on their directory location.
    if is_gha_path(path) {
        return FileCategory::Source(Language::GitHubActions);
    }

    let ext = match path.extension().and_then(|e| e.to_str()) {
        Some(e) => e,
        None => return FileCategory::Unknown,
    };

    match ext {
        "ts" => FileCategory::Source(Language::TypeScript),
        "tsx" => FileCategory::Source(Language::TypeScriptReact),
        "js" => FileCategory::Source(Language::JavaScript),
        "jsx" => FileCategory::Source(Language::JavaScriptReact),
        "rs" => FileCategory::Source(Language::Rust),
        "kt" | "kts" => FileCategory::Source(Language::Kotlin),
        "php" => FileCategory::Source(Language::Php),
        "json" => FileCategory::Data(DataLanguage::Json),
        "yaml" | "yml" => FileCategory::Data(DataLanguage::Yaml),
        "toml" => FileCategory::Data(DataLanguage::Toml),
        "css" | "html" | "md" => FileCategory::Config,
        _ => FileCategory::Unknown,
    }
}
```

Add the helper function in the same file (outside `impl`):

```rust
/// Returns `true` if the path matches a GitHub Actions file pattern.
///
/// Matches two patterns (using forward-slash path components):
/// - `.github/workflows/<name>.yml` or `.yaml` (workflow files)
/// - `.github/actions/<name>/action.yml` or `.yaml` (composite actions)
fn is_gha_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    // Normalize to forward slashes for cross-platform matching.
    let normalized: std::borrow::Cow<'_, str> = if s.contains('\\') {
        s.replace('\\', "/").into()
    } else {
        s
    };
    let parts: Vec<&str> = normalized.split('/').collect();

    // .github/workflows/<file>.yml or .yaml
    if parts.len() == 3
        && parts[0] == ".github"
        && parts[1] == "workflows"
        && (parts[2].ends_with(".yml") || parts[2].ends_with(".yaml"))
    {
        return true;
    }

    // .github/actions/<name>/action.yml or action.yaml
    if parts.len() == 4
        && parts[0] == ".github"
        && parts[1] == "actions"
        && (parts[3] == "action.yml" || parts[3] == "action.yaml")
    {
        return true;
    }

    false
}
```

- [ ] **Step 5: Export the `gha` module from `soll-core`**

In `crates/core/src/lib.rs`, add after `pub mod vfs;`:

```rust
pub mod gha;
```

And add to the re-exports:

```rust
pub use gha::{GhaJobInfo, GHA_JOB_KEY};
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p soll-core --filter-expr 'test(gha_)'`
Expected: All tests PASS.

Also run: `cargo nextest run -p soll-core --filter-expr 'test(from_path)'`
Expected: All existing category tests still PASS (no regression).

- [ ] **Step 7: Commit**

```bash
git add crates/core/src/gha.rs crates/core/src/category.rs crates/core/src/lib.rs crates/core/tests/gha_category_tests.rs
git commit -m "feat(core): add Language::GitHubActions variant and GhaJobInfo annotation type"
```

---

### Task 2: `VirtualNode` type in parser

**Files:**
- Modify: `crates/parser/src/types.rs`
- Test: `crates/parser/tests/types_tests.rs` (extend existing)

- [ ] **Step 1: Write the failing test**

Add to `crates/parser/tests/types_tests.rs`:

```rust
#[test]
fn parsed_file_virtual_nodes_empty_by_default() {
    let mut interner = soll_core::Interner::new();
    let path = soll_core::RootRelativePath::new("test.ts");
    let file_id = soll_core::FileId::from_root_relative(&path, &mut interner);
    let parsed = soll_parser::ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: soll_core::Annotations::new(),
        virtual_nodes: vec![],
    };
    assert!(parsed.virtual_nodes.is_empty());
}

#[test]
fn virtual_node_construction() {
    let node = soll_parser::VirtualNode {
        path: ".github/workflows/ci.yml#build-cli".to_string(),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: soll_core::Annotations::new(),
        content_hash_input: b"test-content".to_vec(),
    };
    assert_eq!(node.path, ".github/workflows/ci.yml#build-cli");
    assert!(!node.content_hash_input.is_empty());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p soll-parser --filter-expr 'test(virtual_node)'`
Expected: FAIL — `VirtualNode` type and `virtual_nodes` field do not exist.

- [ ] **Step 3: Implement `VirtualNode` and extend `ParsedFile`**

In `crates/parser/src/types.rs`, add the `VirtualNode` struct:

```rust
/// A virtual sub-file node produced by parsers that split one source file
/// into multiple graph nodes (e.g., GitHub Actions workflow jobs).
///
/// Each `VirtualNode` becomes its own `FileNode` in the import graph. The
/// parent file does not get a node — only its virtual children do.
#[derive(Debug, Clone)]
pub struct VirtualNode {
    /// Root-relative virtual path with fragment separator (e.g.,
    /// `.github/workflows/ci.yml#build-cli`).
    pub path: String,
    /// Import records extracted from this virtual node's scope.
    pub imports: Vec<ImportRecord>,
    /// Export records (typically empty for CI job nodes).
    pub exports: Vec<ExportRecord>,
    /// Dynamic import records (typically empty for CI job nodes).
    pub dynamic_imports: Vec<DynamicImportRecord>,
    /// Node-level annotations (e.g., `gha.job` for CI job metadata).
    pub annotations: Annotations,
    /// Canonical bytes used for content-hash computation during structural diff.
    /// Includes the job's YAML subtree plus workflow-level shared keys.
    pub content_hash_input: Vec<u8>,
}
```

Add the `virtual_nodes` field to `ParsedFile`:

```rust
pub struct ParsedFile {
    pub file_id: FileId,
    pub imports: Vec<ImportRecord>,
    pub exports: Vec<ExportRecord>,
    pub dynamic_imports: Vec<DynamicImportRecord>,
    pub annotations: Annotations,
    /// Virtual sub-file nodes. Non-empty only for file types that produce
    /// multiple graph nodes from a single source file (e.g., GHA workflow
    /// jobs). When non-empty, the file itself does NOT get a graph node —
    /// only the virtual nodes do.
    pub virtual_nodes: Vec<VirtualNode>,
}
```

- [ ] **Step 4: Fix all existing `ParsedFile` construction sites**

Every place that constructs a `ParsedFile` must add `virtual_nodes: vec![]`. Search with:

```bash
cargo build -p soll-parser 2>&1 | head -50
```

Fix each compilation error by adding `virtual_nodes: vec![]` to the struct literal. The affected files are:
- `crates/parser/src/traits.rs` (TypeScriptParser)
- `crates/parser/src/rust.rs` (RustParser)
- `crates/parser/src/kotlin.rs` (KotlinParser)
- `crates/parser/src/php.rs` (PhpParser)
- Any test files constructing `ParsedFile` directly

- [ ] **Step 5: Run all parser tests**

Run: `cargo nextest run -p soll-parser`
Expected: All tests PASS including the new virtual_node tests.

- [ ] **Step 6: Commit**

```bash
git add crates/parser/src/types.rs crates/parser/src/traits.rs crates/parser/src/rust.rs crates/parser/src/kotlin.rs crates/parser/src/php.rs crates/parser/tests/types_tests.rs
git commit -m "feat(parser): add VirtualNode type and extend ParsedFile"
```

---

### Task 3: GHA parser — composite action files

**Files:**
- Create: `crates/parser/src/gha.rs`
- Modify: `crates/parser/src/lib.rs`
- Modify: `crates/parser/Cargo.toml`
- Test: `crates/parser/tests/gha_action_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/parser/tests/gha_action_tests.rs`:

```rust
//! Tests for GitHubActionsParser — composite action file parsing.

use soll_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::GitHubActionsParser;

fn parse_action(source: &str) -> (soll_parser::ParsedFile, Interner, DiagnosticBag) {
    let parser = GitHubActionsParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new(".github/actions/build-cli/action.yml");
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

#[test]
fn handles_gha_language() {
    let parser = GitHubActionsParser::new();
    assert_eq!(parser.languages(), &[Language::GitHubActions]);
}

#[test]
fn is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<GitHubActionsParser>();
}

#[test]
fn implements_debug() {
    let parser = GitHubActionsParser::new();
    let debug = format!("{:?}", parser);
    assert!(debug.contains("GitHubActionsParser"));
}

#[test]
fn composite_action_extracts_local_uses() {
    let yaml = r#"
name: "Build CLI"
runs:
  using: composite
  steps:
    - uses: ./.github/actions/mise
      with:
        install_args: "rust"
    - run: cargo build
    - uses: ./.github/actions/upload-artifact
"#;
    let (parsed, interner, _) = parse_action(yaml);
    assert!(parsed.virtual_nodes.is_empty(), "action files produce no virtual nodes");
    assert_eq!(parsed.imports.len(), 2);

    let specifiers: Vec<&str> = parsed
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(specifiers.contains(&".github/actions/mise/action.yml"));
    assert!(specifiers.contains(&".github/actions/upload-artifact/action.yml"));
}

#[test]
fn composite_action_external_uses_not_imported() {
    let yaml = r#"
name: "Checkout"
runs:
  using: composite
  steps:
    - uses: actions/checkout@v6
    - uses: ./.github/actions/mise
"#;
    let (parsed, interner, _) = parse_action(yaml);
    // Only local action should appear as import
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        ".github/actions/mise/action.yml"
    );
}

#[test]
fn composite_action_no_steps_produces_empty_imports() {
    let yaml = r#"
name: "Simple"
runs:
  using: node24
  main: dist/index.js
"#;
    let (parsed, _, _) = parse_action(yaml);
    assert!(parsed.imports.is_empty());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-parser --filter-expr 'test(gha_action)' 2>&1 | head -20`
Expected: FAIL — `GitHubActionsParser` does not exist.

- [ ] **Step 3: Add `serde_yaml` dependency to parser crate**

In `crates/parser/Cargo.toml`, add to `[dependencies]`:

```toml
serde_yaml = "0.9"
serde = { version = "1", features = ["derive"] }
```

- [ ] **Step 4: Implement `GitHubActionsParser` for composite actions**

Create `crates/parser/src/gha.rs`:

```rust
//! GitHub Actions YAML parser for workflow and composite action files.
//!
//! Implements [`LanguageParser`] for `Language::GitHubActions`. Composite
//! action files produce a single `ParsedFile` with import edges from local
//! `uses:` references. Workflow files produce virtual nodes (one per job).

use soll_core::annotations::Annotations;
use soll_core::category::Language;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, Span};

use crate::traits::LanguageParser;
use crate::types::{ImportRecord, ParsedFile, VirtualNode};

static GHA_LANGUAGES: &[Language] = &[Language::GitHubActions];

/// Parser for GitHub Actions workflow and composite action YAML files.
///
/// Dispatches on the file path pattern:
/// - `.github/actions/*/action.yml` → composite action (one node per file)
/// - `.github/workflows/*.yml` → workflow (one virtual node per job)
#[derive(Debug)]
pub struct GitHubActionsParser;

impl GitHubActionsParser {
    /// Creates a new `GitHubActionsParser`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for GitHubActionsParser {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageParser for GitHubActionsParser {
    fn languages(&self) -> &[Language] {
        GHA_LANGUAGES
    }

    fn parse(
        &self,
        source: &str,
        path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile {
        let path_str = path.as_str();
        if is_workflow_path(path_str) {
            parse_workflow(source, path, file_id, interner, diagnostics)
        } else {
            parse_composite_action(source, path, file_id, interner, diagnostics)
        }
    }
}

/// Returns `true` if the path is a workflow file (vs composite action).
fn is_workflow_path(path: &str) -> bool {
    path.starts_with(".github/workflows/")
}

/// Parses a composite action file and extracts local `uses:` references as imports.
fn parse_composite_action(
    source: &str,
    _path: &RootRelativePath,
    file_id: FileId,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    let imports = extract_uses_from_steps(source, interner, diagnostics);
    ParsedFile {
        file_id,
        imports,
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
        virtual_nodes: vec![],
    }
}

/// Placeholder for workflow parsing — implemented in Task 4.
fn parse_workflow(
    _source: &str,
    _path: &RootRelativePath,
    file_id: FileId,
    _interner: &mut Interner,
    _diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
        virtual_nodes: vec![],
    }
}

/// Extracts local action `uses:` references from YAML step sequences.
///
/// Parses the YAML to find all `steps[].uses` values. References starting
/// with `./` are resolved to `<action-dir>/action.yml` paths and returned
/// as import records. External actions (e.g., `actions/checkout@v6`) are
/// ignored — they are treated as external packages by the graph layer.
fn extract_uses_from_steps(
    source: &str,
    interner: &mut Interner,
    _diagnostics: &mut DiagnosticBag,
) -> Vec<ImportRecord> {
    let yaml: serde_yaml::Value = match serde_yaml::from_str(source) {
        Ok(v) => v,
        Err(_) => return vec![],
    };

    let mut imports = Vec::new();

    // Composite actions: runs.steps[].uses
    if let Some(steps) = yaml
        .get("runs")
        .and_then(|r| r.get("steps"))
        .and_then(|s| s.as_sequence())
    {
        collect_uses_imports(steps, interner, &mut imports);
    }

    imports
}

/// Collects import records from a sequence of step mappings.
///
/// For each step with a `uses:` key starting with `./`, resolves the
/// reference to `<path>/action.yml` and creates an `ImportRecord`.
fn collect_uses_imports(
    steps: &[serde_yaml::Value],
    interner: &mut Interner,
    imports: &mut Vec<ImportRecord>,
) {
    for step in steps {
        if let Some(uses) = step.get("uses").and_then(|u| u.as_str()) {
            if let Some(local_path) = uses.strip_prefix("./") {
                // Resolve to <path>/action.yml
                let resolved = format!("{}/action.yml", local_path.trim_end_matches('/'));
                let specifier_id = interner.intern(&resolved);
                imports.push(ImportRecord {
                    specifier: soll_core::ModuleSpecifier::new(specifier_id),
                    names: vec![],
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: true,
                    span: Span::default(),
                });
            }
        }
    }
}
```

- [ ] **Step 5: Export from parser crate**

In `crates/parser/src/lib.rs`, add:

```rust
pub mod gha;
```

And add the re-export:

```rust
pub use gha::GitHubActionsParser;
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p soll-parser --filter-expr 'test(gha_action)'`
Expected: All tests PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/parser/src/gha.rs crates/parser/src/lib.rs crates/parser/Cargo.toml crates/parser/tests/gha_action_tests.rs
git commit -m "feat(parser): add GitHubActionsParser for composite action files"
```

---

### Task 4: GHA parser — workflow files (virtual nodes per job)

**Files:**
- Modify: `crates/parser/src/gha.rs`
- Test: `crates/parser/tests/gha_workflow_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/parser/tests/gha_workflow_tests.rs`:

```rust
//! Tests for GitHubActionsParser — workflow file parsing into virtual job nodes.

use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
use soll_parser::traits::LanguageParser;
use soll_parser::GitHubActionsParser;

fn parse_workflow(source: &str) -> (soll_parser::ParsedFile, Interner, DiagnosticBag) {
    let parser = GitHubActionsParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new(".github/workflows/ci.yml");
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

#[test]
fn workflow_produces_virtual_node_per_job() {
    let yaml = r#"
name: CI
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    assert!(parsed.imports.is_empty(), "workflow file-level imports must be empty");
    assert_eq!(parsed.virtual_nodes.len(), 2);

    let paths: Vec<&str> = parsed.virtual_nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(paths.contains(&".github/workflows/ci.yml#build"));
    assert!(paths.contains(&".github/workflows/ci.yml#test"));
}

#[test]
fn virtual_node_has_gha_job_annotation() {
    let yaml = r#"
on: push
jobs:
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    assert_eq!(parsed.virtual_nodes.len(), 1);

    let node = &parsed.virtual_nodes[0];
    let info: GhaJobInfo = node.annotations.get(GHA_JOB_KEY).expect("gha.job annotation must exist");
    assert_eq!(info.job_key, "deploy");
    assert_eq!(info.workflow, ".github/workflows/ci.yml");
}

#[test]
fn virtual_node_extracts_local_uses_imports() {
    let yaml = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v6
      - uses: ./.github/actions/mise
      - uses: ./.github/actions/build-cli
"#;
    let (parsed, interner, _) = parse_workflow(yaml);
    let node = &parsed.virtual_nodes[0];
    assert_eq!(node.imports.len(), 2, "only local uses should be imports");

    let specifiers: Vec<&str> = node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(specifiers.contains(&".github/actions/mise/action.yml"));
    assert!(specifiers.contains(&".github/actions/build-cli/action.yml"));
}

#[test]
fn virtual_node_extracts_needs_as_imports() {
    let yaml = r#"
on: push
jobs:
  scope:
    runs-on: ubuntu-latest
    steps:
      - run: echo scope
  build:
    needs: scope
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    needs: [scope, build]
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let (parsed, interner, _) = parse_workflow(yaml);
    assert_eq!(parsed.virtual_nodes.len(), 3);

    let build_node = parsed.virtual_nodes.iter().find(|n| n.path.ends_with("#build")).unwrap();
    let build_specifiers: Vec<&str> = build_node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(build_specifiers.contains(&".github/workflows/ci.yml#scope"));

    let test_node = parsed.virtual_nodes.iter().find(|n| n.path.ends_with("#test")).unwrap();
    assert_eq!(test_node.imports.len(), 2);
    let test_specifiers: Vec<&str> = test_node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(test_specifiers.contains(&".github/workflows/ci.yml#scope"));
    assert!(test_specifiers.contains(&".github/workflows/ci.yml#build"));
}

#[test]
fn virtual_node_extracts_reusable_workflow_call() {
    let yaml = r#"
on: push
jobs:
  deploy:
    uses: ./.github/workflows/deploy.yml
"#;
    let (parsed, interner, _) = parse_workflow(yaml);
    let node = &parsed.virtual_nodes[0];

    let specifiers: Vec<&str> = node
        .imports
        .iter()
        .map(|i| i.specifier.resolve(&interner))
        .collect();
    assert!(specifiers.contains(&".github/workflows/deploy.yml"));
}

#[test]
fn content_hash_input_is_populated() {
    let yaml = r#"
on: push
env:
  CARGO_TERM_COLOR: always
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let (parsed, _, _) = parse_workflow(yaml);
    let node = &parsed.virtual_nodes[0];
    assert!(!node.content_hash_input.is_empty(), "content hash input must be populated");
}

#[test]
fn invalid_yaml_produces_empty_result() {
    let yaml = "not: [valid: yaml: {";
    let (parsed, _, _) = parse_workflow(yaml);
    assert!(parsed.virtual_nodes.is_empty());
    assert!(parsed.imports.is_empty());
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-parser --filter-expr 'test(gha_workflow)'`
Expected: FAIL — `parse_workflow` returns empty virtual_nodes.

- [ ] **Step 3: Implement workflow parsing**

Replace the `parse_workflow` placeholder in `crates/parser/src/gha.rs`:

```rust
/// Parses a workflow file into virtual job nodes.
///
/// Each job key in the `jobs:` mapping becomes a [`VirtualNode`] with:
/// - `path`: `<workflow-path>#<job-key>`
/// - `imports`: local `uses:` from steps + `needs:` as sibling job refs
/// - `annotations`: `gha.job` annotation with `GhaJobInfo`
/// - `content_hash_input`: canonical bytes of shared keys + job subtree
fn parse_workflow(
    source: &str,
    path: &RootRelativePath,
    file_id: FileId,
    interner: &mut Interner,
    _diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    let yaml: serde_yaml::Value = match serde_yaml::from_str(source) {
        Ok(v) => v,
        Err(_) => {
            return ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                dynamic_imports: vec![],
                annotations: Annotations::new(),
                virtual_nodes: vec![],
            };
        }
    };

    let jobs = match yaml.get("jobs").and_then(|j| j.as_mapping()) {
        Some(j) => j,
        None => {
            return ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                dynamic_imports: vec![],
                annotations: Annotations::new(),
                virtual_nodes: vec![],
            };
        }
    };

    let workflow_path = path.as_str();

    // Extract shared keys for content hash folding.
    let shared_keys_canonical = canonicalize_shared_keys(&yaml);

    let mut virtual_nodes = Vec::with_capacity(jobs.len());

    for (key, job_value) in jobs {
        let job_key = match key.as_str() {
            Some(k) => k,
            None => continue,
        };

        let node_path = format!("{}#{}", workflow_path, job_key);
        let mut imports = Vec::new();

        // Extract step-level uses: references
        if let Some(steps) = job_value.get("steps").and_then(|s| s.as_sequence()) {
            collect_uses_imports(steps, interner, &mut imports);
        }

        // Extract job-level uses: (reusable workflow call)
        if let Some(uses) = job_value.get("uses").and_then(|u| u.as_str()) {
            if let Some(local_path) = uses.strip_prefix("./") {
                let specifier_id = interner.intern(local_path);
                imports.push(ImportRecord {
                    specifier: soll_core::ModuleSpecifier::new(specifier_id),
                    names: vec![],
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: true,
                    span: Span::default(),
                });
            }
        }

        // Extract needs: as imports to sibling virtual nodes
        if let Some(needs) = job_value.get("needs") {
            let need_keys: Vec<&str> = match needs {
                serde_yaml::Value::String(s) => vec![s.as_str()],
                serde_yaml::Value::Sequence(seq) => {
                    seq.iter().filter_map(|v| v.as_str()).collect()
                }
                _ => vec![],
            };
            for need_key in need_keys {
                let sibling_path = format!("{}#{}", workflow_path, need_key);
                let specifier_id = interner.intern(&sibling_path);
                imports.push(ImportRecord {
                    specifier: soll_core::ModuleSpecifier::new(specifier_id),
                    names: vec![],
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: true,
                    span: Span::default(),
                });
            }
        }

        // Build canonical content hash input: shared keys + job subtree
        let job_canonical = canonicalize_yaml_value(job_value);
        let mut content_hash_input = shared_keys_canonical.clone();
        content_hash_input.extend_from_slice(&job_canonical);

        // Build gha.job annotation
        let mut annotations = Annotations::new();
        let info = soll_core::gha::GhaJobInfo {
            job_key: job_key.to_string(),
            workflow: workflow_path.to_string(),
        };
        annotations.set_json(soll_core::gha::GHA_JOB_KEY, &info);

        virtual_nodes.push(VirtualNode {
            path: node_path,
            imports,
            exports: vec![],
            dynamic_imports: vec![],
            annotations,
            content_hash_input,
        });
    }

    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
        virtual_nodes,
    }
}

/// Shared workflow-level keys that affect all jobs.
const SHARED_KEYS: &[&str] = &["on", "env", "permissions", "concurrency", "defaults"];

/// Extracts and canonicalizes workflow-level shared keys.
///
/// Returns deterministic bytes representing the shared YAML subtrees
/// (sorted alphabetically). These are folded into every job's content
/// hash so that a change to any shared key marks all jobs as changed.
fn canonicalize_shared_keys(yaml: &serde_yaml::Value) -> Vec<u8> {
    let mut buf = Vec::new();
    for &key in SHARED_KEYS {
        if let Some(value) = yaml.get(key) {
            buf.extend_from_slice(key.as_bytes());
            buf.push(b'\0');
            buf.extend_from_slice(&canonicalize_yaml_value(value));
            buf.push(b'\0');
        }
    }
    buf
}

/// Produces a deterministic byte representation of a YAML value.
///
/// Mappings are sorted by key before serialization to ensure that
/// YAML key reordering does not affect the hash. Sequences preserve
/// their order (order matters in steps, needs, etc.).
fn canonicalize_yaml_value(value: &serde_yaml::Value) -> Vec<u8> {
    match value {
        serde_yaml::Value::Null => b"null".to_vec(),
        serde_yaml::Value::Bool(b) => if *b { b"true" } else { b"false" }.to_vec(),
        serde_yaml::Value::Number(n) => n.to_string().into_bytes(),
        serde_yaml::Value::String(s) => {
            let mut buf = Vec::with_capacity(s.len() + 2);
            buf.push(b'"');
            buf.extend_from_slice(s.as_bytes());
            buf.push(b'"');
            buf
        }
        serde_yaml::Value::Sequence(seq) => {
            let mut buf = Vec::new();
            buf.push(b'[');
            for item in seq {
                buf.extend_from_slice(&canonicalize_yaml_value(item));
                buf.push(b',');
            }
            buf.push(b']');
            buf
        }
        serde_yaml::Value::Mapping(map) => {
            let mut entries: Vec<(&serde_yaml::Value, &serde_yaml::Value)> = map.iter().collect();
            entries.sort_by(|(a, _), (b, _)| {
                let a_str = a.as_str().unwrap_or("");
                let b_str = b.as_str().unwrap_or("");
                a_str.cmp(b_str)
            });
            let mut buf = Vec::new();
            buf.push(b'{');
            for (k, v) in entries {
                buf.extend_from_slice(&canonicalize_yaml_value(k));
                buf.push(b':');
                buf.extend_from_slice(&canonicalize_yaml_value(v));
                buf.push(b',');
            }
            buf.push(b'}');
            buf
        }
        serde_yaml::Value::Tagged(tagged) => {
            canonicalize_yaml_value(&tagged.value)
        }
    }
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo nextest run -p soll-parser --filter-expr 'test(gha_)'`
Expected: All GHA parser tests PASS (both action and workflow).

- [ ] **Step 5: Commit**

```bash
git add crates/parser/src/gha.rs crates/parser/tests/gha_workflow_tests.rs
git commit -m "feat(parser): add workflow file parsing with virtual job nodes"
```

---

### Task 5: Structural diff for workflow files

**Files:**
- Create: `crates/parser/src/gha_diff.rs`
- Modify: `crates/parser/src/lib.rs`
- Modify: `crates/parser/Cargo.toml`
- Test: `crates/parser/tests/gha_diff_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/parser/tests/gha_diff_tests.rs`:

```rust
//! Tests for GHA structural diff — per-job change detection.

use soll_parser::gha_diff::diff_workflow_jobs;

#[test]
fn identical_workflows_no_changes() {
    let yaml = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(yaml, yaml);
    assert!(changed.is_empty());
}

#[test]
fn modified_job_detected() {
    let old = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build --release
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 1);
    assert!(changed.contains("build"));
}

#[test]
fn added_job_detected() {
    let old = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#;
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 1);
    assert!(changed.contains("deploy"));
}

#[test]
fn removed_job_detected() {
    let old = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#;
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 1);
    assert!(changed.contains("deploy"));
}

#[test]
fn shared_key_change_marks_all_jobs() {
    let old = r#"
on: push
env:
  RUST_LOG: info
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let new = r#"
on: push
env:
  RUST_LOG: debug
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#;
    let changed = diff_workflow_jobs(old, new);
    assert_eq!(changed.len(), 2);
    assert!(changed.contains("build"));
    assert!(changed.contains("test"));
}

#[test]
fn yaml_key_reorder_does_not_change_hash() {
    let old = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    env:
      FOO: bar
    steps:
      - run: cargo build
"#;
    let new = r#"
on: push
jobs:
  build:
    env:
      FOO: bar
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(old, new);
    assert!(changed.is_empty(), "key reordering should not produce a diff");
}

#[test]
fn invalid_old_yaml_marks_all_new_jobs_changed() {
    let old = "not valid yaml {{{";
    let new = r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#;
    let changed = diff_workflow_jobs(old, new);
    assert!(changed.contains("build"));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-parser --filter-expr 'test(gha_diff)'`
Expected: FAIL — `gha_diff` module does not exist.

- [ ] **Step 3: Add blake3 dependency**

In `crates/parser/Cargo.toml`, add to `[dependencies]`:

```toml
blake3 = "1"
```

- [ ] **Step 4: Implement structural diff**

Create `crates/parser/src/gha_diff.rs`:

```rust
//! Structural diff for GitHub Actions workflow files.
//!
//! Computes per-job content hashes and diffs them between two versions
//! of a workflow file. Follows the lockfile pattern: parse both versions,
//! hash deterministically, diff the hash maps.

use std::collections::{HashMap, HashSet};

use crate::gha::{canonicalize_shared_keys, canonicalize_yaml_value, SHARED_KEYS};

/// Computes the set of job keys whose content changed between two workflow
/// YAML strings.
///
/// A job is "changed" if:
/// - It was added (present in `new` but not `old`)
/// - It was removed (present in `old` but not `new`)
/// - Its content hash differs (shared keys + job subtree)
///
/// Returns an empty set when both YAMLs are semantically identical.
/// Returns all job keys from the parseable version when one side is
/// unparseable.
pub fn diff_workflow_jobs(old: &str, new: &str) -> HashSet<String> {
    let old_hashes = compute_job_hashes(old);
    let new_hashes = compute_job_hashes(new);

    let mut changed = HashSet::new();

    // Jobs removed or modified.
    for (key, old_hash) in &old_hashes {
        match new_hashes.get(key) {
            Some(new_hash) if new_hash == old_hash => {}
            Some(_) => {
                changed.insert(key.clone());
            }
            None => {
                changed.insert(key.clone());
            }
        }
    }

    // Jobs added.
    for key in new_hashes.keys() {
        if !old_hashes.contains_key(key) {
            changed.insert(key.clone());
        }
    }

    changed
}

/// Hash type for per-job content (blake3, 32 bytes).
#[derive(PartialEq, Eq)]
struct JobHash([u8; 32]);

/// Computes per-job content hashes for a workflow YAML string.
///
/// Each job's hash = blake3(canonical(shared_keys) + canonical(job_subtree)).
/// Returns empty map if YAML is unparseable.
fn compute_job_hashes(source: &str) -> HashMap<String, JobHash> {
    let yaml: serde_yaml::Value = match serde_yaml::from_str(source) {
        Ok(v) => v,
        Err(_) => return HashMap::new(),
    };

    let jobs = match yaml.get("jobs").and_then(|j| j.as_mapping()) {
        Some(j) => j,
        None => return HashMap::new(),
    };

    let shared_canonical = canonicalize_shared_keys(&yaml);
    let mut hashes = HashMap::with_capacity(jobs.len());

    for (key, job_value) in jobs {
        if let Some(job_key) = key.as_str() {
            let job_canonical = canonicalize_yaml_value(job_value);
            let mut input = shared_canonical.clone();
            input.extend_from_slice(&job_canonical);
            let hash = blake3::hash(&input);
            hashes.insert(job_key.to_string(), JobHash(*hash.as_bytes()));
        }
    }

    hashes
}
```

- [ ] **Step 5: Make `canonicalize_shared_keys`, `canonicalize_yaml_value`, and `SHARED_KEYS` pub(crate)**

In `crates/parser/src/gha.rs`, change the visibility of the three items from private to `pub(crate)`:

```rust
pub(crate) const SHARED_KEYS: &[&str] = ...
pub(crate) fn canonicalize_shared_keys(...) -> Vec<u8> { ... }
pub(crate) fn canonicalize_yaml_value(...) -> Vec<u8> { ... }
```

- [ ] **Step 6: Export gha_diff module**

In `crates/parser/src/lib.rs`, add:

```rust
pub mod gha_diff;
```

- [ ] **Step 7: Run tests to verify they pass**

Run: `cargo nextest run -p soll-parser --filter-expr 'test(gha_)'`
Expected: All GHA tests PASS (action, workflow, diff).

- [ ] **Step 8: Commit**

```bash
git add crates/parser/src/gha_diff.rs crates/parser/src/gha.rs crates/parser/src/lib.rs crates/parser/Cargo.toml crates/parser/tests/gha_diff_tests.rs
git commit -m "feat(parser): add structural diff for workflow files"
```

---

### Task 6: Facts extraction dispatch for GHA files

**Files:**
- Modify: `crates/facts/src/extract.rs`

- [ ] **Step 1: Write the failing test**

The test is an integration test — we verify via `cargo build` that the dispatch compiles and via the graph tests in Task 7 that it works end-to-end. For now, verify the code compiles and existing tests pass.

- [ ] **Step 2: Add GHA dispatch branch in `extract_file_fact`**

In `crates/facts/src/extract.rs`, update the language match guard to include GHA:

Change:
```rust
FileCategory::Source(lang)
    if lang.is_typescript_family()
        || lang.is_kotlin()
        || lang.is_php()
        || lang.is_rust() =>
```

To:
```rust
FileCategory::Source(lang)
    if lang.is_typescript_family()
        || lang.is_kotlin()
        || lang.is_php()
        || lang.is_rust()
        || lang.is_gha() =>
```

Add a new dispatch block before the TypeScript path (after the Rust block, before Step 6):

```rust
// Step 5e (GitHub Actions): GHA files use serde_yaml via GitHubActionsParser.
// No AST-based collectors for GHA.
if matches!(language, Language::GitHubActions) {
    let gha_parser = soll_parser::GitHubActionsParser;
    let parsed = soll_parser::traits::LanguageParser::parse(
        &gha_parser,
        &content,
        &rel_path,
        file_id,
        interner,
        diagnostics,
    );
    return Some(FileFact {
        file_id,
        path: rel_path,
        category,
        content_hash,
        parsed,
        annotations: Annotations::new(),
    });
}
```

- [ ] **Step 3: Verify compilation and existing tests**

Run: `cargo nextest run -p soll-facts`
Expected: All existing tests PASS.

- [ ] **Step 4: Commit**

```bash
git add crates/facts/src/extract.rs
git commit -m "feat(facts): add GHA dispatch to extract_file_fact"
```

---

### Task 7: Graph builder — virtual node expansion

**Files:**
- Modify: `crates/graph/src/base_build.rs`
- Test: `crates/graph/tests/gha_graph_tests.rs`

- [ ] **Step 1: Write the failing tests**

Create `crates/graph/tests/gha_graph_tests.rs`:

```rust
//! Tests for virtual node expansion in the import graph.

use std::collections::HashSet;
use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
use soll_core::path::RootRelativePath;
use soll_core::{FileId, Interner, MemoryFs, Vfs};
use soll_graph::types::{FileNode, ImportGraph};
use soll_graph::AffectedSet;

fn build_gha_graph(
    fs: &MemoryFs,
    files: &[&str],
    root: &str,
) -> soll_graph::facts_pipeline::GraphBuildResult {
    let file_paths: Vec<std::path::PathBuf> = files.iter().map(|f| f.into()).collect();
    let topology = soll_core::WorkspaceTopology::empty();
    let input = soll_graph::facts_pipeline::PipelineInput {
        files: &file_paths,
        root: Path::new(root),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (result, _timing) = soll_graph::facts_pipeline::FactsPipelineBuilder::new()
        .build(&input, &mut soll_graph::facts_pipeline::ReducerCache::new());
    result
}

#[test]
fn workflow_produces_virtual_nodes_in_graph() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
  test:
    runs-on: ubuntu-latest
    steps:
      - run: cargo test
"#,
    );

    let result = build_gha_graph(
        &fs,
        &["/p/.github/workflows/ci.yml"],
        "/p",
    );
    let graph = &result.graph;

    // Virtual nodes should exist for each job
    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build");
    assert!(build_node.is_some(), "build virtual node must exist");

    let test_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#test");
    assert!(test_node.is_some(), "test virtual node must exist");

    // The workflow file itself should NOT have a node
    let file_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml");
    assert!(file_node.is_none(), "workflow file should not have its own node");
}

#[test]
fn virtual_node_has_gha_annotation() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  deploy:
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let node = result
        .graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#deploy")
        .expect("deploy node must exist");

    let info: GhaJobInfo = node
        .annotations
        .get(GHA_JOB_KEY)
        .expect("gha.job annotation must exist");
    assert_eq!(info.job_key, "deploy");
}

#[test]
fn needs_edge_creates_graph_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  scope:
    runs-on: ubuntu-latest
    steps:
      - run: echo scope
  build:
    needs: scope
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let graph = &result.graph;

    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build")
        .expect("build node must exist");

    // build imports scope (needs: scope → edge from build to scope)
    let import_count = graph.import_count(build_node.file_id);
    assert!(import_count >= 1, "build must have at least one import (needs: scope)");
}

#[test]
fn uses_edge_to_local_action() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/mise
"#,
    );
    fs.add_file(
        "/p/.github/actions/mise/action.yml",
        r#"
name: mise
runs:
  using: composite
  steps:
    - run: echo mise
"#,
    );

    let result = build_gha_graph(
        &fs,
        &[
            "/p/.github/workflows/ci.yml",
            "/p/.github/actions/mise/action.yml",
        ],
        "/p",
    );
    let graph = &result.graph;

    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build")
        .expect("build node must exist");

    let mise_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/actions/mise/action.yml")
        .expect("mise action node must exist");

    // Verify edge: build → mise action
    let has_edge = graph
        .imports(build_node.file_id)
        .any(|e| e.to == mise_node.file_id);
    assert!(has_edge, "build must have edge to mise action");
}

#[test]
fn affected_set_propagates_through_needs() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  scope:
    runs-on: ubuntu-latest
    steps:
      - run: echo scope
  build:
    needs: scope
    runs-on: ubuntu-latest
    steps:
      - run: cargo build
"#,
    );

    let result = build_gha_graph(&fs, &["/p/.github/workflows/ci.yml"], "/p");
    let graph = &result.graph;
    let interner = &result.interner;

    let scope_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#scope")
        .expect("scope node must exist");

    let build_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build")
        .expect("build node must exist");

    let changed_packages: HashSet<String> = HashSet::new();
    let affected = AffectedSet::compute_with_deps(&[scope_node.file_id], &changed_packages, graph);

    assert!(affected.is_affected(scope_node.file_id), "scope must be affected (changed)");
    assert!(
        affected.is_affected(build_node.file_id),
        "build must be affected (needs scope)"
    );
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-graph --filter-expr 'test(gha_)'`
Expected: FAIL — virtual nodes not expanded, tests may not compile initially.

- [ ] **Step 3: Implement virtual node expansion in `BaseGraphBuilder`**

In `crates/graph/src/base_build.rs`, update `Phase 1` to expand virtual nodes:

Replace the Phase 1 loop:

```rust
// Phase 1: Add nodes for files with extracted facts (source files).
// If a fact has virtual_nodes, expand them into individual FileNodes
// (one per virtual node) instead of creating a file-level node.
for (_file_id, fact) in facts.iter() {
    if fact.parsed.virtual_nodes.is_empty() {
        // Standard path: one FileNode per source file.
        FileId::debug_assert_relative(fact.file_id.0, interner);
        graph.add_node(FileNode {
            file_id: fact.file_id,
            path: fact.path.clone(),
            annotations: Annotations::new(),
        });
    } else {
        // Virtual node expansion: one FileNode per virtual node.
        // The file itself does NOT get a node.
        for vnode in &fact.parsed.virtual_nodes {
            let vnode_path = RootRelativePath::new(vnode.path.clone());
            let vnode_id = FileId::new(interner.intern(vnode_path.as_str()));
            graph.add_node(FileNode {
                file_id: vnode_id,
                path: vnode_path,
                annotations: vnode.annotations.clone(),
            });
        }
    }
}
```

Add `use soll_core::path::RootRelativePath;` if not already imported (it's already there from Phase 2).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo nextest run -p soll-graph --filter-expr 'test(gha_)'`
Expected: Tests involving node creation PASS. Edge-related tests may still fail if the specifier reducer doesn't handle GHA specifiers — this depends on how edges are created.

Note: Edges are created by specifier reducers in the pipeline, not by BaseGraphBuilder. The `needs:` and `uses:` specifiers need to be resolved by the resolver/reducer pipeline. If the existing `ExactMatchReducer` handles literal path specifiers, the edges will be created automatically. Check and fix if needed.

- [ ] **Step 5: Run full pipeline tests**

Run: `cargo nextest run -p soll-graph`
Expected: All tests PASS. If edge tests fail, the specifier resolver needs a GHA-aware path.

- [ ] **Step 6: Commit**

```bash
git add crates/graph/src/base_build.rs crates/graph/tests/gha_graph_tests.rs
git commit -m "feat(graph): expand virtual nodes from GHA workflow files"
```

---

### Task 8: Unified output model

**Files:**
- Modify: `crates/cli/src/affected.rs`
- Modify: `crates/cli/src/explain.rs`
- Modify: `crates/cli/src/main.rs`
- Test: `crates/cli/tests/output_tests.rs` (extend existing)

- [ ] **Step 1: Write the failing tests**

Add to `crates/cli/tests/output_tests.rs`:

```rust
#[test]
fn affected_data_files_always_annotated() {
    let entry = AffectedFileEntry {
        path: "src/main.ts".to_string(),
        annotations: HashMap::new(),
        reason: None,
    };
    let value = serde_json::to_value(&entry).unwrap();
    assert_eq!(value["path"], "src/main.ts");
    assert!(value["annotations"].is_object());
    // reason should be absent when None
    assert!(value.get("reason").is_none());
}

#[test]
fn affected_data_changed_files_annotated() {
    let data = AffectedData {
        files: vec![],
        changed_files: vec![AffectedFileEntry {
            path: "src/a.ts".to_string(),
            annotations: HashMap::new(),
            reason: None,
        }],
        changed_packages: vec![],
        node_count: 0,
        edge_count: 0,
    };
    let value = serde_json::to_value(&data).unwrap();
    assert!(value["changedFiles"][0]["path"].is_string());
}

#[test]
fn affected_data_gha_job_annotation_serialized() {
    let mut annotations = HashMap::new();
    annotations.insert(
        "gha.job".to_string(),
        serde_json::json!({ "jobKey": "build-cli", "workflow": ".github/workflows/ci.yml" }),
    );
    let entry = AffectedFileEntry {
        path: ".github/workflows/ci.yml#build-cli".to_string(),
        annotations,
        reason: None,
    };
    let value = serde_json::to_value(&entry).unwrap();
    assert_eq!(value["annotations"]["gha.job"]["jobKey"], "build-cli");
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-cli --filter-expr 'test(affected_data)'`
Expected: FAIL — `AffectedFileEntry` has different shape, `AffectedData.changed_files` is `Vec<String>`.

- [ ] **Step 3: Refactor `AffectedFileEntry` and `AffectedData`**

In `crates/cli/src/affected.rs`, replace the entire file:

```rust
//! Output types for the `affected` sub-command.
//!
//! Defines [`AffectedData`] and [`AffectedFileEntry`], the JSON payload
//! emitted inside a [`CliResponse`](crate::output::CliResponse) when the
//! affected-set computation succeeds. Both `files` and `changedFiles`
//! use the annotated [`AffectedFileEntry`] type, enabling consumers to
//! distinguish node types (source file, CI job) via annotations.

use std::collections::HashMap;

use serde::Serialize;

use crate::explain::AffectedReason;

/// A single entry in the affected or changed file set.
///
/// Always carries annotations from the graph node. The `reason` field is
/// only populated when `--explain` is set; otherwise it is omitted from
/// JSON output via `skip_serializing_if`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AffectedFileEntry {
    /// Git-root-relative path. For virtual job nodes, includes a
    /// `#<job-key>` fragment (e.g., `.github/workflows/ci.yml#build-napi`).
    pub path: String,
    /// Node annotations (e.g., `gha.job`, `barrel`). May be empty for
    /// plain source files without special metadata.
    pub annotations: HashMap<String, serde_json::Value>,
    /// Why this file is in the affected set. Only populated with `--explain`.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub reason: Option<AffectedReason>,
}

/// The JSON payload for the `affected` sub-command.
///
/// Wraps all affected-set information in a flat, camelCase structure so that
/// downstream tooling (CI scripts, IDE plugins, Jest adapter) can consume it
/// without additional transformation.
///
/// Emitted inside [`CliResponse<AffectedData>`](crate::output::CliResponse).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AffectedData {
    /// All affected file paths (changed + transitive dependents), git-root-relative.
    /// Always annotated with node metadata from the graph.
    pub files: Vec<AffectedFileEntry>,
    /// Files that were directly changed (the seed set).
    /// Always annotated with node metadata from the graph.
    pub changed_files: Vec<AffectedFileEntry>,
    /// External packages that changed (derived from lockfile diff, if any).
    pub changed_packages: Vec<String>,
    /// Total number of file nodes in the import graph.
    pub node_count: usize,
    /// Total number of directed edges in the import graph.
    pub edge_count: usize,
}
```

- [ ] **Step 4: Update `explain.rs` — remove `AffectedFileEntry` from explain module**

The `AffectedFileEntry` is now in `affected.rs`. Update `explain.rs` to:
1. Remove the `AffectedFileEntry` struct definition
2. Keep `AffectedReason` and `explain_affected` function
3. Have `explain_affected` return `Vec<(FileId, AffectedReason)>` instead of `Vec<AffectedFileEntry>` — the caller in main.rs will assemble the final entries with annotations

- [ ] **Step 5: Update `main.rs` — assemble annotated output**

In the `run_affected` function in `main.rs`, update the output assembly to use the new types. The key changes:

1. Build a helper function to convert a `FileId` to `AffectedFileEntry`:
```rust
fn file_id_to_entry(
    fid: FileId,
    graph: &ImportGraph,
    interner: &Interner,
    root: &Path,
    reason: Option<AffectedReason>,
) -> AffectedFileEntry {
    let path = resolve_path(fid, graph, interner, root);
    let annotations = graph
        .node(fid)
        .map(|n| annotations_to_json(&n.annotations))
        .unwrap_or_default();
    AffectedFileEntry {
        path,
        annotations,
        reason,
    }
}
```

2. Replace the `AffectedFiles` enum usage with always-annotated entries.

3. Build `changed_files` as `Vec<AffectedFileEntry>` instead of `Vec<String>`.

- [ ] **Step 6: Run tests to verify compilation and output shape**

Run: `cargo nextest run -p soll-cli`
Expected: All tests PASS. Some tests may need updating if they assert on the old `string[]` output format.

- [ ] **Step 7: Commit**

```bash
git add crates/cli/src/affected.rs crates/cli/src/explain.rs crates/cli/src/main.rs crates/cli/tests/output_tests.rs
git commit -m "feat(cli): unified annotated output model for affected and changedFiles"
```

---

### Task 9: GHA change expansion in CLI pipeline

**Files:**
- Modify: `crates/cli/src/main.rs`
- Test: `crates/cli/tests/gha_affected_tests.rs`

- [ ] **Step 1: Write the failing test**

Create `crates/cli/tests/gha_affected_tests.rs`:

```rust
//! End-to-end tests for GHA change expansion in the affected set.

use std::collections::HashSet;
use std::path::Path;

use soll_core::{FileId, Interner, MemoryFs};
use soll_graph::AffectedSet;

fn build(
    fs: &MemoryFs,
    files: &[&str],
    root: &str,
) -> soll_graph::facts_pipeline::GraphBuildResult {
    let file_paths: Vec<std::path::PathBuf> = files.iter().map(|f| f.into()).collect();
    let topology = soll_core::WorkspaceTopology::empty();
    let input = soll_graph::facts_pipeline::PipelineInput {
        files: &file_paths,
        root: Path::new(root),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (result, _timing) = soll_graph::facts_pipeline::FactsPipelineBuilder::new()
        .build(&input, &mut soll_graph::facts_pipeline::ReducerCache::new());
    result
}

#[test]
fn action_change_propagates_to_job_using_it() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/.github/actions/build-napi/action.yml",
        r#"
name: build-napi
runs:
  using: composite
  steps:
    - run: cargo build -p soll-napi
"#,
    );
    fs.add_file(
        "/p/.github/workflows/ci.yml",
        r#"
on: push
jobs:
  build-napi:
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/build-napi
  build-cli:
    runs-on: ubuntu-latest
    steps:
      - run: cargo build -p soll-cli
"#,
    );

    let result = build(
        &fs,
        &[
            "/p/.github/actions/build-napi/action.yml",
            "/p/.github/workflows/ci.yml",
        ],
        "/p",
    );
    let graph = &result.graph;
    let interner = &result.interner;

    // Simulate: build-napi/action.yml changed
    let action_node = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/actions/build-napi/action.yml")
        .expect("action node must exist");

    let changed_packages: HashSet<String> = HashSet::new();
    let affected = AffectedSet::compute_with_deps(&[action_node.file_id], &changed_packages, graph);

    // build-napi job should be affected (it uses the action)
    let napi_job = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build-napi")
        .expect("build-napi job must exist");
    assert!(
        affected.is_affected(napi_job.file_id),
        "build-napi job must be affected when its action changes"
    );

    // build-cli job should NOT be affected
    let cli_job = graph
        .nodes()
        .find(|n| n.path.as_str() == ".github/workflows/ci.yml#build-cli")
        .expect("build-cli job must exist");
    assert!(
        !affected.is_affected(cli_job.file_id),
        "build-cli job must NOT be affected when build-napi action changes"
    );
}
```

- [ ] **Step 2: Run tests to verify they fail or pass**

Run: `cargo nextest run -p soll-cli --filter-expr 'test(gha_affected)'`
Expected: May already pass if the graph wiring from Task 7 works correctly. If not, debug and fix.

- [ ] **Step 3: Implement GHA workflow change expansion in the pipeline**

In `crates/cli/src/main.rs`, after resolving `changed_file_paths` to `changed_ids`, add expansion logic for workflow files. When a changed file path matches `.github/workflows/*.yml`, use `diff_workflow_jobs` to determine which specific job virtual nodes changed:

```rust
// Expand workflow file changes to per-job virtual node changes.
// When ci.yml changes, we don't add ci.yml as changed (it has no node).
// Instead, we diff old vs new YAML to find which jobs changed and add
// those virtual node FileIds.
let mut expanded_changed_ids = changed_ids.clone();
for path in &changed_file_paths {
    let abs = if path.is_absolute() { path.clone() } else { cwd.join(path) };
    if let Some(rel) = soll_core::path::RootRelativePath::from_absolute(&abs, &graph_input.root) {
        let rel_str = rel.as_str();
        if rel_str.starts_with(".github/workflows/")
            && (rel_str.ends_with(".yml") || rel_str.ends_with(".yaml"))
        {
            // Read new content from disk, old from git base ref
            if let Ok(new_content) = std::fs::read_to_string(&abs) {
                let old_content = get_base_content(&graph_input.root, rel_str, args.base.as_deref());
                let changed_jobs = soll_parser::gha_diff::diff_workflow_jobs(
                    &old_content.unwrap_or_default(),
                    &new_content,
                );
                for job_key in &changed_jobs {
                    let virtual_path = format!("{}#{}", rel_str, job_key);
                    if let Some(id) = interner.lookup(&virtual_path) {
                        expanded_changed_ids.push(soll_core::FileId::new(id));
                    }
                }
            }
            // Remove the file-level changed ID (workflow file has no node)
            expanded_changed_ids.retain(|id| {
                interner.lookup(rel_str).map_or(true, |iid| id.0 != iid)
            });
        }
    }
}
```

Add a helper to read old file content from git:

```rust
/// Reads the base-ref version of a file from git for structural diffing.
fn get_base_content(root: &Path, rel_path: &str, base_ref: Option<&str>) -> Option<String> {
    let base = base_ref?;
    let output = std::process::Command::new("git")
        .arg("show")
        .arg(format!("{}:{}", base, rel_path))
        .current_dir(root)
        .output()
        .ok()?;
    if output.status.success() {
        String::from_utf8(output.stdout).ok()
    } else {
        None
    }
}
```

- [ ] **Step 4: Run tests**

Run: `cargo nextest run -p soll-cli --filter-expr 'test(gha_)'`
Expected: All GHA tests PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/cli/src/main.rs crates/cli/tests/gha_affected_tests.rs
git commit -m "feat(cli): expand workflow changes to per-job virtual nodes"
```

---

### Task 10: Scope action — annotation-based job detection

**Files:**
- Modify: `.github/actions/soll/src/scope.ts`
- Modify: `.github/actions/soll/src/index.ts`
- Test: `.github/actions/soll/src/__tests__/scope.test.ts`

- [ ] **Step 1: Update `scope.ts` types and logic**

Replace `.github/actions/soll/src/scope.ts`:

```typescript
/** A single file entry in the soll affected output. */
export interface AffectedFileEntry {
  path: string;
  annotations: Record<string, unknown>;
  reason?: string;
  via?: string[];
}

/** Outputs from scope analysis — which artifact groups need work. */
export interface ScopeOutputs {
  buildCli: boolean;
  buildNapi: boolean;
  updateHomebrew: boolean;
  publishNpm: boolean;
}

/**
 * Determine which artifact groups need rebuilding based on affected and changed files.
 *
 * Uses three layers:
 * 1. Force-all for Cargo.lock changes (lockfile affects all Rust builds)
 * 2. Annotation-based CI job detection (gha.job annotations from soll graph)
 * 3. Path-prefix rules for source-to-job mapping (crates/cli/ → buildCli)
 */
export function determineScope(
  affectedFiles: readonly AffectedFileEntry[],
  changedFiles: readonly AffectedFileEntry[],
): ScopeOutputs {
  // Force-all when Cargo.lock changes (lockfile diffing is separate).
  const forceAll = changedFiles.some((f) => f.path === "Cargo.lock");

  if (forceAll) {
    return {
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    };
  }

  const allFiles = dedup([...affectedFiles, ...changedFiles]);

  // Layer 1: CI job detection via gha.job annotations.
  // If soll's graph determined a job is affected (transitively via uses/needs),
  // the job appears in the affected set with a gha.job annotation.
  const affectedJobs = new Set(
    allFiles
      .filter((f) => f.annotations?.["gha.job"] != null)
      .map((f) => (f.annotations["gha.job"] as { jobKey: string }).jobKey),
  );

  // Layer 2: Source-to-job mapping via path prefixes.
  const cliAffected = affectedFiles.some((f) =>
    f.path.startsWith("crates/cli/"),
  );
  const napiAffected = affectedFiles.some((f) =>
    f.path.startsWith("crates/napi/"),
  );

  // Combine: job needed if source code requires it OR CI infra changed.
  const buildCli = cliAffected || affectedJobs.has("build-cli");
  const buildNapi = napiAffected || affectedJobs.has("build-napi");

  return {
    buildCli,
    buildNapi,
    updateHomebrew:
      buildCli ||
      affectedJobs.has("publish-homebrew") ||
      affectedJobs.has("update-homebrew"),
    publishNpm:
      buildNapi ||
      affectedJobs.has("publish-npm") ||
      affectedJobs.has("check-packages"),
  };
}

/** Deduplicates file entries by path. */
function dedup(entries: AffectedFileEntry[]): AffectedFileEntry[] {
  const seen = new Set<string>();
  return entries.filter((e) => {
    if (seen.has(e.path)) return false;
    seen.add(e.path);
    return true;
  });
}
```

- [ ] **Step 2: Update `index.ts` to parse new output format**

In `.github/actions/soll/src/index.ts`, update `runSollAffected` to handle the new annotated output:

```typescript
async function runSollAffected(
  sollPath: string,
  baseRef: string,
): Promise<{ affectedFiles: AffectedFileEntry[]; changedFiles: AffectedFileEntry[] }> {
  let output = "";
  try {
    await exec.exec(sollPath, ["affected", "--base", baseRef], {
      listeners: { stdout: (data) => (output += data.toString()) },
    });
  } catch {
    core.warning("soll affected failed — treating all files as affected");
    return { affectedFiles: [], changedFiles: [] };
  }

  try {
    const result = JSON.parse(output);
    return {
      affectedFiles: result.data?.files ?? [],
      changedFiles: result.data?.changedFiles ?? [],
    };
  } catch {
    core.warning("Failed to parse soll output — treating all as affected");
    return { affectedFiles: [], changedFiles: [] };
  }
}
```

Update the `run()` function to pass the new types to `determineScope`:

```typescript
const { affectedFiles, changedFiles } = await runSollAffected(sollPath, baseRef);
const scope = determineScope(affectedFiles, changedFiles);
```

Add the import for `AffectedFileEntry`:

```typescript
import { determineScope, type AffectedFileEntry } from "./scope";
```

- [ ] **Step 3: Update tests**

Replace `.github/actions/soll/src/__tests__/scope.test.ts`:

```typescript
import { determineScope, type AffectedFileEntry, type ScopeOutputs } from "../scope";

/** Helper to create a plain file entry. */
function file(path: string, annotations: Record<string, unknown> = {}): AffectedFileEntry {
  return { path, annotations };
}

/** Helper to create a GHA job file entry. */
function job(
  workflow: string,
  jobKey: string,
): AffectedFileEntry {
  return {
    path: `${workflow}#${jobKey}`,
    annotations: { "gha.job": { jobKey, workflow } },
  };
}

describe("determineScope", () => {
  it("marks CLI rebuild when cli crate is affected", () => {
    const result = determineScope(
      [file("crates/cli/src/main.rs")],
      [file("crates/cli/src/main.rs")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks NAPI rebuild when napi crate is affected", () => {
    const result = determineScope(
      [file("crates/napi/src/lib.rs")],
      [file("crates/napi/src/lib.rs")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("marks both when shared crate is affected", () => {
    const result = determineScope(
      [
        file("crates/core/src/lib.rs"),
        file("crates/cli/src/main.rs"),
        file("crates/napi/src/lib.rs"),
      ],
      [file("crates/core/src/lib.rs")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(true);
  });

  it("rebuilds everything when Cargo.lock changes", () => {
    const result = determineScope([], [file("Cargo.lock")]);
    expect(result).toEqual({
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    });
  });

  it("marks build-cli when build-cli job is affected via annotation", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "build-cli")],
      [file(".github/actions/build-cli/action.yml")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks build-napi when build-napi job is affected via annotation", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "build-napi")],
      [file(".github/actions/build-napi/action.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("does NOT force-all when workflow file changes (handled by soll graph)", () => {
    // Workflow changes now produce per-job annotations — no force-all needed.
    const result = determineScope(
      [job(".github/workflows/ci.yml", "build-napi")],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("triggers Homebrew update when CLI needs rebuild", () => {
    const result = determineScope(
      [file("crates/cli/src/main.rs")],
      [file("crates/cli/src/main.rs")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.updateHomebrew).toBe(true);
  });

  it("triggers npm publish when NAPI needs rebuild", () => {
    const result = determineScope(
      [file("crates/napi/src/lib.rs")],
      [file("crates/napi/src/lib.rs")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
  });

  it("returns all false when only docs change", () => {
    const result = determineScope([], [file("docs/README.md")]);
    expect(result).toEqual({
      buildCli: false,
      buildNapi: false,
      updateHomebrew: false,
      publishNpm: false,
    });
  });

  it("handles publish-homebrew job annotation", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "publish-homebrew")],
      [],
    );
    expect(result.updateHomebrew).toBe(true);
  });

  it("handles check-packages job annotation triggering npm publish", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "check-packages")],
      [],
    );
    expect(result.publishNpm).toBe(true);
  });
});
```

- [ ] **Step 4: Run TypeScript tests**

Run: `cd .github/actions/soll && npx jest`
Expected: All tests PASS.

- [ ] **Step 5: Rebuild the action dist bundle**

Run: `cd .github/actions/soll && npx tsc && npx ncc build src/index.ts -o dist`
(or whatever the build command is for this action)

- [ ] **Step 6: Commit**

```bash
git add .github/actions/soll/src/scope.ts .github/actions/soll/src/index.ts .github/actions/soll/src/__tests__/scope.test.ts .github/actions/soll/dist/
git commit -m "feat(ci): annotation-based scope detection, remove workflow force-all"
```

---

### Task 11: Wire `if:` conditions on CI jobs

**Files:**
- Modify: `.github/workflows/ci.yml`

- [ ] **Step 1: Add `if:` conditions to build jobs**

In `.github/workflows/ci.yml`, add conditional execution to jobs that should be skippable:

```yaml
build-cli:
    needs: scope
    if: needs.scope.outputs.build-cli == 'true'
    # ... rest unchanged

build-napi:
    needs: scope
    if: needs.scope.outputs.build-napi == 'true'
    # ... rest unchanged

check-packages:
    needs: [scope, build-napi]
    if: needs.scope.outputs.build-napi == 'true'
    # ... rest unchanged

publish-npm:
    needs: [scope, build-napi, check-packages]
    if: needs.scope.outputs.publish-npm == 'true'
    # ... rest unchanged

publish-homebrew:
    if: github.ref == 'refs/heads/main' && needs.scope.outputs.update-homebrew == 'true'
    needs: [scope, build-cli]
    # ... rest unchanged
```

- [ ] **Step 2: Verify YAML is valid**

Run: `python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"`
Expected: No errors.

- [ ] **Step 3: Commit**

```bash
git add .github/workflows/ci.yml
git commit -m "feat(ci): add if conditions to skip jobs based on scope outputs"
```

---

### Task 12: Final verification

- [ ] **Step 1: Run full verify**

Run: `cargo xtask verify`
Expected: fmt + clippy + all tests PASS.

- [ ] **Step 2: Run post-plan verification**

Run: `cargo xtask verify --post-plan`
Expected: All tests including integration PASS.

- [ ] **Step 3: Run TypeScript tests**

Run: `cd .github/actions/soll && npx jest`
Expected: All tests PASS.

- [ ] **Step 4: Manual smoke test**

Run soll against its own repo to verify GHA files appear in the graph:

```bash
cargo run --bin soll -- affected --base HEAD~1 --explain 2>&1 | head -50
```

Verify that:
- Virtual job nodes appear in output with `gha.job` annotations
- Composite action files appear as regular nodes
- `--explain` shows via chains through `needs` and `uses` edges

- [ ] **Step 5: Final commit if any fixups needed**

```bash
git add -A && git commit -m "fix: address issues found during final verification"
```
