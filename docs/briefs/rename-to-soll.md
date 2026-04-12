# Rename: FileScope → Soll

## Context

The project is being renamed from FileScope / file-scopr to **Soll**.

- **Company / umbrella:** marginallyuseful
- **Tool name:** Soll
- **Git remote:** already `marginallyuseful/soll`

## Naming Scheme

| Layer | Old | New |
|-------|-----|-----|
| CLI binary | `filescope` | `soll` |
| Rust crates | `filescope-core`, `filescope-graph`, etc. | `soll-core`, `soll-graph`, etc. |
| npm scope | `@file-scopr/*` | `@soll/*` |
| JVM group | `dev.filescope` | `dev.marginallyuseful.soll` |
| JVM artifact | `filescope-junit` | `soll-junit` |
| JVM class | `FileScope` | `Soll` |
| Env vars | `FILESCOPE_OSS` | `SOLL_OSS` |
| Config file | `filescope.toml` | `soll.toml` |
| Cache dir | `.filescope/` | `.soll/` |
| NAPI binary | `filescope-napi.*.node` | `soll-napi.*.node` |
| Docs / prose | FileScope | Soll |

## Approach

Big-bang rename: single branch, systematic find-and-replace across all layers, one commit per layer, verify at the end.

## Execution Plan

### Commit 1: Rust layer

- Rename all 14 crate `name` fields in Cargo.toml: `filescope-*` → `soll-*`
- Rename binary: `[[bin]] name = "filescope"` → `name = "soll"`
- Update all dependency references in Cargo.toml files
- Update all `use filescope_*::` → `use soll_*::` in Rust source
- Update all `filescope_*` identifiers, string literals, and comments in `.rs` files
- Delete `Cargo.lock` and regenerate via `cargo generate-lockfile`
- Verify: `cargo build` compiles

### Commit 2: Node.js layer

- Rename packages in package.json: `@file-scopr/native`, `@file-scopr/jest`, `@file-scopr/tsc-oracle` → `@soll/*`
- Update NAPI binary filenames in `crates/napi/index.js` and `build.mjs`: `filescope-napi.*.node` → `soll-napi.*.node`
- Update all import/require statements: `@file-scopr/native` → `@soll/native`
- Update `crates/napi/index.d.ts` comments
- Update build script comments in `packages/jest/build.mjs`, `packages/tsc-oracle/build.mjs`
- Verify: `pnpm install` resolves

### Commit 3: JVM layer

- Update `build.gradle.kts`: group `dev.filescope` → `dev.marginallyuseful.soll`, artifact `filescope-junit` → `soll-junit`
- Rename Kotlin package: `dev.filescope` → `dev.marginallyuseful.soll`
- Move directory: `kotlin/src/main/kotlin/dev/filescope/` → `kotlin/src/main/kotlin/dev/marginallyuseful/soll/`
- Rename class `FileScope` → `Soll` in Kotlin sources
- Update JNI function names in `crates/jni/src/lib.rs`:
  - `Java_dev_filescope_FileScope_*` → `Java_dev_marginallyuseful_soll_Soll_*`
- Update native library load: `System.loadLibrary("filescope_jni")` → `System.loadLibrary("soll_jni")`

### Commit 4: Config and environment variables

- Rename file `filescope.toml` → `soll.toml`
- Update all references to `.filescope/` cache dir → `.soll/`
- Rename env var `FILESCOPE_OSS` → `SOLL_OSS` everywhere (package.json scripts, test skip conditions, docs)
- Update `.cargo/mutants.toml` references

### Commit 5: Documentation

- Update `CLAUDE.md` title and all references
- Update `README.md`
- Update all crate/package READMEs
- Update `docs/concept.md`, `docs/tech-strategy.md`, `docs/test-strategy.md`, `docs/dev-workflow.md`, etc.
- Update design briefs in `docs/briefs/` (references only, not content rewrites)
- Rename `docs/research/filescope-cloud.md` → `docs/research/soll-cloud.md`
- Update `plans/tasks.schema.json` references

### Commit 6: Final verification

- Run `cargo xtask verify`
- Fix any remaining references found during verification

## Out of scope

- `.claude/plans/*.md` auto-generated files
- Git history
- Repo directory name on disk
- Registry publication (crates.io, npm, Maven)
