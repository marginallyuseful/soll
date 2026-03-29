# Feature Brief 10 — Relative Import Resolution

## Problem

Filescope's TypeScript resolver fails to resolve a significant fraction of relative imports
(`./foo`, `../bar`) that the TypeScript compiler resolves successfully. The oracle comparison
(using `ts.resolveModuleName` as ground truth) shows 2131+ missing edges across 3 OSS repos
(trpc: 1401, react-router: 726, radix-ui: 4), with 2 additional repos blocked by unrelated
issues. This is the dominant correctness gap between filescope and tsc.

### Failure patterns from the oracle report

**Same-directory relative imports:**
```
packages/core/number/src/index.ts → packages/core/number/src/number.ts
packages/core/primitive/src/index.ts → packages/core/primitive/src/types.ts
```

**Cross-directory relative imports:**
```
examples/.experimental/next-app-dir/src/app/api/auth/[...nextauth]/route.ts → examples/.experimental/next-app-dir/src/auth.ts
examples/.experimental/next-app-dir/src/server/trpc.ts → examples/.experimental/next-app-dir/src/server/context.ts
integration/abort-signal-test.ts → integration/helpers/create-fixture.ts
```

The first pattern — `./number` resolving to `number.ts` in the same directory — is the most
fundamental case and should work with the current resolver. The fact that even these fail
points to a systematic root cause rather than an edge case.

---

## Root cause analysis

The resolver's relative import path (`crates/resolver/src/typescript.rs` lines 72-89)
works correctly for the basic case:

```rust
let base_dir = from_file.parent().unwrap_or(Path::new("."));
let resolved_base = base_dir.join(specifier);
if let Some(path) = probe_extensions(&resolved_base) { ... }
```

And `probe_extensions` (`crates/resolver/src/extension_probing.rs`) correctly probes
`.ts`, `.tsx`, `.d.ts`, and index files, plus JS-to-TS extension remapping. Unit tests
confirm this works for `./logger`, `../queries`, `./clients/github-pull-request`, etc.

**However, there are three gaps that cause failures in real-world repos:**

### Gap 1: Explicit TypeScript extensions in import specifiers

Modern TypeScript projects using `moduleResolution: "node16"` or `"nodenext"` require
explicit extensions in import specifiers:

```typescript
import { auth } from "./auth.ts";       // node16/nodenext requires this
import { Component } from "./Button.tsx"; // also valid
```

When `probe_extensions` receives `/repo/src/auth.ts` as the base path (from joining the
directory with `./auth.ts`), it:

1. Checks JS remap table — `.ts` is not a JS extension, so it falls through.
2. Tries extensionless probing — appends `.ts` to get `auth.ts.ts`, which does not exist.
3. Tries index files — looks for `auth.ts/index.ts`, which does not exist.
4. Returns `None` — **resolution fails**.

The fix is to check whether `base` already has a recognized TypeScript extension (`.ts`,
`.tsx`, `.d.ts`, `.mts`, `.cts`, `.d.mts`, `.d.cts`) and verify it exists as-is before
falling through to extensionless probing.

TypeScript's `bundler` resolution also accepts explicit `.ts` extensions, so this is not
specific to `node16` — it applies to all module resolution modes.

### Gap 2: Directory imports with `package.json` `main` field

TypeScript resolves `./utils` where `utils/` is a directory by checking:

1. `utils.ts`, `utils.tsx`, `utils.d.ts` (extension probing)
2. `utils/package.json` `main` field (e.g., `"main": "src/index.ts"`)
3. `utils/index.ts`, `utils/index.tsx` (index file fallback)

Filescope skips step 2 — it goes directly from extension probing to index files. In
monorepos where packages import sibling packages via relative paths (rather than via
workspace names), this causes resolution failures.

This is a less common pattern but appears in repos like radix-ui where internal packages
reference each other's source directories directly.

### Gap 3: Stale oracle report (partially addressed)

The oracle report at `docs/reports/2026-03-29-oracle.md` was generated before several
fixes landed on `main`:

- `b729942` — JS-to-TS extension remapping (`.js` → `.ts`, `.jsx` → `.tsx`, etc.)
- `e04b6ef` — npm/Yarn workspace discovery (previously only pnpm was supported)
- `02292be` — Resolve workspace packages to source entry points (not dist artifacts)

Many of the 2131 missing edges — particularly those caused by `.js`-extension ESM imports
and workspace package resolution to dist files — are likely already fixed. The true
remaining count from relative import failures is unknown without re-running the oracle.

**This brief focuses on gaps 1 and 2, which are the remaining structural deficiencies in
relative import resolution.**

---

## Desired outcome

```bash
# Run oracle comparison against trpc — zero missing edges for relative imports
cargo xtask check-repo \
  --url https://github.com/trpc/trpc \
  --changed-file packages/server/src/index.ts \
  --max-parse-errors 50
# → 0 missing edges (relative imports fully resolved)

# Same for react-router and radix-ui
cargo xtask check-repo \
  --url https://github.com/remix-run/react-router \
  --changed-file packages/react-router/lib/types/route-data.ts
# → 0 missing edges from relative imports
```

The resolver correctly handles all relative import specifier forms:

| Specifier form | Example | Resolution |
|---|---|---|
| Extensionless | `./auth` | `auth.ts` via probing |
| Explicit `.ts` | `./auth.ts` | `auth.ts` directly |
| Explicit `.tsx` | `./Button.tsx` | `Button.tsx` directly |
| Explicit `.js` (ESM) | `./auth.js` | `auth.ts` via JS remap (already works) |
| Directory with index | `./utils` | `utils/index.ts` (already works) |
| Directory with `package.json` | `./utils` | `utils/package.json` `main` field |
| Parent traversal | `../lib/bar` | Extension probing from parent (already works) |

---

## Architecture

### Explicit TS extension handling (`crates/resolver/src/extension_probing.rs`)

Add a check at the top of `probe_extensions` for recognized TypeScript extensions. If
`base` already ends with `.ts`, `.tsx`, `.d.ts`, `.mts`, `.cts`, `.d.mts`, or `.d.cts`,
check whether it exists as a file and return it directly:

```rust
/// TypeScript-family extensions that indicate the specifier already has
/// a concrete extension and should be checked as-is before any probing.
pub const TS_EXTENSIONS: &[&str] = &[
    ".d.mts", ".d.cts", ".d.ts",  // declaration extensions first (longer match)
    ".mts", ".cts",
    ".ts", ".tsx",
];

pub fn probe_extensions(base: &Path) -> Option<PathBuf> {
    let base_str = base.as_os_str().to_string_lossy();

    // 0. Check if base already has a TS extension and exists as-is.
    for ext in TS_EXTENSIONS {
        if base_str.ends_with(ext) && base.is_file() {
            return Some(base.to_path_buf());
        }
    }

    // 1. Check JS remap ...
    // 2. Extensionless probing ...
    // 3. Index files ...
}
```

The `TS_EXTENSIONS` list must be ordered so longer suffixes are checked before shorter
ones (`.d.ts` before `.ts`) to avoid false matches (e.g., `foo.d.ts` matching the `.ts`
check).

### Directory `package.json` main resolution (`crates/resolver/src/extension_probing.rs`)

Between index file probing and returning `None`, add a check for `package.json` in the
base directory:

```rust
// 3. Try index files inside the base path as a directory.
for index in INDEX_FILES {
    let candidate = base.join(index);
    if candidate.is_file() {
        return Some(candidate);
    }
}

// 4. Try package.json main field in the base directory.
let pkg_json = base.join("package.json");
if pkg_json.is_file() {
    if let Ok(pkg) = PackageJson::from_path(&pkg_json) {
        if let Some(entry) = pkg.entry_point() {
            let candidate = base.join(entry);
            // Recursively probe the entry point (it may itself be extensionless).
            if candidate.is_file() {
                return Some(candidate);
            }
            return probe_extensions(&candidate);
        }
    }
}

None
```

This introduces a dependency from `extension_probing` on `types::PackageJson`. To keep
the module boundary clean, the `package.json` lookup can be extracted into a separate
helper or the resolution can be moved up into `TypeScriptResolver::resolve` where the
`PackageJson` type is already in scope.

---

## File manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/resolver/src/extension_probing.rs` | update | Add TS extension passthrough and directory `package.json` `main` lookup |
| `crates/resolver/tests/extension_probing_tests.rs` | update | Add tests for explicit `.ts`/`.tsx` extensions, directory `package.json` |
| `crates/resolver/tests/typescript_resolver_tests.rs` | update | Add integration-level tests for explicit extension specifiers |

---

## Task breakdown

### REL-001 — Handle explicit TypeScript extensions in `probe_extensions`

**Deliverable:** Updated `probe_extensions` in `extension_probing.rs` that recognizes
when `base` already has a `.ts`, `.tsx`, `.d.ts`, `.mts`, `.cts`, `.d.mts`, or `.d.cts`
extension and checks the file directly before falling through to extensionless probing.

**Test filter:** `extension_probing_explicit`
**Context files:** `crates/resolver/src/extension_probing.rs`, this brief

**Smart criteria:**
- `probe_extensions(Path::new("/tmp/dir/auth.ts"))` returns `Some(auth.ts)` when the file exists
- `probe_extensions(Path::new("/tmp/dir/Button.tsx"))` returns `Some(Button.tsx)` when the file exists
- `probe_extensions(Path::new("/tmp/dir/types.d.ts"))` returns `Some(types.d.ts)` when the file exists
- `probe_extensions(Path::new("/tmp/dir/missing.ts"))` returns `None` when the file does not exist
- Longer extensions like `.d.ts` are checked before `.ts` to avoid `foo.d.ts` being matched as extensionless + `.ts`
- All existing tests continue to pass (no behavioral change for extensionless or JS-remapped specifiers)

---

### REL-002 — Handle directory imports with `package.json` `main`

**Deliverable:** When `probe_extensions` exhausts extension probing and index files, it
checks for `package.json` in the base directory and resolves through the `main` field.

**Test filter:** `extension_probing_pkg_main`
**Context files:** `crates/resolver/src/extension_probing.rs`, `crates/resolver/src/types.rs`, this brief

**Smart criteria:**
- A directory import `./utils` where `utils/package.json` has `"main": "src/index.ts"` resolves to `utils/src/index.ts`
- A directory import `./utils` where `utils/package.json` has `"main": "lib/utils"` resolves to `utils/lib/utils.ts` (extensionless main is probed)
- Index file resolution still takes priority over `package.json` main (index files are the more common convention)
- Missing or malformed `package.json` does not cause a panic or error — falls through to `None`
- All existing tests continue to pass

---

### REL-003 — End-to-end resolver tests for explicit extensions

**Deliverable:** `TypeScriptResolver`-level tests in `typescript_resolver_tests.rs`
confirming that the full resolve pipeline handles explicit-extension relative imports.

**Test filter:** `typescript_resolver_explicit`
**Context files:** `crates/resolver/src/typescript.rs`, `crates/resolver/tests/typescript_resolver_tests.rs`, this brief

**Smart criteria:**
- `import "./auth.ts"` from a sibling file resolves to `Source { path: auth.ts }`
- `import "./Button.tsx"` from a sibling file resolves to `Source { path: Button.tsx }`
- `import "../lib/utils.ts"` with parent traversal resolves correctly
- The resolved `FileId` matches what would be produced by `intern_path` on the target file
- Path normalization produces a clean path without `.` or `..` components

---

## Verification

```bash
# 1. Unit tests for new extension probing behavior
cargo xtask verify --filter extension_probing_explicit
cargo xtask verify --filter extension_probing_pkg_main

# 2. Resolver integration tests
cargo xtask verify --filter typescript_resolver_explicit

# 3. Full pipeline (no regressions)
cargo xtask verify

# 4. OSS oracle comparison (post-plan verification)
cargo xtask check-repo \
  --url https://github.com/radix-ui/primitives \
  --changed-file packages/core/number/src/number.ts \
  --min-packages 30 --max-parse-errors 10
# → The 4 missing relative edges from the oracle report are now resolved
```

---

## Success criteria

1. **Oracle parity for relative imports:** All relative imports (specifiers starting with
   `./` or `../`) that `ts.resolveModuleName` resolves successfully are also resolved by
   filescope. Zero missing edges in the "relative import" category across all tested repos.

2. **No regressions:** All existing resolver tests pass. The JS-to-TS remapping,
   workspace package resolution, and external package classification are unaffected.

3. **Measurable improvement:** Re-running the oracle comparison against trpc, react-router,
   and radix-ui shows a significant reduction in missing edges (exact target depends on
   how many of the original 2131 were relative-import-specific vs. other issues).

---

## Risks and edge cases

1. **Performance of `is_file()` calls:** Adding a TS extension check at the top of
   `probe_extensions` adds up to 7 `is_file()` syscalls per specifier in the worst case.
   Since the check short-circuits on the first match and most specifiers do NOT have
   explicit extensions, the expected overhead is near-zero. Monitor with the performance
   step in the standard suite.

2. **Ambiguous `.ts` suffix:** A file named `foo.config.ts` with specifier `./foo.config`
   would currently be resolved by extensionless probing (appending `.ts`). With the new
   TS extension check, `./foo.config.ts` would also work. There is no ambiguity — both
   paths produce the same result.

3. **`package.json` `main` pointing to dist artifacts:** A directory's `package.json` may
   have `"main": "dist/index.js"` which would resolve to a dist file. The `entry_point()`
   method already prefers `main` over `exports`. If the `main` field points to a `.js`
   file, the JS-to-TS remapping in `probe_extensions` will attempt to find the `.ts`
   source. If no source exists, resolution falls through to `None` — this is the correct
   conservative behavior.

4. **Circular `package.json` main resolution:** A `package.json` `main` field could
   theoretically point to another directory with its own `package.json`. The proposed
   implementation does a single level of `probe_extensions` recursion, not unbounded
   traversal. This matches TypeScript's behavior.

5. **`.d.ts` vs `.ts` priority:** The TS extension check list must order `.d.ts` before
   `.ts` to handle the (rare) case where both `foo.d.ts` and `foo.ts` exist and the
   specifier is `./foo.d.ts`. Without correct ordering, the `.ts` suffix match could
   interfere. The proposed `TS_EXTENSIONS` list handles this by checking longer suffixes
   first.

---

## Out of scope

- **tsconfig `paths` / `baseUrl` resolution** — These affect bare specifier resolution,
  not relative imports. Tracked separately.
- **tsconfig `rootDirs`** — Allows merging multiple source directories into a virtual root
  for relative import resolution. Rare in practice; defer to a separate brief if oracle
  comparison reveals it as a source of missing edges.
- **`package.json` `exports` subpath resolution for relative-like specifiers** — e.g.,
  `#internal/utils` (Node.js imports field). These are not `./`/`../` prefixed and are
  handled by a different resolution path.
- **Symlink resolution** — `probe_extensions` uses `is_file()` which follows symlinks.
  This is correct behavior and does not need changes.
- **Non-TypeScript file imports** — e.g., `import './styles.css'`. These are already
  tracked as unresolved imports (correct behavior for the static graph).
