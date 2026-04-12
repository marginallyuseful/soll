# Rename to Soll — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rename all project references from FileScope/file-scopr/filescope to Soll across Rust, Node.js, JVM, config, and documentation layers.

**Architecture:** Big-bang mechanical rename — scripted find-and-replace per layer, one commit per layer, final verification at the end. ~293 Rust files, ~1518 Rust occurrences, plus Node.js/JVM/docs.

**Tech Stack:** Rust (cargo), Node.js (pnpm), Kotlin/JVM (gradle), sed/deno for scripted replacements

---

### Task 1: Rename Rust Cargo.toml files

All 17 Cargo.toml files need crate name and dependency updates. Cargo.lock will be regenerated after.

**Files:**
- Modify: `Cargo.toml` (workspace root — no changes needed, no filescope references)
- Modify: `crates/cli/Cargo.toml`
- Modify: `crates/core/Cargo.toml`
- Modify: `crates/discovery/Cargo.toml`
- Modify: `crates/facts/Cargo.toml`
- Modify: `crates/git-index/Cargo.toml`
- Modify: `crates/git-odb/Cargo.toml`
- Modify: `crates/graph/Cargo.toml`
- Modify: `crates/integration-tests/Cargo.toml`
- Modify: `crates/jni/Cargo.toml`
- Modify: `crates/lockfile/Cargo.toml`
- Modify: `crates/napi/Cargo.toml`
- Modify: `crates/parser/Cargo.toml`
- Modify: `crates/resolver/Cargo.toml`
- Modify: `crates/store/Cargo.toml`
- Modify: `crates/watchman/Cargo.toml`
- Modify: `crates/xtask/Cargo.toml`
- Delete + regenerate: `Cargo.lock`

- [ ] **Step 1: Run scripted replacement on all Cargo.toml files**

Use sed to replace in all Cargo.toml files:

```bash
# In all Cargo.toml files under crates/:
find crates/ -name 'Cargo.toml' -exec sed -i '' \
  -e 's/name = "filescope-/name = "soll-/g' \
  -e 's/name = "filescope_/name = "soll_/g' \
  -e 's/name = "filescope"/name = "soll"/g' \
  -e 's/filescope-core/soll-core/g' \
  -e 's/filescope-discovery/soll-discovery/g' \
  -e 's/filescope-facts/soll-facts/g' \
  -e 's/filescope-git-index/soll-git-index/g' \
  -e 's/filescope-git-odb/soll-git-odb/g' \
  -e 's/filescope-graph/soll-graph/g' \
  -e 's/filescope-jni/soll-jni/g' \
  -e 's/filescope-lockfile/soll-lockfile/g' \
  -e 's/filescope-napi/soll-napi/g' \
  -e 's/filescope-parser/soll-parser/g' \
  -e 's/filescope-resolver/soll-resolver/g' \
  -e 's/filescope-store/soll-store/g' \
  -e 's/filescope-watchman/soll-watchman/g' \
  -e 's/filescope-cli/soll-cli/g' \
  {} +
```

- [ ] **Step 2: Fix the CLI Cargo.toml lib and bin names**

In `crates/cli/Cargo.toml`, the lib name `filescope_cli` and bin name `filescope` need specific attention:

```toml
[lib]
name = "soll_cli"
path = "src/lib.rs"

[[bin]]
name = "soll"
path = "src/main.rs"
```

- [ ] **Step 3: Verify all Cargo.toml files have no remaining filescope references**

```bash
grep -r 'filescope' crates/*/Cargo.toml
# Expected: no output
```

- [ ] **Step 4: Delete Cargo.lock and regenerate**

```bash
rm Cargo.lock
cargo generate-lockfile
```

- [ ] **Step 5: Verify cargo build compiles**

```bash
cargo build 2>&1 | head -50
# Expected: compilation errors about unresolved imports in .rs files (expected — source code not yet renamed)
# The Cargo.toml layer is correct if cargo can resolve all crate dependencies
```

Actually, cargo build will fail because the source code still uses `filescope_*` module names. That's expected — we verify after Task 2.

- [ ] **Step 6: Verify Cargo.toml dependency resolution works**

```bash
cargo metadata --format-version 1 | head -5
# Expected: succeeds without errors (metadata doesn't compile code)
```

---

### Task 2: Rename Rust source code

293 .rs files with ~1518 occurrences. All replacements are mechanical.

**Files:**
- Modify: All `.rs` files under `crates/`

**Replacement patterns (order matters — most specific first):**

| Pattern | Replacement | Context |
|---------|-------------|---------|
| `FilescopeConfig` | `SollConfig` | Struct name in core/src/config.rs |
| `FileScopeJni` | `SollJni` | Struct name in jni/src/lib.rs |
| `FileScopeInner` | `SollInner` | Struct name in napi/ |
| `FileScope` | `Soll` | Class name references (napi, jni, docs) |
| `filescope_core` | `soll_core` | Module/crate name |
| `filescope_discovery` | `soll_discovery` | Module/crate name |
| `filescope_facts` | `soll_facts` | Module/crate name |
| `filescope_git_index` | `soll_git_index` | Module/crate name |
| `filescope_git_odb` | `soll_git_odb` | Module/crate name |
| `filescope_graph` | `soll_graph` | Module/crate name |
| `filescope_jni` | `soll_jni` | Module/crate name |
| `filescope_lockfile` | `soll_lockfile` | Module/crate name |
| `filescope_napi` | `soll_napi` | Module/crate name |
| `filescope_parser` | `soll_parser` | Module/crate name |
| `filescope_resolver` | `soll_resolver` | Module/crate name |
| `filescope_store` | `soll_store` | Module/crate name |
| `filescope_watchman` | `soll_watchman` | Module/crate name |
| `filescope_cli` | `soll_cli` | Module/crate name |
| `filescope-core` | `soll-core` | Crate name in comments/strings |
| `filescope-discovery` | `soll-discovery` | Crate name in comments/strings |
| `filescope-facts` | `soll-facts` | Crate name in comments/strings |
| `filescope-git-index` | `soll-git-index` | Crate name in comments/strings |
| `filescope-git-odb` | `soll-git-odb` | Crate name in comments/strings |
| `filescope-graph` | `soll-graph` | Crate name in comments/strings |
| `filescope-jni` | `soll-jni` | Crate name in comments/strings |
| `filescope-lockfile` | `soll-lockfile` | Crate name in comments/strings |
| `filescope-napi` | `soll-napi` | Crate name in comments/strings |
| `filescope-parser` | `soll-parser` | Crate name in comments/strings |
| `filescope-resolver` | `soll-resolver` | Crate name in comments/strings |
| `filescope-store` | `soll-store` | Crate name in comments/strings |
| `filescope-watchman` | `soll-watchman` | Crate name in comments/strings |
| `filescope-cli` | `soll-cli` | Crate name in comments/strings |
| `filescope.toml` | `soll.toml` | Config file reference |
| `.filescope/` | `.soll/` | Cache directory reference |
| `.filescope` | `.soll` | Cache directory reference (without trailing slash) |
| `filescope` | `soll` | Remaining: binary name, generic references |

- [ ] **Step 1: Run scripted replacement on all .rs files**

```bash
find crates/ -name '*.rs' -exec sed -i '' \
  -e 's/FilescopeConfig/SollConfig/g' \
  -e 's/FileScopeJni/SollJni/g' \
  -e 's/FileScopeInner/SollInner/g' \
  -e 's/FileScope/Soll/g' \
  -e 's/filescope_core/soll_core/g' \
  -e 's/filescope_discovery/soll_discovery/g' \
  -e 's/filescope_facts/soll_facts/g' \
  -e 's/filescope_git_index/soll_git_index/g' \
  -e 's/filescope_git_odb/soll_git_odb/g' \
  -e 's/filescope_graph/soll_graph/g' \
  -e 's/filescope_jni/soll_jni/g' \
  -e 's/filescope_lockfile/soll_lockfile/g' \
  -e 's/filescope_napi/soll_napi/g' \
  -e 's/filescope_parser/soll_parser/g' \
  -e 's/filescope_resolver/soll_resolver/g' \
  -e 's/filescope_store/soll_store/g' \
  -e 's/filescope_watchman/soll_watchman/g' \
  -e 's/filescope_cli/soll_cli/g' \
  -e 's/filescope-core/soll-core/g' \
  -e 's/filescope-discovery/soll-discovery/g' \
  -e 's/filescope-facts/soll-facts/g' \
  -e 's/filescope-git-index/soll-git-index/g' \
  -e 's/filescope-git-odb/soll-git-odb/g' \
  -e 's/filescope-graph/soll-graph/g' \
  -e 's/filescope-jni/soll-jni/g' \
  -e 's/filescope-lockfile/soll-lockfile/g' \
  -e 's/filescope-napi/soll-napi/g' \
  -e 's/filescope-parser/soll-parser/g' \
  -e 's/filescope-resolver/soll-resolver/g' \
  -e 's/filescope-store/soll-store/g' \
  -e 's/filescope-watchman/soll-watchman/g' \
  -e 's/filescope-cli/soll-cli/g' \
  -e 's/filescope\.toml/soll.toml/g' \
  -e 's/\.filescope/\.soll/g' \
  -e 's/filescope/soll/g' \
  {} +
```

- [ ] **Step 2: Handle JNI function names specifically**

The JNI exports in `crates/jni/src/lib.rs` have Java-convention function names. The sed above will have converted `Java_dev_filescope_FileScope_` to `Java_dev_soll_Soll_`. We need to fix these to the full package path:

```bash
sed -i '' \
  -e 's/Java_dev_soll_Soll_/Java_dev_marginallyuseful_soll_Soll_/g' \
  -e 's/dev\.soll\.Soll/dev.marginallyuseful.soll.Soll/g' \
  crates/jni/src/lib.rs
```

Also update the doc comment Java example class reference from `dev.soll.Soll` to `dev.marginallyuseful.soll.Soll`.

- [ ] **Step 3: Verify no remaining filescope references in .rs files**

```bash
grep -r 'filescope\|FileScope\|FILESCOPE' crates/ --include='*.rs' | head -20
# Expected: no output
```

- [ ] **Step 4: Verify cargo build compiles**

```bash
cargo build
# Expected: successful compilation
```

- [ ] **Step 5: Run tests**

```bash
cargo nextest run
# Expected: all tests pass
```

- [ ] **Step 6: Run clippy and fmt**

```bash
cargo fmt --check && cargo clippy -- -D warnings
# Expected: no errors
```

- [ ] **Step 7: Commit**

```bash
git add -A
git commit -m "refactor: rename filescope → soll in Rust layer

Renames all 14 crates from filescope-* to soll-*, updates binary name
to soll, and updates all source references across 293 .rs files."
```

---

### Task 3: Rename Node.js layer

**Files:**
- Modify: `crates/napi/package.json`
- Modify: `crates/napi/index.js`
- Modify: `crates/napi/index.d.ts`
- Modify: `crates/napi/build.mjs`
- Modify: `packages/jest/package.json`
- Modify: `packages/jest/build.mjs`
- Modify: `packages/tsc-oracle/package.json`
- Modify: `packages/tsc-oracle/build.mjs`
- Modify: All `.ts` files under `packages/jest/src/` and `packages/tsc-oracle/src/`

**Replacement patterns:**

| Pattern | Replacement |
|---------|-------------|
| `@file-scopr/native` | `@soll/native` |
| `@file-scopr/jest` | `@soll/jest` |
| `@file-scopr/tsc-oracle` | `@soll/tsc-oracle` |
| `file-scopr` | `soll` |
| `filescope-napi` | `soll-napi` |
| `filescope_napi` | `soll_napi` |
| `libfilescope_napi` | `libsoll_napi` |
| `filescope` | `soll` |
| `FileScope` | `Soll` |

- [ ] **Step 1: Run scripted replacement on package.json files**

```bash
for f in crates/napi/package.json packages/jest/package.json packages/tsc-oracle/package.json; do
  sed -i '' \
    -e 's/@file-scopr\/native/@soll\/native/g' \
    -e 's/@file-scopr\/jest/@soll\/jest/g' \
    -e 's/@file-scopr\/tsc-oracle/@soll\/tsc-oracle/g' \
    -e 's/file-scopr/soll/g' \
    -e 's/filescope/soll/g' \
    "$f"
done
```

- [ ] **Step 2: Run scripted replacement on index.js**

```bash
sed -i '' \
  -e 's/filescope-napi/soll-napi/g' \
  -e 's/filescope_napi/soll_napi/g' \
  -e 's/libfilescope_napi/libsoll_napi/g' \
  -e 's/@file-scopr\/native/@soll\/native/g' \
  -e 's/filescope/soll/g' \
  crates/napi/index.js
```

- [ ] **Step 3: Run scripted replacement on index.d.ts**

```bash
sed -i '' \
  -e 's/@file-scopr\/native/@soll\/native/g' \
  -e 's/FileScope/Soll/g' \
  -e 's/filescope/soll/g' \
  crates/napi/index.d.ts
```

- [ ] **Step 4: Run scripted replacement on build.mjs files**

```bash
for f in crates/napi/build.mjs packages/jest/build.mjs packages/tsc-oracle/build.mjs; do
  sed -i '' \
    -e 's/filescope-napi/soll-napi/g' \
    -e 's/filescope_napi/soll_napi/g' \
    -e 's/libfilescope_napi/libsoll_napi/g' \
    -e 's/@file-scopr\/native/@soll\/native/g' \
    -e 's/@file-scopr\/jest/@soll\/jest/g' \
    -e 's/@file-scopr\/tsc-oracle/@soll\/tsc-oracle/g' \
    -e 's/file-scopr/soll/g' \
    -e 's/filescope/soll/g' \
    "$f"
done
```

- [ ] **Step 5: Run scripted replacement on all .ts files**

```bash
find packages/ -name '*.ts' -exec sed -i '' \
  -e 's/@file-scopr\/native/@soll\/native/g' \
  -e 's/@file-scopr\/jest/@soll\/jest/g' \
  -e 's/@file-scopr\/tsc-oracle/@soll\/tsc-oracle/g' \
  -e 's/file-scopr/soll/g' \
  -e 's/FileScope/Soll/g' \
  -e 's/filescope/soll/g' \
  {} +
```

- [ ] **Step 6: Verify no remaining old references**

```bash
grep -r 'filescope\|file-scopr\|FileScope' crates/napi/ packages/ --include='*.js' --include='*.ts' --include='*.mjs' --include='*.json' --include='*.d.ts' | head -20
# Expected: no output
```

- [ ] **Step 7: Run pnpm install to verify resolution**

```bash
pnpm install
# Expected: resolves successfully
```

- [ ] **Step 8: Commit**

```bash
git add -A
git commit -m "refactor: rename file-scopr → soll in Node.js layer

Renames npm packages to @soll/* scope, updates NAPI binary filenames,
and updates all import/require statements."
```

---

### Task 4: Rename JVM layer

**Files:**
- Modify: `crates/jni/kotlin/build.gradle.kts`
- Move: `crates/jni/kotlin/src/main/kotlin/dev/filescope/FileScope.kt` → `crates/jni/kotlin/src/main/kotlin/dev/marginallyuseful/soll/Soll.kt`
- Move: `crates/jni/kotlin/src/main/kotlin/dev/filescope/junit/FileScopeTestFilter.kt` → `crates/jni/kotlin/src/main/kotlin/dev/marginallyuseful/soll/junit/SollTestFilter.kt`
- Delete: `crates/jni/kotlin/src/main/kotlin/dev/filescope/` (after move)

- [ ] **Step 1: Update build.gradle.kts**

Replace in `crates/jni/kotlin/build.gradle.kts`:

```bash
sed -i '' \
  -e 's/group = "dev.filescope"/group = "dev.marginallyuseful.soll"/g' \
  -e 's/artifactId = "filescope-junit"/artifactId = "soll-junit"/g' \
  crates/jni/kotlin/build.gradle.kts
```

- [ ] **Step 2: Create new directory structure**

```bash
mkdir -p crates/jni/kotlin/src/main/kotlin/dev/marginallyuseful/soll/junit
```

- [ ] **Step 3: Move and rename FileScope.kt → Soll.kt**

```bash
cp crates/jni/kotlin/src/main/kotlin/dev/filescope/FileScope.kt \
   crates/jni/kotlin/src/main/kotlin/dev/marginallyuseful/soll/Soll.kt
```

Then update the content of `Soll.kt`:

```bash
sed -i '' \
  -e 's/package dev.filescope/package dev.marginallyuseful.soll/g' \
  -e 's/object FileScope/object Soll/g' \
  -e 's/FileScope/Soll/g' \
  -e 's/filescope_jni/soll_jni/g' \
  -e 's/filescope/soll/g' \
  crates/jni/kotlin/src/main/kotlin/dev/marginallyuseful/soll/Soll.kt
```

- [ ] **Step 4: Move and rename FileScopeTestFilter.kt → SollTestFilter.kt**

```bash
cp crates/jni/kotlin/src/main/kotlin/dev/filescope/junit/FileScopeTestFilter.kt \
   crates/jni/kotlin/src/main/kotlin/dev/marginallyuseful/soll/junit/SollTestFilter.kt
```

Then update the content:

```bash
sed -i '' \
  -e 's/package dev.filescope.junit/package dev.marginallyuseful.soll.junit/g' \
  -e 's/import dev.filescope.FileScope/import dev.marginallyuseful.soll.Soll/g' \
  -e 's/class FileScopeTestFilter/class SollTestFilter/g' \
  -e 's/FileScope\./Soll./g' \
  -e 's/FileScope/Soll/g' \
  -e 's/filescope\./soll./g' \
  -e 's/filescope/soll/g' \
  crates/jni/kotlin/src/main/kotlin/dev/marginallyuseful/soll/junit/SollTestFilter.kt
```

- [ ] **Step 5: Delete old directory**

```bash
rm -rf crates/jni/kotlin/src/main/kotlin/dev/filescope
```

- [ ] **Step 6: Verify no remaining old references in Kotlin files**

```bash
grep -r 'filescope\|FileScope\|file-scopr' crates/jni/kotlin/ | head -20
# Expected: no output
```

- [ ] **Step 7: Verify JNI function names in lib.rs match new Kotlin package**

```bash
grep 'Java_dev_' crates/jni/src/lib.rs
# Expected: all should be Java_dev_marginallyuseful_soll_Soll_*
```

- [ ] **Step 8: Commit**

```bash
git add -A
git commit -m "refactor: rename filescope → soll in JVM layer

Moves Kotlin package from dev.filescope to dev.marginallyuseful.soll,
renames FileScope class to Soll, updates build.gradle.kts artifact."
```

---

### Task 5: Rename config and environment variables

**Files:**
- Rename: `filescope.toml` → `soll.toml`
- Modify: `soll.toml` (update header comment)
- Modify: `.cargo/mutants.toml` (update references)
- Modify: All files referencing `FILESCOPE_OSS`
- Modify: All files referencing `.filescope/` cache dir

- [ ] **Step 1: Rename filescope.toml**

```bash
git mv filescope.toml soll.toml
```

- [ ] **Step 2: Update soll.toml header comment**

Replace the first line:

```bash
sed -i '' 's/# filescope.toml/# soll.toml/g; s/filescope diagnose/soll diagnose/g' soll.toml
```

- [ ] **Step 3: Update .cargo/mutants.toml**

```bash
sed -i '' \
  -e 's/filescope/soll/g' \
  -e 's/Soll_edges/soll_edges/g' \
  -e 's/Soll_affected/soll_affected/g' \
  .cargo/mutants.toml
```

Wait — the mutants.toml references function names like `extract_filescope_edges` and `extract_filescope_affected`. The sed in Task 2 already renamed those in the .rs files to `extract_soll_edges` and `extract_soll_affected`. So this sed should match:

```bash
sed -i '' 's/filescope/soll/g' .cargo/mutants.toml
```

- [ ] **Step 4: Update FILESCOPE_OSS → SOLL_OSS everywhere**

```bash
# package.json scripts
sed -i '' 's/FILESCOPE_OSS/SOLL_OSS/g' packages/jest/package.json

# Any .ts test files referencing the env var
find packages/ -name '*.ts' -exec sed -i '' 's/FILESCOPE_OSS/SOLL_OSS/g' {} +

# Any .rs files (already handled by Task 2's generic filescope→soll, but double-check)
grep -r 'FILESCOPE' crates/ --include='*.rs' | head -5
# Expected: no output (already handled)
```

- [ ] **Step 5: Verify .gitignore**

Check if `.gitignore` references `.filescope/` or `filescope`:

```bash
grep 'filescope' .gitignore
# If any output, update:
sed -i '' 's/filescope/soll/g' .gitignore
```

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "refactor: rename config and env vars filescope → soll

Renames filescope.toml → soll.toml, FILESCOPE_OSS → SOLL_OSS,
.filescope/ → .soll/ cache dir references."
```

---

### Task 6: Rename documentation

**Files:**
- Modify: `README.md`
- Modify: `CLAUDE.md`
- Modify: All `crates/*/README.md`
- Modify: All `packages/*/README.md`
- Modify: `docs/concept.md`, `docs/tech-strategy.md`, `docs/test-strategy.md`, `docs/dev-workflow.md`
- Modify: All docs under `docs/briefs/`
- Rename: `docs/research/filescope-cloud.md` → `docs/research/soll-cloud.md`
- Modify: `plans/tasks.schema.json` (if it has references)

- [ ] **Step 1: Run scripted replacement on all .md files**

```bash
find . -name '*.md' \
  -not -path './.git/*' \
  -not -path './node_modules/*' \
  -not -path './target/*' \
  -not -path './.claude/*' \
  -exec sed -i '' \
  -e 's/@file-scopr\/native/@soll\/native/g' \
  -e 's/@file-scopr\/jest/@soll\/jest/g' \
  -e 's/@file-scopr\/tsc-oracle/@soll\/tsc-oracle/g' \
  -e 's/file-scopr/soll/g' \
  -e 's/# FileScope/# Soll/g' \
  -e 's/FileScope/Soll/g' \
  -e 's/filescope-napi/soll-napi/g' \
  -e 's/filescope-core/soll-core/g' \
  -e 's/filescope-cli/soll-cli/g' \
  -e 's/filescope-graph/soll-graph/g' \
  -e 's/filescope-resolver/soll-resolver/g' \
  -e 's/filescope-discovery/soll-discovery/g' \
  -e 's/filescope-facts/soll-facts/g' \
  -e 's/filescope-parser/soll-parser/g' \
  -e 's/filescope-store/soll-store/g' \
  -e 's/filescope-lockfile/soll-lockfile/g' \
  -e 's/filescope-jni/soll-jni/g' \
  -e 's/filescope-git-index/soll-git-index/g' \
  -e 's/filescope-git-odb/soll-git-odb/g' \
  -e 's/filescope-watchman/soll-watchman/g' \
  -e 's/filescope-junit/soll-junit/g' \
  -e 's/filescope_core/soll_core/g' \
  -e 's/filescope_graph/soll_graph/g' \
  -e 's/filescope_napi/soll_napi/g' \
  -e 's/filescope_jni/soll_jni/g' \
  -e 's/filescope\.toml/soll.toml/g' \
  -e 's/\.filescope/\.soll/g' \
  -e 's/FILESCOPE_OSS/SOLL_OSS/g' \
  -e 's/FILESCOPE/SOLL/g' \
  -e 's/filescope/soll/g' \
  {} +
```

- [ ] **Step 2: Update dev.filescope references to dev.marginallyuseful.soll in .md files**

```bash
find . -name '*.md' \
  -not -path './.git/*' \
  -not -path './node_modules/*' \
  -not -path './target/*' \
  -not -path './.claude/*' \
  -exec sed -i '' \
  -e 's/dev\.soll/dev.marginallyuseful.soll/g' \
  {} +
```

Note: this runs after step 1 because step 1 converts `dev.filescope` → `dev.soll`, and this step fixes it to `dev.marginallyuseful.soll`.

- [ ] **Step 3: Rename filescope-cloud.md**

```bash
git mv docs/research/filescope-cloud.md docs/research/soll-cloud.md
```

- [ ] **Step 4: Update JSON schema files**

```bash
find plans/ -name '*.json' -exec sed -i '' \
  -e 's/filescope/soll/g' \
  -e 's/FileScope/Soll/g' \
  {} +
```

- [ ] **Step 5: Verify no remaining old references in docs**

```bash
grep -r 'filescope\|file-scopr\|FileScope\|FILESCOPE' \
  --include='*.md' --include='*.json' \
  . \
  --exclude-dir=.git --exclude-dir=node_modules --exclude-dir=target --exclude-dir=.claude \
  | head -30
# Expected: no output
```

- [ ] **Step 6: Commit**

```bash
git add -A
git commit -m "docs: rename filescope → soll across all documentation

Updates README, CLAUDE.md, all crate/package READMEs, design docs,
briefs, and schema files."
```

---

### Task 7: Final verification

- [ ] **Step 1: Full grep for any remaining references**

```bash
grep -r 'filescope\|file-scopr\|FileScope\|FILESCOPE' \
  . \
  --exclude-dir=.git --exclude-dir=node_modules --exclude-dir=target --exclude-dir=.claude \
  --exclude-dir=mutants.out --exclude-dir=mutants.out.old \
  | grep -v 'Cargo.lock' \
  | head -50
# Expected: no output (Cargo.lock is auto-generated and fine)
```

- [ ] **Step 2: Run cargo xtask verify**

```bash
cargo xtask verify
# Expected: fmt ✓, clippy ✓, all tests pass
```

- [ ] **Step 3: Fix any issues found, commit fixes**

If any references remain or tests fail, fix them and commit:

```bash
git add -A
git commit -m "fix: address remaining rename issues from verification"
```
