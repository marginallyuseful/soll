# Rename: Soll → Soll

## Context

The project is being renamed from Soll / soll to **Soll**.

- **Company / umbrella:** marginallyuseful
- **Tool name:** Soll
- **Git remote:** already `marginallyuseful/soll`

## Naming Scheme

| Layer | Old | New |
|-------|-----|-----|
| CLI binary | `soll` | `soll` |
| Rust crates | `soll-core`, `soll-graph`, etc. | `soll-core`, `soll-graph`, etc. |
| npm scope | `@soll/*` | `@soll/*` |
| JVM group | `dev.marginallyuseful.soll` | `dev.marginallyuseful.soll` |
| JVM artifact | `soll-junit` | `soll-junit` |
| JVM class | `Soll` | `Soll` |
| Env vars | `SOLL_OSS` | `SOLL_OSS` |
| Config file | `soll.toml` | `soll.toml` |
| Cache dir | `.soll/` | `.soll/` |
| NAPI binary | `soll-napi.*.node` | `soll-napi.*.node` |
| Docs / prose | Soll | Soll |

## Approach

Big-bang rename: single branch, systematic find-and-replace across all layers, one commit per layer, verify at the end.

## Execution Plan

### Commit 1: Rust layer

- Rename all 14 crate `name` fields in Cargo.toml: `soll-*` → `soll-*`
- Rename binary: `[[bin]] name = "soll"` → `name = "soll"`
- Update all dependency references in Cargo.toml files
- Update all `use soll_*::` → `use soll_*::` in Rust source
- Update all `soll_*` identifiers, string literals, and comments in `.rs` files
- Delete `Cargo.lock` and regenerate via `cargo generate-lockfile`
- Verify: `cargo build` compiles

### Commit 2: Node.js layer

- Rename packages in package.json: `@soll/native`, `@soll/jest`, `@soll/tsc-oracle` → `@soll/*`
- Update NAPI binary filenames in `crates/napi/index.js` and `build.mjs`: `soll-napi.*.node` → `soll-napi.*.node`
- Update all import/require statements: `@soll/native` → `@soll/native`
- Update `crates/napi/index.d.ts` comments
- Update build script comments in `packages/jest/build.mjs`, `packages/tsc-oracle/build.mjs`
- Verify: `pnpm install` resolves

### Commit 3: JVM layer

- Update `build.gradle.kts`: group `dev.marginallyuseful.soll` → `dev.marginallyuseful.soll`, artifact `soll-junit` → `soll-junit`
- Rename Kotlin package: `dev.marginallyuseful.soll` → `dev.marginallyuseful.soll`
- Move directory: `kotlin/src/main/kotlin/dev/soll/` → `kotlin/src/main/kotlin/dev/marginallyuseful/soll/`
- Rename class `Soll` → `Soll` in Kotlin sources
- Update JNI function names in `crates/jni/src/lib.rs`:
  - `Java_dev_soll_Soll_*` → `Java_dev_marginallyuseful_soll_Soll_*`
- Update native library load: `System.loadLibrary("soll_jni")` → `System.loadLibrary("soll_jni")`

### Commit 4: Config and environment variables

- Rename file `soll.toml` → `soll.toml`
- Update all references to `.soll/` cache dir → `.soll/`
- Rename env var `SOLL_OSS` → `SOLL_OSS` everywhere (package.json scripts, test skip conditions, docs)
- Update `.cargo/mutants.toml` references

### Commit 5: Documentation

- Update `CLAUDE.md` title and all references
- Update `README.md`
- Update all crate/package READMEs
- Update `docs/concept.md`, `docs/tech-strategy.md`, `docs/test-strategy.md`, `docs/dev-workflow.md`, etc.
- Update design briefs in `docs/briefs/` (references only, not content rewrites)
- Rename `docs/research/soll-cloud.md` → `docs/research/soll-cloud.md`
- Update `plans/tasks.schema.json` references

### Commit 6: Final verification

- Run `cargo xtask verify`
- Fix any remaining references found during verification

## Out of scope

- `.claude/plans/*.md` auto-generated files
- Git history
- Repo directory name on disk
- Registry publication (crates.io, npm, Maven)
