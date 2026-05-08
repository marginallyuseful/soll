# findDuplicateFiles Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a strict basename-stem uniqueness check exposed as `Soll#findDuplicateFiles()` over the NAPI surface, reusing the post-build `SourceSnapshot`.

**Architecture:** Pure detection function in `crates/discovery/src/duplicates.rs` operating on a slice of root-relative path strings. Wrapped by `SollInner::find_duplicate_files()` (testable without the napi runtime), which is in turn exposed via `#[napi] impl Soll` in `graph_api.rs`. JS wire type `JsDuplicateGroup` lives in `crates/napi/src/conversions.rs` next to the existing `Js*` types. TypeScript declaration added manually to `crates/napi/src/index.ts` on the `SollInstance` interface.

**Tech Stack:** Rust (workspace), `napi-rs`, `soll-discovery`, `soll-core`, `MemoryFs` test harness, `cargo xtask verify` for verification.

**Spec:** `docs/superpowers/specs/2026-05-06-unique-files-check-design.md`

---

## File Structure

| File | Role | Status |
|---|---|---|
| `crates/discovery/src/duplicates.rs` | Pure engine — `find_duplicate_files()` and `DuplicateGroup` type, plus unit tests. | **new** |
| `crates/discovery/src/lib.rs` | Add `pub mod duplicates;` and re-export the public items. | modify |
| `crates/napi/src/conversions.rs` | Add `JsDuplicateGroup` napi-object type + `From<DuplicateGroup>` impl. | modify |
| `crates/napi/src/graph_api.rs` | Add `SollInner::find_duplicate_files()` and `#[napi] Soll::find_duplicate_files()`. | modify |
| `crates/napi/src/index.ts` | Add `DuplicateGroup` interface and `findDuplicateFiles()` method on `SollInstance`. | modify |
| `crates/napi/tests/find_duplicate_files_napi_integration_tests.rs` | End-to-end integration test through `SollInner::build` + `find_duplicate_files`. | **new** |

No new crates. No Cargo.toml changes (`soll-napi` already depends on `soll-discovery`).

---

## Task 1: Engine — module skeleton + first failing test

**Files:**
- Create: `crates/discovery/src/duplicates.rs`
- Modify: `crates/discovery/src/lib.rs`

- [ ] **Step 1: Create the engine module with placeholder implementation and first failing test**

Create `crates/discovery/src/duplicates.rs`:

```rust
//! Detects filename collisions across the discovered source-file set.
//!
//! Two files collide when their lowercase basename stems
//! (`Path::file_stem()`, lowercased) are equal. The check is strict:
//! every collision is reported, with no allowlist or path-based filtering.
//! Caller filters the result if needed.
//!
//! Pure and total — no I/O, no panics, O(N) over the input slice.

use std::collections::HashMap;
use std::path::Path;

/// A group of files sharing the same lowercase basename stem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateGroup {
    /// The lowercase stem (filename minus final extension) all paths share.
    pub stem: String,
    /// Root-relative paths sharing this stem. Sorted ascending. ≥2 entries.
    pub paths: Vec<String>,
}

/// Group input paths by `lowercase(file_stem())` and return groups with ≥2 entries.
///
/// Sort: groups by stem ascending; paths within a group ascending.
/// Empty input or all-unique stems → empty Vec.
/// Paths whose `file_stem()` is `None` are silently skipped.
pub fn find_duplicate_files(_files: &[String]) -> Vec<DuplicateGroup> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_string()).collect()
    }

    #[test]
    fn two_files_same_stem_group_together() {
        let files = s(&["lib/button.ts", "src/button.ts"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "button".to_string(),
                paths: vec!["lib/button.ts".to_string(), "src/button.ts".to_string()],
            }]
        );
    }
}
```

Modify `crates/discovery/src/lib.rs` to register the module. After the existing `pub mod` block (around line 38), add `pub mod duplicates;`. After the `pub use` block (around line 49), add `pub use duplicates::{find_duplicate_files, DuplicateGroup};`.

- [ ] **Step 2: Run the test and confirm it fails**

Run: `cargo nextest-soll -p soll-discovery duplicates::tests::two_files_same_stem_group_together`
Expected: FAIL — `assertion failed: assertion \`left == right\` failed` (got empty Vec, expected one group).

- [ ] **Step 3: Implement the minimal logic to pass the test**

Replace the body of `find_duplicate_files` in `crates/discovery/src/duplicates.rs`:

```rust
pub fn find_duplicate_files(files: &[String]) -> Vec<DuplicateGroup> {
    let mut buckets: HashMap<String, Vec<String>> = HashMap::new();

    for path in files {
        let Some(stem) = Path::new(path).file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let key = stem.to_lowercase();
        buckets.entry(key).or_default().push(path.clone());
    }

    let mut groups: Vec<DuplicateGroup> = buckets
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .map(|(stem, mut paths)| {
            paths.sort();
            DuplicateGroup { stem, paths }
        })
        .collect();

    groups.sort_by(|a, b| a.stem.cmp(&b.stem));
    groups
}
```

- [ ] **Step 4: Run the test and confirm it passes**

Run: `cargo nextest-soll -p soll-discovery duplicates::tests::two_files_same_stem_group_together`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/discovery/src/duplicates.rs crates/discovery/src/lib.rs
git commit -m "feat(discovery): add find_duplicate_files engine"
```

---

## Task 2: Engine — exhaustive unit tests

**Files:**
- Modify: `crates/discovery/src/duplicates.rs`

- [ ] **Step 1: Add the remaining unit tests**

Append to the `mod tests` block in `crates/discovery/src/duplicates.rs`, after `two_files_same_stem_group_together`:

```rust
    #[test]
    fn empty_input_returns_empty_vec() {
        assert_eq!(find_duplicate_files(&[]), Vec::<DuplicateGroup>::new());
    }

    #[test]
    fn all_unique_stems_returns_empty_vec() {
        let files = s(&["src/a.ts", "src/b.ts", "src/c.ts"]);
        assert_eq!(find_duplicate_files(&files), Vec::<DuplicateGroup>::new());
    }

    #[test]
    fn case_insensitive_collision() {
        let files = s(&["src/Button.tsx", "lib/button.ts"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "button".to_string(),
                paths: vec!["lib/button.ts".to_string(), "src/Button.tsx".to_string()],
            }]
        );
    }

    #[test]
    fn extension_insensitive_collision() {
        let files = s(&["src/format.ts", "src/format.tsx"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "format".to_string(),
                paths: vec!["src/format.ts".to_string(), "src/format.tsx".to_string()],
            }]
        );
    }

    #[test]
    fn three_way_collision_returns_three_paths() {
        let files = s(&["a/x.ts", "b/x.ts", "c/X.tsx"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "x".to_string(),
                paths: vec![
                    "a/x.ts".to_string(),
                    "b/x.ts".to_string(),
                    "c/X.tsx".to_string(),
                ],
            }]
        );
    }

    #[test]
    fn multiple_independent_groups_sorted_by_stem() {
        let files = s(&[
            "src/utils/format.ts",
            "src/helpers/format.ts",
            "src/Button.tsx",
            "lib/button.ts",
        ]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![
                DuplicateGroup {
                    stem: "button".to_string(),
                    paths: vec!["lib/button.ts".to_string(), "src/Button.tsx".to_string()],
                },
                DuplicateGroup {
                    stem: "format".to_string(),
                    paths: vec![
                        "src/helpers/format.ts".to_string(),
                        "src/utils/format.ts".to_string(),
                    ],
                },
            ]
        );
    }

    #[test]
    fn non_colliding_multi_extension_pair() {
        // `Button.tsx` → stem `Button`; `Button.test.tsx` → stem `Button.test`.
        // Different stems, so no collision.
        let files = s(&["src/Button.tsx", "src/Button.test.tsx"]);
        assert_eq!(find_duplicate_files(&files), Vec::<DuplicateGroup>::new());
    }

    #[test]
    fn multi_extension_collision_on_dotted_stem() {
        let files = s(&["a/types.d.ts", "b/types.d.ts"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: "types.d".to_string(),
                paths: vec!["a/types.d.ts".to_string(), "b/types.d.ts".to_string()],
            }]
        );
    }

    #[test]
    fn dotfile_and_dotfile_with_extension_collide() {
        // `.eslintrc` and `.eslintrc.js` both have file_stem `.eslintrc`.
        let files = s(&["a/.eslintrc", "b/.eslintrc.js"]);
        let got = find_duplicate_files(&files);
        assert_eq!(
            got,
            vec![DuplicateGroup {
                stem: ".eslintrc".to_string(),
                paths: vec!["a/.eslintrc".to_string(), "b/.eslintrc.js".to_string()],
            }]
        );
    }
```

- [ ] **Step 2: Run all duplicates tests and confirm every test passes**

Run: `cargo nextest-soll -p soll-discovery duplicates::tests`
Expected: PASS for all 9 tests (the original `two_files_same_stem_group_together` plus 8 new ones).

- [ ] **Step 3: Commit**

```bash
git add crates/discovery/src/duplicates.rs
git commit -m "test(discovery): cover edge cases for find_duplicate_files"
```

---

## Task 3: NAPI conversion type — `JsDuplicateGroup`

**Files:**
- Modify: `crates/napi/src/conversions.rs`

- [ ] **Step 1: Add `JsDuplicateGroup` and the `From<DuplicateGroup>` conversion**

Append to `crates/napi/src/conversions.rs` (place after the existing `JsAffectedResult` block — around line 167 — to keep file/affected-related Js types together):

```rust
/// A group of files sharing the same lowercase basename stem, returned to JavaScript.
///
/// Produced by `Soll#findDuplicateFiles`. Empty result means every discovered
/// file has a unique stem; each non-empty group lists at least two paths.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsDuplicateGroup {
    /// Lowercase stem (filename minus final extension) shared by all `paths`.
    pub stem: String,
    /// Git-root-relative paths sharing this stem. Sorted ascending. ≥2 entries.
    pub paths: Vec<String>,
}

impl From<soll_discovery::DuplicateGroup> for JsDuplicateGroup {
    fn from(g: soll_discovery::DuplicateGroup) -> Self {
        JsDuplicateGroup {
            stem: g.stem,
            paths: g.paths,
        }
    }
}
```

- [ ] **Step 2: Confirm the crate still builds**

Run: `cargo check -p soll-napi`
Expected: success, no warnings about `JsDuplicateGroup`.

- [ ] **Step 3: Commit**

```bash
git add crates/napi/src/conversions.rs
git commit -m "feat(napi): add JsDuplicateGroup conversion type"
```

---

## Task 4: NAPI method — `SollInner::find_duplicate_files` + `#[napi] Soll::find_duplicate_files`

**Files:**
- Modify: `crates/napi/src/graph_api.rs`

- [ ] **Step 1: Add the `SollInner` method**

In `crates/napi/src/graph_api.rs`, inside the existing `impl SollInner { ... }` block, add the new method directly after `pub fn get_graph(&mut self, ...)` (which ends around line 768). Insert before the closing brace of the impl block:

```rust
    /// Returns groups of files whose lowercase basename stems collide.
    ///
    /// Stem rule: lowercase of the filename with the final extension stripped
    /// (`Path::file_stem()`). Strict — every collision is reported, with no
    /// allowlist or path-based filtering. Empty Vec means every discovered
    /// file has a unique stem.
    ///
    /// Operates on the cached discovery snapshot; does not re-traverse the
    /// filesystem and does not require a graph rebuild.
    pub fn find_duplicate_files(&self) -> Vec<crate::conversions::JsDuplicateGroup> {
        soll_discovery::find_duplicate_files(&self.snapshot.all_files_relative)
            .into_iter()
            .map(crate::conversions::JsDuplicateGroup::from)
            .collect()
    }
```

- [ ] **Step 2: Add the `#[napi]` wrapper on `Soll`**

In the same file, inside the existing `#[napi] impl Soll { ... }` block, add the napi-decorated wrapper directly after `#[napi] pub fn get_graph(...)` (around line 1146-1151) and before the closing brace of the impl block:

```rust
    /// Returns groups of files whose basename stems collide.
    ///
    /// Stem rule: lowercase of the filename with the final extension stripped.
    /// Strict — every collision is reported. No allowlist, no path-based
    /// filtering. Empty array means every discovered file has a unique stem.
    ///
    /// Groups are sorted by stem; paths within a group are sorted ascending.
    #[napi]
    pub fn find_duplicate_files(
        &self,
    ) -> napi::Result<Vec<crate::conversions::JsDuplicateGroup>> {
        Ok(self.inner.find_duplicate_files())
    }
```

- [ ] **Step 3: Confirm the crate builds and clippy is clean**

Run: `cargo clippy -p soll-napi --all-targets -- -D warnings`
Expected: success, no warnings.

- [ ] **Step 4: Commit**

```bash
git add crates/napi/src/graph_api.rs
git commit -m "feat(napi): expose Soll.findDuplicateFiles"
```

---

## Task 5: TypeScript declaration

**Files:**
- Modify: `crates/napi/src/index.ts`

- [ ] **Step 1: Add the `DuplicateGroup` interface**

In `crates/napi/src/index.ts`, immediately after the existing `FileEntry` interface (which ends around line 142, before the `interface NativeBindings` block), insert:

```ts
/** A group of files sharing the same lowercase basename stem. Returned by `findDuplicateFiles`. */
export interface DuplicateGroup {
  /** The lowercase stem (filename minus final extension) all paths share. */
  stem: string;
  /** Git-root-relative paths sharing this stem. Sorted ascending. At least 2 entries. */
  paths: string[];
}
```

- [ ] **Step 2: Add `findDuplicateFiles` to the `SollInstance` interface**

In the same file, inside `export interface SollInstance { ... }`, immediately after `getGraph(extras?: string[]): FileEntry[];` (line 226) and before the closing brace, insert:

```ts
  /**
   * Returns groups of files whose basename stems collide.
   *
   * Stem rule: lowercase of the filename with the final extension stripped.
   * Strict — every collision is reported. No allowlist, no path-based
   * filtering. Empty array means every discovered file has a unique stem.
   *
   * Groups are sorted by stem; paths within a group are sorted ascending.
   * Reuses the discovered source-file list; does not re-traverse the
   * filesystem.
   */
  findDuplicateFiles(): DuplicateGroup[];
```

- [ ] **Step 3: Run the typescript build to confirm the declarations are valid**

Run: `bun run --filter @marginallyuseful/soll-native build`
Expected: success — the package's `tsc`/build step produces `dist/index.js` and `dist/index.d.ts` without errors.

- [ ] **Step 4: Commit**

```bash
git add crates/napi/src/index.ts
git commit -m "feat(napi): TypeScript declaration for findDuplicateFiles"
```

---

## Task 6: End-to-end integration test

**Files:**
- Create: `crates/napi/tests/find_duplicate_files_napi_integration_tests.rs`

- [ ] **Step 1: Write the failing integration test**

Create `crates/napi/tests/find_duplicate_files_napi_integration_tests.rs`:

```rust
//! End-to-end test: build a small workspace through `SollInner` (which
//! the napi-exported `Soll` wraps) and verify `find_duplicate_files`
//! reports the right groups and the right wire shape.

use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

#[test]
fn no_duplicates_returns_empty() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/app.ts", "export const x = 1;");
    fs.add_file("project/lib.ts", "export const y = 2;");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec!["project/app.ts".into(), "project/lib.ts".into()],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);

    let groups = inner.find_duplicate_files();
    assert!(groups.is_empty(), "expected no duplicates, got {groups:?}");
}

#[test]
fn case_insensitive_collision_across_directories() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/Button.tsx", "export const Button = 1;");
    fs.add_file("project/lib/button.ts", "export const button = 1;");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec![
            "project/src/Button.tsx".into(),
            "project/lib/button.ts".into(),
        ],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);

    let groups = inner.find_duplicate_files();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].stem, "button");
    assert_eq!(
        groups[0].paths,
        vec!["lib/button.ts".to_string(), "src/Button.tsx".to_string()]
    );
}

#[test]
fn json_wire_shape_uses_camel_case_safe_field_names() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a/x.ts", "export const a = 1;");
    fs.add_file("project/b/x.ts", "export const b = 1;");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec!["project/a/x.ts".into(), "project/b/x.ts".into()],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);

    let groups = inner.find_duplicate_files();
    let json = serde_json::to_value(&groups).expect("serialise");

    // Locks field names. `JsDuplicateGroup` uses `stem` and `paths` —
    // both already single-word, so napi's snake_case→camelCase rename
    // is a no-op, but assert the shape so an accidental rename breaks
    // this test.
    assert_eq!(json[0]["stem"], "x");
    assert!(json[0]["paths"].is_array());
    assert_eq!(json[0]["paths"][0], "a/x.ts");
    assert_eq!(json[0]["paths"][1], "b/x.ts");
}
```

`JsDuplicateGroup` already derives `serde::Serialize` and `#[serde(rename_all = "camelCase")]` from Task 3, so `serde_json::to_value(&groups)` works without further changes.

- [ ] **Step 2: Run the integration tests and confirm they pass**

Run: `cargo nextest-soll -p soll-napi --test find_duplicate_files_napi_integration_tests`
Expected: PASS for all three tests. (At this point all the engine + napi wiring from Tasks 1–5 is in place, so the tests should pass on the first run. A failure here indicates an integration mismatch — investigate.)

- [ ] **Step 3: Commit**

```bash
git add crates/napi/tests/find_duplicate_files_napi_integration_tests.rs
git commit -m "test(napi): end-to-end integration test for findDuplicateFiles"
```

---

## Task 7: Full verification

**Files:** none (verification only)

- [ ] **Step 1: Run the full verification pipeline**

Run: `cargo xtask verify`
Expected: PASS — `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo nextest run`, plus the parallel JS verification (`bun run format:check`, package builds, typecheck, test).

- [ ] **Step 2: If any failures, fix them and re-run**

Common issues:
- Formatting: run `cargo fmt` and `bun run format`, then re-stage and amend the relevant commit (or add a fixup commit).
- Clippy lints on the new code: address inline; do not bypass with `#[allow(...)]` unless an invariant comment justifies it.
- Test failures in unrelated crates: investigate; do not skip.

- [ ] **Step 3: Confirm clean state**

Run: `git status`
Expected: clean working tree on branch `feat/napi-get-graph` (or a new feature branch — check the user's preference if unclear).

---

## Self-Review Notes

**Spec coverage:**
- Detection rule (`lowercase(file_stem())`) — Task 1 step 3.
- Empty input / all-unique → empty Vec — Task 2.
- Case-insensitivity, extension-insensitivity, multi-extension non-collision, dotted stem collision, dotfile collision — all covered in Task 2.
- Sorting (groups by stem; paths ascending) — Task 1 step 3 + Task 2 multi-group test.
- Engine placement in `crates/discovery/src/duplicates.rs` — Task 1.
- Re-exports from `discovery::lib.rs` — Task 1 step 1.
- `JsDuplicateGroup` in `conversions.rs` — Task 3.
- `SollInner::find_duplicate_files` — Task 4 step 1.
- `#[napi] Soll::find_duplicate_files` in `graph_api.rs` — Task 4 step 2.
- TypeScript `DuplicateGroup` + `findDuplicateFiles` in `index.ts` — Task 5.
- End-to-end integration test mirroring `get_graph_napi_integration_tests.rs` — Task 6.
- No CLI changes, no allowlist, no extra files traversed — confirmed by absence of any such tasks.
- Operates on `SollInner.snapshot.all_files_relative` (post-build state) — Task 4 step 1.

**Type consistency:**
- Engine signature: `find_duplicate_files(&[String]) -> Vec<DuplicateGroup>`. Used in Task 1, 2, 4. Consistent.
- `DuplicateGroup` fields: `stem: String`, `paths: Vec<String>`. Used in all tasks. Consistent.
- `JsDuplicateGroup` fields: `stem: String`, `paths: Vec<String>`. Used in Tasks 3, 4, 6. Consistent.
- Path strings: root-relative, forward-slash. Sourced from `SourceSnapshot.all_files_relative` (already root-relative per `crates/discovery/src/types.rs:18-27`). Consistent.

**Placeholder scan:** none. No "TBD"/"TODO" sentinels. Each step has the literal code or command needed.
