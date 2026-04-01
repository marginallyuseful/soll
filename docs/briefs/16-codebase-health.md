# Feature Brief 16 — Codebase Health: Performance, Correctness, and Refactoring

## Problem

A comprehensive review of the codebase has identified several critical issues that impact the correctness, performance, and maintainability of the system:

1.  **Correctness (Path Normalization)**: Both `resolver` and `vfs` implement a `normalize` function that silently drops leading `..` components. This breaks relative imports that traverse above the starting directory (e.g., `../foo` becomes `foo`).
2.  **Performance (Virtual Filesystem)**: `MemoryFs::read_dir` is currently $O(N)$, where $N$ is the total number of files in the VFS. This causes significant overhead in large test suites.
3.  **Performance (Parser)**: The TypeScript parser uses manual tree traversal instead of the `tree-sitter` Query API and performs excessive allocations (e.g., `collect()` in hot paths) and string cloning.
4.  **Architecture (Duplication)**: Path normalization and manipulation logic are duplicated across multiple crates.
5.  **Architecture (Maintainability)**: `crates/parser/src/typescript.rs` is a 1,000+ line "god module" that is difficult to maintain and test in isolation.
6.  **Correctness (Panic Risk)**: The parser uses hard `.expect()` calls for grammar loading, which could lead to unrecoverable crashes in production environments.

---

## Desired Outcome

- **Correct Pathing**: A unified, tested path normalization utility that correctly handles leading `..` components.
- **Efficient I/O**: `MemoryFs::read_dir` optimized to $O(C)$ where $C$ is the number of children in the directory.
- **High-Performance Parsing**: TypeScript extraction logic migrated to `tree-sitter` Queries, reducing allocations and improving speed.
- **Clean Architecture**: Decoupled parser modules and a centralized path utility crate/module.
- **Robust Error Handling**: Elimination of parser panics and an extensible error hierarchy.

---

## Architecture

### 1. Centralized Path Utilities (`crates/core/src/path.rs`)

Move all path normalization logic to `core`. Implement a robust `normalize` that preserves leading parent components:

```rust
pub fn normalize(path: &Path) -> PathBuf {
    let mut components = Vec::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                if let Some(Component::Normal(_)) = components.last() {
                    components.pop();
                } else {
                    components.push(Component::ParentDir);
                }
            }
            Component::CurDir => {}
            c => components.push(c),
        }
    }
    components.iter().collect()
}
```

### 2. Hierarchical `MemoryFs` (`crates/core/src/vfs.rs`)

Update `MemoryFs` to store a tree or a map of directory children:

```rust
pub struct MemoryFs {
    files: HashMap<PathBuf, String>,
    dirs: HashMap<PathBuf, HashSet<PathBuf>>, // Map dir -> direct children
}
```

### 3. Query-Based Parser (`crates/parser/src/typescript.rs`)

Decompose the parser into specialized modules (`imports.rs`, `exports.rs`, `test_cases.rs`) and use compiled tree-sitter queries:

```rust
// crates/parser/src/queries.rs
pub const IMPORT_QUERY: &str = "(import_statement ...) @import";
pub const EXPORT_QUERY: &str = "(export_statement ...) @export";
```

---

## File Manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/core/src/path.rs` | update | Add robust `normalize` function. |
| `crates/core/src/vfs.rs` | update | Optimize `MemoryFs` for $O(C)$ directory listing. |
| `crates/parser/src/lib.rs` | update | Export new parser sub-modules. |
| `crates/parser/src/typescript.rs` | refactor | Split into sub-modules and migrate to Query API. |
| `crates/parser/src/imports.rs` | create | Extracted import extraction logic. |
| `crates/parser/src/exports.rs` | create | Extracted export extraction logic. |
| `crates/resolver/src/typescript.rs` | update | Use centralized `core::path::normalize`. |

---

## Task Breakdown

### HEALTH-001 — Unified Path Normalization
- Implement `normalize` in `crates/core/src/path.rs` with full support for leading `..`.
- Add unit tests covering: `a/b/../c`, `../../a`, `./a/../b`, and root paths.
- Replace duplicated logic in `vfs.rs` and `resolver/src/typescript.rs`.

### HEALTH-002 — Optimized `MemoryFs`
- Refactor `MemoryFs` to maintain a child index for directories.
- Ensure `add_file` and `add_dir` correctly update the child index.
- Verify `read_dir` performance with a benchmark or large-scale unit test.

### HEALTH-003 — Parser Decomposition & Queries
- Split `typescript.rs` into `imports.rs`, `exports.rs`, and `test_cases.rs`.
- Replace manual `Node` walking with `tree_sitter::Query`.
- Replace `.expect("failed to load grammar")` with a `Diagnostic` error.

---

## Verification

```bash
# 1. Path Correctness
cargo test -p filescope-core path::tests

# 2. VFS Performance
cargo test -p filescope-core vfs::tests

# 3. Parser Regression
cargo test -p filescope-parser
```
