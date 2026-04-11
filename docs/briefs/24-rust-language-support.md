# Brief: Rust Language Support

## Problem Statement

FileScope supports TypeScript/JavaScript, Kotlin, and PHP but cannot analyze Rust projects. Rust is a first-class target mentioned in both the concept doc and tech strategy. Without Rust support, FileScope cannot be dogfooded on its own Cargo workspace, and Rust teams cannot scope their workflows to affected files.

## Goal

Broad Rust ecosystem support — arbitrary Cargo workspaces, all editions, single-crate and multi-crate projects. FileScope's own workspace is the first validation target.

## Scope

### In scope

- `use` declarations (all prefixes: `crate::`, `super::`, `self::`, bare crate names)
- `mod` declarations (file-based `mod foo;`)
- `pub use` re-exports (named and wildcard)
- `extern crate` declarations
- `#[path = "..."]` attribute overrides on `mod` items
- `#[cfg(...)]` conditions as metadata on edges/nodes
- Visibility modifiers (`pub`, `pub(crate)`, `pub(super)`, `pub(in path)`) as metadata on exports
- `#[macro_use]` implicit dependencies
- Dependency renaming (`package = "..."` in Cargo.toml)
- Non-standard source paths (`[lib] path = "..."`)
- Inline `#[cfg(test)]` module detection
- Test file detection (`tests/`, `benches/` directories)
- `include!()` detection with informational diagnostics
- Cargo workspace discovery (virtual and regular, single-crate normalization)
- Separate prod vs dev dependency scopes with annotations
- Cross-crate path dependency resolution within workspaces

### Out of scope

- `build.rs`-generated modules (not statically resolvable)
- Proc macro re-exports (not statically resolvable)
- NAPI bindings (deferred until test selection story is established)
- `build.rs` files excluded from graph entirely

## Design

### Approach: Annotated specifiers with typed resolution hints

The parser flattens Rust import constructs into the existing `ImportRecord`/`ExportRecord` model. Each import carries annotation metadata (`rust.kind`) that tells the resolver which resolution strategy to use. This avoids encoding resolution hints in string conventions and keeps the specifier strings clean.

This is preferred over a flat string-prefix model (fragile string parsing in the resolver) and over a two-pass module index (unnecessary complexity given Rust's predictable file-to-module mapping).

### 1. Specifier Model

Rust imports map to the existing `ImportRecord`/`ExportRecord` types:

**Import mapping:**

| Rust construct | Specifier string | `rust.kind` annotation |
|---|---|---|
| `use crate::foo::Bar` | `foo::Bar` | `CrateRelative` |
| `use super::util` | `util` | `SuperRelative` |
| `use self::helper` | `helper` | `SelfRelative` |
| `use serde::Serialize` | `serde::Serialize` | `ExternCrate` |
| `mod bar;` | `bar` | `ModDeclaration` |
| `extern crate log;` | `log` | `ExternCrateDecl` |

Each `ImportRecord` gets:
- `specifier`: path segments after the prefix keyword, interned
- `names`: flattened leaf items from use trees
- `is_type_only`: always `false` (Rust has no type-only imports)
- `is_side_effect`: `true` for `mod` declarations
- Annotation `rust.kind`: resolution strategy hint
- Annotation `rust.cfg`: `#[cfg(...)]` condition string, if present
- Annotation `rust.visibility`: visibility modifier for `pub use`/`pub mod`

**Export mapping:**

| Rust construct | ExportKind |
|---|---|
| `pub use foo::Bar` | `ReExportNamed { source }` |
| `pub use foo::*` | `ReExportWildcard { source }` |
| `pub mod bar;` | `Named` |

**Use tree flattening:** Nested use trees are flattened to individual import records. `use std::collections::{HashMap, hash_map::{self, Entry as E}}` produces three records:
1. `std::collections::HashMap` (kind: `ExternCrate`)
2. `std::collections::hash_map` (kind: `ExternCrate`, from `self`)
3. `std::collections::hash_map::Entry` (kind: `ExternCrate`, alias: `E`)

### 2. Parser — `RustParser`

**Location:** `crates/parser/src/rust.rs`

Implements `LanguageParser` using `tree-sitter-rust` grammar.

**Extractions:**

1. **`use_declaration`** — recursively walk `use_tree` to flatten nested groups. Each leaf becomes an `ImportRecord`. The prefix (`crate`, `super`, `self`, bare ident) determines `rust.kind`.

2. **`mod_item` without body** — `mod foo;` becomes an `ImportRecord` with kind `ModDeclaration`.

3. **`mod_item` with body** — inline module. Not an import. Annotated in `rust.inline_mods` for fact collectors.

4. **`extern_crate_declaration`** — becomes `ImportRecord` with kind `ExternCrateDecl`. Handles `as` aliases.

5. **`attribute_item` with `#[path = "..."]`** — path override stored as `rust.path_override` annotation on the corresponding mod's `ImportRecord`.

6. **`macro_invocation` matching `include!("...")`** — emit informational diagnostic.

7. **Visibility modifiers** — for `pub use` and `pub mod`, extract and store as `rust.visibility`.

8. **`#[cfg(...)]`** — when on a `use_declaration` or `mod_item`, store condition as `rust.cfg`.

**Dependencies:** `tree-sitter`, `tree-sitter-rust` (new).

### 3. Resolver — `RustResolver`

**Location:** `crates/resolver/src/rust.rs`

Implements `Resolve` trait.

**Struct fields:**
- `crate_root: PathBuf` — absolute path to crate entry file (e.g., `src/lib.rs`)
- `crate_src_dir: PathBuf` — absolute path to crate source directory
- `workspace_crates: HashMap<String, PathBuf>` — crate name → crate root directory
- `dep_scope: DepScope` — `Prod` or `Dev`, controls resolvable crate names

**Resolution by `rust.kind`:**

| Kind | Strategy |
|---|---|
| `ModDeclaration` | From declaring file's directory, probe `{name}.rs` then `{name}/mod.rs`. Use `rust.path_override` if present. |
| `CrateRelative` | From `crate_src_dir`, walk segments as directories, probe final segment as file. |
| `SuperRelative` | From declaring file's parent's parent directory, then walk remaining segments. |
| `SelfRelative` | From declaring file's parent directory, then walk remaining segments. |
| `ExternCrate` | Look up first segment in `workspace_crates`. Found → `Source` to dependency entry point. Not found → `External`. |
| `ExternCrateDecl` | Same as `ExternCrate`. |

**File probing:** Always check `{segment}.rs` first, then `{segment}/mod.rs`. Both are checked regardless of Rust edition. If both exist, resolve to `{segment}.rs` and emit `RustAmbiguousMod` diagnostic.

**Two-tier design:** Intra-crate resolution (`ModDeclaration`, `CrateRelative`, `SuperRelative`, `SelfRelative`) works without Cargo.toml. Cross-crate resolution (`ExternCrate`, `ExternCrateDecl`) requires workspace topology.

### 4. Workspace Discovery — `CargoWorkspaceDiscovery`

**Location:** `crates/discovery/src/cargo.rs`

Implements `WorkspaceDiscovery` trait. Uses the `cargo_toml` crate for parsing.

**Algorithm:**
1. Look for `Cargo.toml` at root. Absent → empty `WorkspaceTopology` (graceful).
2. If `[workspace]` present → expand `members` globs, parse each member's `Cargo.toml`.
3. If no `[workspace]` but `[package]` present → normalize to single-member workspace.
4. For each member, build `WorkspacePackage` with name, path, entry point (conventional: `src/lib.rs` or `src/main.rs`).

**Dependency mapping (built alongside topology):**
- Read `[dependencies]` and `[dev-dependencies]`, filter to `path = "..."` entries.
- Build per-crate maps: `prod_deps` and `dev_deps` (code-level name → resolved crate directory).
- Feeds the resolver's `workspace_crates` and `dep_scope`.

**Glob expansion:** `members = ["crates/*"]` → list matching directories, each must contain `Cargo.toml`.

**Optional features implemented as part of the topology build:**
- **Dependency renaming:** `package = "actual_name"` entries produce a rename mapping.
- **Non-standard source paths:** `[lib] path = "src/core.rs"` overrides conventional entry point on `WorkspacePackage`.

### 5. Graph Reducer — `RustReducer`

**Location:** `crates/graph/src/reducer/builtins/rust.rs`

Implements `SpecifierReducer`.

**Algorithm:**
1. Check `from_file` extension is `.rs` → `Skip` if not.
2. Read `rust.kind` annotation.
3. Look up owning crate from cached crate map (built from topology via `OnceLock`).
4. Construct `RustResolver` with crate root, source dir, workspace crates, dep scope.
5. Call `resolver.resolve()`.
6. Convert: `Source` → normalize to root-relative → `Resolved { file_id }`. `External` → `External { package_name }`. `Err` → `Unresolved` (dangling sentinel edge).

**Crate map:** `OnceLock<HashMap<PathBuf, CrateInfo>>` maps file paths to their owning crate's metadata. Built once from `ctx.topology`.

**Cfg propagation:** `rust.cfg` annotation from import records preserved on graph edges.

**Entry point modeling:** Library is the primary crate root. Binaries (`src/main.rs`, `src/bin/*.rs`) get implicit edges to the library crate, matching Cargo's semantics for lib+bin packages.

### 6. Fact Collectors

**Location:** `crates/facts/src/custom/`

All implement `FactCollector` with `languages() → &[Language::Rust]` and `ast_requirement() → AstRequirement::TreeSitter`.

**`RustCfgCollector`** — Annotates imports inside `#[cfg(test)]` blocks with inherited cfg conditions. The parser handles direct `#[cfg]` on individual items; this collector handles block-level inheritance.

**`RustTestDetector`** — Detects `#[cfg(test)] mod tests { ... }` and `#[test]` functions. Annotates files with `rust.has_test_module` and `rust.test_fn_count`. Files in `tests/`/`benches/` classified by path during discovery.

**`RustMacroUseCollector`** — Extracts `#[macro_use] mod foo;` and `#[macro_use] extern crate bar;`. Emits `ImportAction::Add` to inject synthetic import edges with `rust.kind = MacroUse`.

**`RustVisibilityCollector`** — Extracts visibility modifiers on `pub use` re-exports and `pub mod` declarations for edge cases where visibility interacts with nested modules. The parser handles straightforward cases.

### 7. Diagnostics

| Code | Severity | Trigger |
|---|---|---|
| `RustUnresolvedMod` | Warning | `mod foo;` with no `foo.rs` or `foo/mod.rs` |
| `RustUnresolvedUse` | Warning | `use crate::...` path doesn't resolve |
| `RustUnresolvedExternCrate` | Warning | `extern crate foo` not in deps and not external |
| `RustAmbiguousMod` | Warning | Both `foo.rs` and `foo/mod.rs` exist — resolve to `foo.rs` |
| `RustIncludeDetected` | Info | `include!("...")` found |
| `RustBuildScriptExcluded` | Info | `build.rs` encountered and excluded |
| `RustCfgGated` | Info | Import behind `#[cfg(...)]` included unconditionally |

All diagnostics carry file path, span, and help text. Non-fatal, collected in `DiagnosticBag`.

### 8. Integration Points

| Location | Change |
|---|---|
| `crates/core/src/category.rs` | Add `is_rust()` predicate |
| `crates/facts/src/extract.rs` | Add Rust branch in `extract_file_fact()`, update language filter |
| `crates/facts/src/custom/registry.rs` | Register Rust collectors in `with_defaults()` |
| `crates/graph/src/reducer/builtins/mod.rs` | Add `pub mod rust;` |
| `crates/graph/src/compose.rs` | Add `RustReducer` to pipeline |
| `crates/discovery/` | Add `cargo.rs` module, register in composite discoverer |
| `crates/parser/src/lib.rs` | Add `pub mod rust;`, export `RustParser` |
| `crates/resolver/src/lib.rs` | Add `pub mod rust;`, export `RustResolver` |
| `crates/parser/Cargo.toml` | Add `tree-sitter-rust` dependency |
| `crates/discovery/Cargo.toml` | Add `cargo_toml` dependency |
| Graph pipeline | Verify `SpecifierResolution::Unresolved` creates dangling sentinel edges |

### 9. File Discovery

All `.rs` files are included via git-based filesystem discovery. No mod-tree walking. Orphaned `.rs` files (not reachable via any `mod` declaration) appear as nodes with no inbound edges. `build.rs` files are excluded from the graph.

## Dogfooding Validation

First validation target: FileScope's own Cargo workspace.

**Exercises:** virtual workspace, `members = ["crates/*"]` glob, cross-crate path deps, nested module trees, `pub use` re-exports, `#[cfg(test)]` modules, integration test files.

**Success criteria:**
1. All `.rs` files appear as graph nodes
2. `mod` declarations create edges to correct files
3. `use crate::` imports resolve within the same crate
4. Cross-crate imports resolve to dependency entry points
5. External crate imports classified as `External`
6. No false edges
7. Zero or near-zero unresolved diagnostics
