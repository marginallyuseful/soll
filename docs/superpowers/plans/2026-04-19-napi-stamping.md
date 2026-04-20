# napi Generated-File Stamping Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Expose `@soll-generated` header stamping via napi bindings and integrate with the Bun build pipeline for GitHub Actions, with CI freshness validation.

**Architecture:** Three new methods on the existing `Soll` napi class (`getGeneratedHeader`, `computeGeneratedHash`, `stampGeneratedContent`) backed by `SollInner` methods for testability. The Bun build script builds actions in-memory, computes graph-compatible hashes via napi, stamps content, and writes once. CI validates freshness via `soll check generated --strict` in the scope job.

**Tech Stack:** Rust (napi-rs, soll-plugin, soll-lockfile), TypeScript, Bun

---

### Task 1: Add `JsParsedHeader` conversion type

**Files:**
- Modify: `crates/napi/src/conversions.rs`

- [ ] **Step 1: Add `JsParsedHeader` struct**

Add after the `JsAffectedResult` struct (around line 125):

```rust
/// A parsed `@soll-generated` header block, as returned to JavaScript.
///
/// Contains the source entrypoints and input hash extracted from the header
/// comment at the top of a generated dist file. Used by `getGeneratedHeader`
/// to expose header state to JS callers.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsParsedHeader {
    /// Root-relative source paths from `@soll-source` lines.
    pub sources: Vec<String>,
    /// Hex hash from the `@soll-hash` line, or `None` if absent.
    pub hash: Option<String>,
}
```

- [ ] **Step 2: Verify it compiles**

Run: `cargo xtask verify --filter napi`
Expected: PASS (no test changes, just a new struct)

- [ ] **Step 3: Commit**

```bash
git add crates/napi/src/conversions.rs
git commit -m "feat(napi): add JsParsedHeader conversion type"
```

---

### Task 2: Add `soll-plugin` and `soll-lockfile` dependencies to napi crate

**Files:**
- Modify: `crates/napi/Cargo.toml`

- [ ] **Step 1: Add dependencies**

Add to the `[dependencies]` section of `crates/napi/Cargo.toml`, after the existing `soll-store` line:

```toml
soll-plugin = { path = "../plugin" }
soll-lockfile = { path = "../lockfile" }
```

- [ ] **Step 2: Verify it compiles**

Run: `cargo xtask verify --filter napi`
Expected: PASS (new deps, no code changes yet)

- [ ] **Step 3: Commit**

```bash
git add crates/napi/Cargo.toml
git commit -m "feat(napi): add soll-plugin and soll-lockfile dependencies"
```

---

### Task 3: Implement `stamp_generated_content` on `SollInner`

This is the simplest method — pure string manipulation, no graph access. Implement and test first.

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Create: `crates/napi/tests/stamp_content_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/napi/tests/stamp_content_tests.rs`:

```rust
use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

/// Helper: build a minimal SollInner with no files.
fn build_empty() -> SollInner {
    let fs = MemoryFs::new();
    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec![],
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, &fs);
    inner
}

#[test]
fn stamp_content_prepends_header_to_clean_js() {
    let inner = build_empty();
    let content = "const x = 1;\n";
    let result = inner
        .stamp_generated_content(content, &["src/index.ts"], "a1b2c3d4e5f6a7b8", "js")
        .unwrap();

    assert!(result.starts_with("// @soll-generated\n"));
    assert!(result.contains("// @soll-source src/index.ts\n"));
    assert!(result.contains("// @soll-hash a1b2c3d4e5f6a7b8\n"));
    assert!(result.contains("// @end-soll-generated\n"));
    assert!(result.ends_with("const x = 1;\n"));
}

#[test]
fn stamp_content_replaces_existing_header() {
    let inner = build_empty();
    let content =
        "// @soll-generated\n// @soll-source old.ts\n// @soll-hash 0000000000000000\n// @end-soll-generated\nconst x = 1;";
    let result = inner
        .stamp_generated_content(content, &["new.ts"], "aaaaaaaaaaaaaaaa", "js")
        .unwrap();

    assert!(result.contains("// @soll-source new.ts\n"));
    assert!(result.contains("// @soll-hash aaaaaaaaaaaaaaaa\n"));
    assert!(!result.contains("old.ts"));
    assert!(result.ends_with("const x = 1;"));
}

#[test]
fn stamp_content_sorts_sources() {
    let inner = build_empty();
    let content = "const x = 1;\n";
    let result = inner
        .stamp_generated_content(content, &["z.ts", "a.ts"], "0000000000000000", "js")
        .unwrap();

    let a_pos = result.find("@soll-source a.ts").unwrap();
    let z_pos = result.find("@soll-source z.ts").unwrap();
    assert!(a_pos < z_pos);
}

#[test]
fn stamp_content_rejects_unknown_extension() {
    let inner = build_empty();
    let result = inner.stamp_generated_content("content", &["src.ts"], "hash", "xyz");
    assert!(result.is_err());
}

#[test]
fn stamp_content_works_with_python_syntax() {
    let inner = build_empty();
    let content = "x = 1\n";
    let result = inner
        .stamp_generated_content(content, &["main.py"], "a1b2c3d4e5f6a7b8", "py")
        .unwrap();

    assert!(result.starts_with("# @soll-generated\n"));
    assert!(result.contains("# @soll-hash a1b2c3d4e5f6a7b8\n"));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo xtask verify --filter stamp_content`
Expected: FAIL — `stamp_generated_content` method does not exist on `SollInner`

- [ ] **Step 3: Implement `stamp_generated_content`**

In `crates/napi/src/graph_api.rs`, add to the top of the file after the existing `use` statements:

```rust
use soll_plugin::builtins::generated::comment_syntax::CommentSyntax;
use soll_plugin::builtins::generated::header::replace_or_prepend_header;
```

Add this method to the `impl SollInner` block (after `get_test_files`):

```rust
    /// Stamps content with a `@soll-generated` header.
    ///
    /// Pure string manipulation — detects comment syntax from the file
    /// extension, then prepends or replaces the header block. No disk I/O
    /// or graph access.
    ///
    /// `sources` are root-relative paths for `@soll-source` lines.
    /// `hash` is the 16-char hex string for `@soll-hash`.
    /// `extension` is the bare file extension (e.g. `"js"`, `"py"`).
    ///
    /// Returns `Err` if the extension is not recognised by [`CommentSyntax`].
    pub fn stamp_generated_content(
        &self,
        content: &str,
        sources: &[&str],
        hash: &str,
        extension: &str,
    ) -> Result<String, String> {
        let syntax = CommentSyntax::for_extension(extension)
            .ok_or_else(|| format!("unsupported file extension: {extension}"))?;
        Ok(replace_or_prepend_header(content, sources, hash, &syntax))
    }
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo xtask verify --filter stamp_content`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/graph_api.rs crates/napi/tests/stamp_content_tests.rs
git commit -m "feat(napi): implement stamp_generated_content on SollInner"
```

---

### Task 4: Implement `get_generated_header` on `SollInner`

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Create: `crates/napi/tests/generated_header_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/napi/tests/generated_header_tests.rs`:

```rust
use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
use std::fs;
use std::path::Path;

/// Helper: build a SollInner rooted at a temp directory.
fn build_with_root(root: &Path) -> SollInner {
    let fs = MemoryFs::new();
    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        files: vec![],
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, &fs);
    inner
}

#[test]
fn get_generated_header_parses_complete_header() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("index.js");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(
        &dist,
        "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\nconst x = 1;",
    )
    .unwrap();

    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("dist/index.js");

    assert!(header.is_some());
    let h = header.unwrap();
    assert_eq!(h.sources, vec!["src/index.ts"]);
    assert_eq!(h.hash.as_deref(), Some("a1b2c3d4e5f6a7b8"));
}

#[test]
fn get_generated_header_returns_none_for_no_header() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("index.js");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(&dist, "const x = 1;\n").unwrap();

    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("dist/index.js");

    assert!(header.is_none());
}

#[test]
fn get_generated_header_returns_none_for_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("nonexistent/index.js");

    assert!(header.is_none());
}

#[test]
fn get_generated_header_returns_none_for_unknown_extension() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("output.xyz");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(
        &dist,
        "// @soll-generated\n// @soll-source src/a.ts\n// @soll-hash abcd\n// @end-soll-generated\n",
    )
    .unwrap();

    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("dist/output.xyz");

    assert!(header.is_none());
}

#[test]
fn get_generated_header_extracts_multiple_sources() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("bundle.js");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(
        &dist,
        "// @soll-generated\n// @soll-source src/a.ts\n// @soll-source src/b.ts\n// @soll-hash 1234567890abcdef\n// @end-soll-generated\n",
    )
    .unwrap();

    let inner = build_with_root(dir.path());
    let h = inner.get_generated_header("dist/bundle.js").unwrap();
    assert_eq!(h.sources, vec!["src/a.ts", "src/b.ts"]);
}
```

- [ ] **Step 2: Add `tempfile` dev-dependency**

In `crates/napi/Cargo.toml`, add under `[dev-dependencies]`:

```toml
tempfile = "3"
```

- [ ] **Step 3: Run tests to verify they fail**

Run: `cargo xtask verify --filter get_generated_header`
Expected: FAIL — `get_generated_header` method does not exist

- [ ] **Step 4: Implement `get_generated_header`**

Add this import at the top of `crates/napi/src/graph_api.rs` (alongside the existing `use soll_plugin::...` imports from Task 3):

```rust
use soll_plugin::builtins::generated::header::parse_header;
```

Add a return type struct in `crates/napi/src/graph_api.rs`, inside the `impl SollInner` block is not right — add it as a standalone struct before the `impl SollInner` block:

```rust
/// Parsed header data returned by [`SollInner::get_generated_header`].
///
/// Contains the same information as [`JsParsedHeader`] but without napi
/// decoration, so it can be used in unit tests without the napi runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedHeaderData {
    /// Root-relative source paths from `@soll-source` lines.
    pub sources: Vec<String>,
    /// Hex hash from the `@soll-hash` line, or `None` if absent.
    pub hash: Option<String>,
}
```

Add this method to the `impl SollInner` block:

```rust
    /// Parses the `@soll-generated` header from a dist file on disk.
    ///
    /// `dist_path` is root-relative (e.g. `"dist/index.js"`). The file is
    /// read from disk at `self.root / dist_path`. Comment syntax is detected
    /// from the file extension. Returns `None` when:
    /// - the file does not exist
    /// - the extension is not recognised
    /// - the file has no complete `@soll-generated` header
    pub fn get_generated_header(&self, dist_path: &str) -> Option<ParsedHeaderData> {
        let abs_path = self.root.join(dist_path);
        let syntax = CommentSyntax::for_path(&abs_path)?;
        let content = std::fs::read_to_string(&abs_path).ok()?;
        let parsed = parse_header(&content, &syntax)?;
        Some(ParsedHeaderData {
            sources: parsed.sources,
            hash: parsed.hash,
        })
    }
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo xtask verify --filter get_generated_header`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/napi/src/graph_api.rs crates/napi/tests/generated_header_tests.rs crates/napi/Cargo.toml
git commit -m "feat(napi): implement get_generated_header on SollInner"
```

---

### Task 5: Implement `compute_generated_hash` on `SollInner`

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Create: `crates/napi/tests/generated_hash_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/napi/tests/generated_hash_tests.rs`:

```rust
use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

/// Helper: build a SollInner with source files.
fn build_with_files(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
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
fn compute_hash_returns_16_char_hex() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export const x = 1;");
    fs.add_file("project/dist/index.js", "const x = 1;");

    let inner = build_with_files(
        &fs,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let hash = inner.compute_generated_hash("dist/index.js", &["src/index.ts".to_string()]);

    assert!(hash.is_some());
    let h = hash.unwrap();
    assert_eq!(h.len(), 16);
    assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn compute_hash_is_deterministic() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export const x = 1;");
    fs.add_file("project/dist/index.js", "const x = 1;");

    let inner = build_with_files(
        &fs,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let h1 = inner
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();
    let h2 = inner
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    assert_eq!(h1, h2);
}

#[test]
fn compute_hash_changes_when_source_content_differs() {
    let mut fs1 = MemoryFs::new();
    fs1.add_file("project/src/index.ts", "export const x = 1;");
    fs1.add_file("project/dist/index.js", "const x = 1;");

    let mut fs2 = MemoryFs::new();
    fs2.add_file("project/src/index.ts", "export const x = 2;");
    fs2.add_file("project/dist/index.js", "const x = 2;");

    let inner1 = build_with_files(
        &fs1,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let inner2 = build_with_files(
        &fs2,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );

    let h1 = inner1
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();
    let h2 = inner2
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    assert_ne!(h1, h2);
}

#[test]
fn compute_hash_returns_none_for_unknown_dist() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export const x = 1;");

    let inner = build_with_files(&fs, "project", &["project/src/index.ts"]);
    let hash = inner.compute_generated_hash("nonexistent.js", &["src/index.ts".to_string()]);

    assert!(hash.is_none());
}

#[test]
fn compute_hash_includes_transitive_deps() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/utils.ts", "export function fmt() {}");
    fs.add_file(
        "project/src/index.ts",
        "import { fmt } from './utils';\nexport const x = fmt();",
    );
    fs.add_file("project/dist/index.js", "const x = 1;");

    let inner = build_with_files(
        &fs,
        "project",
        &[
            "project/src/utils.ts",
            "project/src/index.ts",
            "project/dist/index.js",
        ],
    );

    // Hash with transitive dep should differ from hash without it
    let hash_with_dep = inner
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    // Build a version without the transitive dep
    let mut fs_no_dep = MemoryFs::new();
    fs_no_dep.add_file("project/src/index.ts", "export const x = 1;");
    fs_no_dep.add_file("project/dist/index.js", "const x = 1;");
    let inner_no_dep = build_with_files(
        &fs_no_dep,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let hash_without_dep = inner_no_dep
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    assert_ne!(hash_with_dep, hash_without_dep);
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo xtask verify --filter compute_hash`
Expected: FAIL — `compute_generated_hash` method does not exist

- [ ] **Step 3: Implement `compute_generated_hash`**

Add these imports at the top of `crates/napi/src/graph_api.rs`:

```rust
use std::collections::{HashMap, HashSet, VecDeque};

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::parser::parser_for_path;
use soll_lockfile::types::PackageCompositeHash;
use soll_plugin::builtins::generated::config::GeneratedConfig;
use soll_plugin::builtins::generated::input_hash::compute_input_hash;
```

Add this method to the `impl SollInner` block:

```rust
    /// Computes the full input hash for a generated dist file.
    ///
    /// BFS-walks from the dist file's node plus the given source entrypoints
    /// through the graph's import edges, collecting content hashes and
    /// external dependency composite hashes. The result is a 16-character
    /// lowercase hex string compatible with the CLI's `soll config generated`
    /// hash.
    ///
    /// Returns `None` if the dist file is not in the graph.
    pub fn compute_generated_hash(
        &self,
        dist_path: &str,
        sources: &[String],
    ) -> Option<String> {
        let graph = &self.result.graph;
        let interner = &self.result.interner;

        // Look up the dist file in the graph.
        let dist_intern_id = interner.lookup(dist_path)?;
        let dist_file_id = FileId::new(dist_intern_id);

        // BFS-walk transitive imports from the dist file + entrypoints.
        let mut visited: HashSet<FileId> = HashSet::new();
        let mut queue: VecDeque<FileId> = VecDeque::new();
        visited.insert(dist_file_id);
        queue.push_back(dist_file_id);

        // Seed entrypoints into the BFS.
        for ep in sources {
            if let Some(ep_intern_id) = interner.lookup(ep.as_str()) {
                let ep_file_id = FileId::new(ep_intern_id);
                if graph.node(ep_file_id).is_some() && visited.insert(ep_file_id) {
                    queue.push_back(ep_file_id);
                }
            }
        }

        while let Some(current) = queue.pop_front() {
            for edge in graph.imports(current) {
                if visited.insert(edge.to) {
                    queue.push_back(edge.to);
                }
            }
        }

        // Build content hash lookup from the result.
        let hash_lookup: HashMap<&str, [u8; 8]> = self
            .result
            .content_hashes
            .iter()
            .map(|(path, hash)| (path.as_str(), *hash))
            .collect();

        // Collect content hashes for all visited files except the dist file.
        let source_files: Vec<(&str, [u8; 8])> = visited
            .iter()
            .filter(|&&fid| fid != dist_file_id)
            .filter_map(|&fid| {
                let node = graph.node(fid)?;
                let path = node.path.as_str();
                let content_hash = hash_lookup.get(path)?;
                Some((path, *content_hash))
            })
            .collect();

        // Build file-to-externals index.
        let mut file_to_externals: HashMap<FileId, Vec<String>> = HashMap::new();
        for (pkg_name, file_ids) in graph.external_imported_by_iter() {
            for &file_id in file_ids {
                file_to_externals
                    .entry(file_id)
                    .or_default()
                    .push(pkg_name.to_string());
            }
        }

        // Load lockfile hashes.
        let lockfile_hashes = Self::load_lockfile_hashes(&self.root);

        // Collect external dep composite hashes.
        let mut seen_packages: HashSet<&str> = HashSet::new();
        let external_deps: Vec<(&str, [u8; 32])> = visited
            .iter()
            .filter(|&&fid| fid != dist_file_id)
            .flat_map(|fid| {
                file_to_externals
                    .get(fid)
                    .map(|v| v.as_slice())
                    .unwrap_or(&[])
            })
            .filter(|pkg_name| seen_packages.insert(pkg_name.as_str()))
            .filter_map(|pkg_name| {
                lockfile_hashes
                    .get(pkg_name.as_str())
                    .map(|h| (pkg_name.as_str(), h.0))
            })
            .collect();

        // Config hash from an empty GeneratedConfig (explicit stamping,
        // no glob patterns needed).
        let config_hash = GeneratedConfig { files: vec![] }.content_hash();

        Some(compute_input_hash(
            &source_files,
            &external_deps,
            config_hash,
        ))
    }

    /// Probes the workspace root for known lockfile names and computes
    /// composite hashes for all packages found.
    ///
    /// Returns an empty map if no lockfile is found or parsing fails.
    /// Mirrors `load_lockfile_hashes_for_stamp` in the CLI.
    fn load_lockfile_hashes(root: &std::path::Path) -> HashMap<String, PackageCompositeHash> {
        const LOCKFILE_NAMES: &[&str] = &[
            "pnpm-lock.yaml",
            "package-lock.json",
            "yarn.lock",
            "bun.lock",
        ];

        for &name in LOCKFILE_NAMES {
            let lockfile_path = root.join(name);
            if !lockfile_path.is_file() {
                continue;
            }
            let content = match std::fs::read_to_string(&lockfile_path) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let parser = match parser_for_path(&lockfile_path) {
                Some(p) => p,
                None => continue,
            };
            let lockfile = match parser.parse(&content) {
                Ok(lf) => lf,
                Err(_) => continue,
            };
            return compute_composite_hashes(&lockfile);
        }
        HashMap::new()
    }
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo xtask verify --filter compute_hash`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/napi/src/graph_api.rs crates/napi/tests/generated_hash_tests.rs
git commit -m "feat(napi): implement compute_generated_hash on SollInner"
```

---

### Task 6: Add napi wrappers and TypeScript types

**Files:**
- Modify: `crates/napi/src/graph_api.rs` (napi `impl Soll` block)
- Modify: `crates/napi/src/index.ts`

- [ ] **Step 1: Add napi wrappers to `Soll`**

In `crates/napi/src/graph_api.rs`, add these methods inside the `#[cfg(not(test))] #[napi_derive::napi] impl Soll` block (after the existing `rebuild` method):

```rust
    /// Parses the `@soll-generated` header from a dist file on disk.
    ///
    /// `dist_path` is root-relative. Returns `null` when no complete
    /// header is found, the file doesn't exist, or the extension is
    /// not recognised.
    #[napi]
    pub fn get_generated_header(
        &self,
        dist_path: String,
    ) -> Option<crate::conversions::JsParsedHeader> {
        self.inner
            .get_generated_header(&dist_path)
            .map(|h| crate::conversions::JsParsedHeader {
                sources: h.sources,
                hash: h.hash,
            })
    }

    /// Computes the full input hash for a generated dist file.
    ///
    /// Uses the instance's graph to BFS-walk transitive imports from
    /// the given source entrypoints. Returns a 16-char hex string.
    /// Throws if the dist file is not in the graph.
    #[napi]
    pub fn compute_generated_hash(
        &self,
        dist_path: String,
        sources: Vec<String>,
    ) -> napi::Result<String> {
        self.inner
            .compute_generated_hash(&dist_path, &sources)
            .ok_or_else(|| {
                napi::Error::from_reason(format!(
                    "dist file '{}' not found in graph",
                    dist_path
                ))
            })
    }

    /// Stamps content with a `@soll-generated` header.
    ///
    /// Pure string manipulation — no disk I/O. `extension` is the bare
    /// file extension (e.g. `"js"`). Throws if the extension is not
    /// recognised.
    #[napi]
    pub fn stamp_generated_content(
        &self,
        content: String,
        sources: Vec<String>,
        hash: String,
        extension: String,
    ) -> napi::Result<String> {
        let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
        self.inner
            .stamp_generated_content(&content, &source_refs, &hash, &extension)
            .map_err(|e| napi::Error::from_reason(e))
    }
```

- [ ] **Step 2: Update TypeScript types in `index.ts`**

In `crates/napi/src/index.ts`, add the `ParsedHeader` interface after the `AffectedResult` interface (around line 65):

```typescript
/** A parsed @soll-generated header from a dist file. */
export interface ParsedHeader {
  /** Root-relative source paths from @soll-source lines. */
  sources: string[];
  /** Hex hash from @soll-hash line, or null if absent. */
  hash: string | null;
}
```

Add the three methods to the `SollInstance` interface (after `getTestFiles`):

```typescript
  /**
   * Parses the @soll-generated header from a dist file on disk.
   * Returns null when no complete header is found.
   */
  getGeneratedHeader(distPath: string): ParsedHeader | null;
  /**
   * Computes the full input hash for a generated dist file using the graph.
   * Returns a 16-char hex string. Throws if dist file is not in the graph.
   */
  computeGeneratedHash(distPath: string, sources: string[]): string;
  /**
   * Stamps content with a @soll-generated header. Pure string manipulation.
   * Throws if the extension is not recognised.
   */
  stampGeneratedContent(
    content: string,
    sources: string[],
    hash: string,
    extension: string,
  ): string;
```

- [ ] **Step 3: Verify it compiles**

Run: `cargo xtask verify --filter napi`
Expected: PASS

- [ ] **Step 4: Commit**

```bash
git add crates/napi/src/graph_api.rs crates/napi/src/index.ts
git commit -m "feat(napi): add napi wrappers and TypeScript types for stamping methods"
```

---

### Task 7: Integrate stamping into `build.mjs`

**Files:**
- Modify: `.github/actions/build.mjs`

- [ ] **Step 1: Update `build.mjs`**

Replace the entire contents of `.github/actions/build.mjs` with:

```javascript
import { readdirSync, statSync } from "fs";
import { join, relative } from "path";

const actionsDir = new URL(".", import.meta.url).pathname;
const actionNames = readdirSync(actionsDir).filter((name) => {
  const dir = join(actionsDir, name, "src");
  try {
    return statSync(dir).isDirectory();
  } catch {
    return false;
  }
});

// Dynamic import so the build script still works without the napi binary
// (falls through to build-only mode with a warning).
let soll = null;
try {
  const { Soll, getGitRoot } = await import("../../crates/napi/src/index.ts");
  const root = getGitRoot();
  soll = { instance: new Soll({ root, include: [] }), root };
} catch (e) {
  console.warn(`Warning: could not load soll napi bindings, skipping stamping: ${e.message}`);
}

for (const name of actionNames) {
  const entrypoint = join(actionsDir, name, "src", "index.ts");

  const result = await Bun.build({
    entrypoints: [entrypoint],
    target: "node",
    outdir: join(actionsDir, name, "dist"),
    sourcemap: "linked",
    minify: false,
  });

  if (!result.success) {
    console.error(`Failed to build ${name}:`, result.logs);
    process.exit(1);
  }

  for (const output of result.outputs) {
    if (output.kind !== "entry-point") continue;

    if (soll) {
      const distRel = relative(soll.root, output.path);
      const sourceRel = relative(soll.root, entrypoint);
      const content = await output.text();
      const hash = soll.instance.computeGeneratedHash(distRel, [sourceRel]);
      const stamped = soll.instance.stampGeneratedContent(
        content,
        [sourceRel],
        hash,
        "js",
      );
      await Bun.write(output.path, stamped);
      console.log(`Built and stamped ${distRel}`);
    } else {
      console.log(`Built ${name}/dist/index.js (unstamped)`);
    }
  }
}
```

- [ ] **Step 2: Verify the build runs**

Run from the workspace root:
```bash
bun run .github/actions/build.mjs
```
Expected: Each action is built and stamped. Output lines like `Built and stamped .github/actions/soll/dist/index.js`.

- [ ] **Step 3: Verify stamped headers exist**

Run:
```bash
head -6 .github/actions/soll/dist/index.js
```
Expected: The file starts with:
```
// @soll-generated
// @soll-source .github/actions/soll/src/index.ts
// @soll-hash <16-char hex>
// @end-soll-generated
```

- [ ] **Step 4: Commit**

```bash
git add .github/actions/build.mjs
git commit -m "feat(actions): integrate stamping into bun build pipeline"
```

---

### Task 8: Add `[plugins.generated]` config to `soll.toml`

**Files:**
- Modify: `soll.toml`

- [ ] **Step 1: Add config section**

Append to `soll.toml`:

```toml

[plugins.generated]
files = [".github/actions/*/dist/*.js"]
```

- [ ] **Step 2: Verify CLI can read it**

Run:
```bash
cargo run --bin soll -- config generated
```
Expected: JSON output listing the configured dist files and their status (should show "fresh" for files stamped in Task 7).

- [ ] **Step 3: Commit**

```bash
git add soll.toml
git commit -m "feat: configure generated file tracking for action dist files"
```

---

### Task 9: Add CI freshness check to scope job

**Files:**
- Modify: `.github/workflows/ci.yml`

- [ ] **Step 1: Add freshness check step**

In `.github/workflows/ci.yml`, in the `scope` job, add a step after the `soll` action step (after `id: scope`, around line 65):

```yaml
      - name: Check generated file freshness
        run: ~/.local/bin/soll check generated --strict
```

- [ ] **Step 2: Commit**

```bash
git add .github/workflows/ci.yml
git commit -m "ci: add generated file freshness check to scope job"
```

---

### Task 10: Rebuild and commit all dist files

The dist files need to be committed with their new headers.

**Files:**
- Modify: `.github/actions/*/dist/index.js` (all action dist files)

- [ ] **Step 1: Rebuild all actions**

Run:
```bash
bun run .github/actions/build.mjs
```

- [ ] **Step 2: Verify all dist files have headers**

Run:
```bash
for f in .github/actions/*/dist/index.js; do
  echo "=== $f ==="
  head -5 "$f"
  echo
done
```
Expected: Every dist file starts with `// @soll-generated` header block.

- [ ] **Step 3: Verify freshness via CLI**

Run:
```bash
cargo run --bin soll -- check generated --strict
```
Expected: Exits 0 (all files fresh).

- [ ] **Step 4: Commit all dist files**

```bash
git add .github/actions/*/dist/index.js .github/actions/*/dist/index.js.map
git commit -m "chore: rebuild action dist files with soll-generated headers"
```
