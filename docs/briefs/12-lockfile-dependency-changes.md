# Feature Brief 12 — Lockfile-Based Dependency Change Detection

## Problem

FileScope's affected-set calculation is purely source-file-centric. When a developer
runs `npm install`, updates a dependency version, or switches branches with different
lockfiles, FileScope sees **zero changes** — because no `.ts`/`.tsx` source file was
modified. In reality, any file that imports (directly or transitively) from a changed
third-party package should be considered affected.

### Concrete scenario

```
# Developer updates lodash from 4.17.20 → 4.17.21
pnpm update lodash

# git diff shows only pnpm-lock.yaml changed
# FileScope reports: 0 affected files
# But every file that imports lodash (or imports something that re-exports lodash)
# should be in the affected set
```

This is a **false negative** — the one category of error FileScope's design constraints
explicitly prohibit (see `docs/concept.md`: "never false negatives").

---

## Scope

### In scope

- Parse lockfiles from npm (`package-lock.json`), pnpm (`pnpm-lock.yaml`), yarn
  classic (`yarn.lock`), yarn berry (`yarn.lock`), and bun (`bun.lock`)
- Detect which **external packages** changed between two lockfile states
- Map changed packages back to source files that import them (directly or transitively)
- Integrate with the existing affected-set BFS to include these files

### Out of scope

- Resolving external packages to files inside `node_modules/` (FileScope correctly
  classifies these as `External` — we keep that boundary)
- Detecting _what_ changed inside a package (semver analysis, changelog parsing)
- Automatic lockfile generation or package installation
- Cargo.lock / Rust dependency tracking (separate brief)

---

## Design

### Core concept: external package identity

Today the resolver maps bare specifiers like `lodash` or `@trpc/server` to an
`External` marker — the import graph has no edge into `node_modules/`. The key insight
is that we don't need to resolve _into_ external packages. We only need to know:

1. **Which external packages does each source file import?** (already tracked by the parser/resolver)
2. **Which external packages changed between lockfile A and lockfile B?** (new capability)

Combining (1) and (2) gives us the set of source files directly affected by dependency
changes. The existing reverse-graph BFS then computes the transitive closure.

### Architecture

```
                    ┌──────────────────┐
                    │  lockfile-differ  │  new module
                    │  (crate: graph)   │
                    └────────┬─────────┘
                             │ changed_packages: HashSet<String>
                             ▼
┌──────────┐     ┌──────────────────────┐     ┌──────────────┐
│  parser   │────▶│  ImportGraph          │────▶│  affected.rs │
│ (imports) │     │  + external_imports   │     │  (BFS)       │
└──────────┘     │    index              │     └──────────────┘
                  └──────────────────────┘
```

**Step 1 — Model external packages as `ExternalEdge` in the graph.** The graph already
has `FileEdge` for source-to-source imports. Introduce a new `ExternalEdge` type that
represents an import from a source file to an external package. External edges connect
`FileNode → ExternalNode`, and external nodes can connect to other external nodes
(representing the dependency relationships from the lockfile). External nodes never
point to `FileNode`s — the `node_modules/` boundary is preserved.

```
FileNode("src/api.ts") ──ExternalEdge──▶ ExternalNode("@trpc/server")
                                              │
                                              ▼  (from lockfile deps)
                                         ExternalNode("zod")
```

This gives the graph a unified representation: the BFS can walk both internal edges
(source → source) and external edges (source → package → transitive package) in one
pass. When an external node's composite hash changes, the BFS propagates back through
all `ExternalEdge` connections to find affected source files.

**Step 2 — Parse and diff lockfiles.** A new `lockfile` module reads two lockfile
snapshots and produces a set of changed package names. "Changed" means the package's
composite hash differs (see composite hashing section). This covers:
- Package added
- Package removed
- Package version changed
- Package integrity/hash changed (covers patched-but-same-version scenarios)
- Transitive dependency changed (captured via composite hash)

**Step 3 — Mark changed external nodes and propagate.** Before the affected-set BFS,
mark each changed package's `ExternalNode` as changed. The BFS then walks
`ExternalEdge` connections in reverse to find all source files that import (directly
or transitively through other external packages) from any changed package.

### Lockfile format support

Each lockfile format needs a parser that extracts a `HashMap<String, PackageSnapshot>`
where `PackageSnapshot` contains the package name, version, integrity hash, and
resolved dependencies.

**Port/adapter pattern:** Define a `LockfileParser` trait (port) with a single
`parse(&self, content: &str) -> Result<ParsedLockfile>` method. Each lockfile format
gets its own adapter implementing this trait. Detection and dispatch:

```rust
/// Port: lockfile parsing contract.
pub trait LockfileParser {
    /// Parses lockfile content into a structured representation.
    fn parse(&self, content: &str) -> Result<ParsedLockfile>;
}

/// Adapter selection by filename.
pub fn parser_for_path(path: &Path) -> Option<Box<dyn LockfileParser>> {
    match path.file_name()?.to_str()? {
        "package-lock.json" => Some(Box::new(NpmLockfileParser)),
        "pnpm-lock.yaml" => Some(Box::new(PnpmLockfileParser)),
        "yarn.lock" => Some(Box::new(YarnLockfileParser::detect(content))), // v1 vs berry
        "bun.lock" => Some(Box::new(BunLockfileParser)),
        _ => None,
    }
}
```

This keeps format-specific parsing isolated and makes adding new formats (e.g.,
`Cargo.lock` in a future brief) a matter of adding a new adapter.

#### npm — `package-lock.json` (v2/v3)

```json
{
  "packages": {
    "node_modules/lodash": {
      "version": "4.17.21",
      "resolved": "https://registry.npmjs.org/lodash/-/lodash-4.17.21.tgz",
      "integrity": "sha512-..."
    }
  }
}
```

- JSON format, straightforward to parse with `serde_json`
- Keyed by `node_modules/<name>` path — extract package name from path
- v1 format uses `dependencies` key instead of `packages` — support both

#### pnpm — `pnpm-lock.yaml` (v6/v9)

```yaml
packages:
  /lodash@4.17.21:
    resolution: {integrity: sha512-...}
    dev: false
```

- YAML format, parse with `serde_yaml`
- v9 uses `packages:` with `name@version` keys
- v6 uses `/<name>/<version>` key format
- Resolution object contains integrity hash

#### yarn classic — `yarn.lock` (v1)

```
lodash@^4.17.20:
  version "4.17.21"
  resolved "https://registry.yarnpkg.com/lodash/-/lodash-4.17.21.tgz#..."
  integrity sha512-...
```

- Custom format (not YAML) — needs a small dedicated parser
- Each entry: `<name>@<range>:` followed by indented fields
- Extract name from the key, version and integrity from fields

#### yarn berry — `yarn.lock` (v2+)

```yaml
"lodash@npm:^4.17.20":
  version: 4.17.21
  resolution: "lodash@npm:4.17.21"
  checksum: ...
```

- YAML format with structured keys
- Key format: `"<name>@<protocol>:<range>"`
- Distinguish from v1 by presence of `__metadata:` key at top level

#### bun — `bun.lock`

```jsonc
{
  "packages": {
    "react-dom": ["react-dom@18.3.1", "", {
      "dependencies": { "loose-envify": "^1.1.0", "scheduler": "^0.23.2" },
      "peerDependencies": { "react": "^18.3.1" }
    }, "sha512-..."]
  }
}
```

- JSONC format (JSON with comments), parse with `serde_json` after stripping comments
- Array-based value: `[resolved, registry_url, metadata_object, integrity]`
- Metadata object at position `[2]` contains `dependencies`, `peerDependencies`,
  `optionalPeers`, and `bin`

### Transitive dependency changes

A lockfile diff should detect **all** changed packages, not just direct dependencies.
If `lodash` updates and `@my-lib/utils` depends on `lodash`, the lockfile diff will
show `lodash` version changed. Any source file importing `lodash` directly is affected.
But a source file importing `@my-lib/utils` is **not** affected through this mechanism
— because `@my-lib/utils` is itself an opaque external package, and its version/hash
in the lockfile didn't change.

This is the correct behavior: if `@my-lib/utils@1.0.0` pins `lodash@4.17.20` and the
lockfile upgrades lodash to `4.17.21`, then `@my-lib/utils` will also get a different
resolved tree, and its integrity hash in the lockfile will change too. So transitive
changes are captured **through the lockfile diff itself**, not through graph traversal
of external packages.

**Key invariant:** the lockfile is the single source of truth for external dependency
identity. If two lockfiles produce the same `PackageSnapshot` for a package, that
package has not changed — regardless of what happened to its transitive deps.

### Composite dependency hashing

Registry integrity hashes (sha512 in the lockfile) cover only a package's **own
tarball contents**. They do NOT reflect the resolved versions of that package's
dependencies or peer dependencies. This means:

- If `react-dom@18.3.0` depends on `react@^18.0.0` and the lockfile upgrades `react`
  from `18.2.0` → `18.3.0`, `react-dom`'s integrity hash is unchanged — but its
  runtime behavior may differ.
- If `my-lib@1.0.0` depends on `lodash@^4.17.0` and lodash upgrades, `my-lib`'s
  integrity hash is unchanged.

**Solution:** Compute a **composite hash** for each package that covers its entire
resolved dependency subtree. The composite hash of package P is:

```
composite(P) = blake3(
    P.name + P.version + P.integrity +
    sorted([ dep_name + composite(dep) for dep in P.resolved_deps ])
)
```

This is computed bottom-up: leaf packages (no deps) hash only their own identity.
Each parent package hashes its own identity + the composite hashes of all its
resolved dependencies (regular, peer, and optional). The result is a single hash per
package that changes if **anything** in its transitive dependency tree changes.

**Algorithm:**

1. Parse the lockfile into `PackageSnapshot` values (name, version, integrity,
   resolved_deps)
2. Build a dependency DAG from the `resolved_deps` maps
3. Topological sort (leaves first)
4. Walk bottom-up, computing composite hash for each package
5. Store as `HashMap<String, PackageCompositeHash>`

**Cycle handling:** Lockfile dependency graphs can contain cycles (A depends on B,
B depends on A at different versions via peer deps). Use Tarjan's algorithm to find
SCCs, then hash all packages in an SCC together as a unit (sorted by name for
determinism).

**Dependency sources by lockfile format:**

| Format | Resolved deps recorded in lockfile? | Peer deps recorded? |
|--------|-------------------------------------|---------------------|
| pnpm | Yes — `dependencies` map per package entry | Yes — encoded in version suffix: `29.7.0(@types/node@20.19.37)` |
| npm v2/v3 | Yes — `dependencies`/`requires` per entry | Yes — `peerDependencies` + resolved by hoisting |
| yarn v1 | Yes — `dependencies` block per entry | No — read from `node_modules/<pkg>/package.json` (requires install) |
| yarn berry | Yes — `dependencies` per entry | Partial — virtual packages encode peer resolution |
| bun | Yes — deps in metadata object at array position `[2]` | Yes — `peerDependencies` in same metadata object |

For yarn v1, peer deps are not recorded in the lockfile, so the composite hash
includes regular deps only. This is a known precision gap: peer dep changes may not
propagate on yarn v1. Documented in Gap 4 below.

### Per-workspace resolution precision

Lockfile formats vary in whether they track which workspace package depends on which
version of an external package:

| Format | Per-workspace tracking | Mechanism |
|--------|----------------------|-----------|
| **pnpm** | **Yes** | `importers` section maps each workspace → its resolved deps |
| **npm v2/v3** | **No** | Flat `packages` key, no workspace scoping |
| **yarn v1** | **No** | Completely flat, single resolution per specifier |
| **yarn berry** | **Partial** | Lockfile is flat; per-workspace resolution in `.pnp.cjs` |
| **bun** | **No** | Flat structure, no workspace scoping |

**Implication for monorepos with multiple versions of the same package:**

For **pnpm**, we can build a precise map: workspace-package → external-package →
resolved-version. If `packages/server` uses `lodash@4.17.20` and `packages/client`
uses `lodash@4.17.21`, and only `4.17.21` changes, we can limit the affected set to
files under `packages/client`.

For **npm, yarn v1, bun**, the lockfile doesn't record per-workspace resolution. Two
strategies:

1. **Conservative (chosen for v1):** Treat any version change of a package as affecting
   ALL files that import it, regardless of workspace. Over-reports but no false negatives.
2. **Precise (future enhancement):** Cross-reference each workspace's `package.json`
   dependencies with the lockfile to determine which resolved version each workspace
   gets. Requires reading multiple `package.json` files and simulating the resolution
   algorithm (hoisting for npm, PnP for yarn berry).

For **yarn berry**, full precision requires reading `.pnp.cjs` alongside the lockfile.
Deferred to a future enhancement.

**Key design decision:** pnpm gets precise per-workspace resolution out of the box.
Other formats fall back to conservative whole-monorepo resolution. This is a
correctness-preserving tradeoff — over-reporting is acceptable, under-reporting is not.

### API surface

```rust
/// Represents a snapshot of one package's identity in a lockfile.
pub struct PackageSnapshot {
    /// Package name (e.g., "lodash", "@trpc/server").
    pub name: String,
    /// Resolved version string.
    pub version: String,
    /// Integrity hash (sha512-...) if available.
    pub integrity: Option<String>,
    /// Resolved dependency versions: dep_name → version.
    /// Includes regular deps, peer deps, and optional deps.
    pub resolved_deps: BTreeMap<String, String>,
}

/// Composite hash of a package's identity, computed from its own
/// version/integrity plus the transitive closure of its dependency tree.
/// Two packages with the same composite hash are semantically identical.
/// BLAKE3 hash for speed — ~10x faster than SHA-256, no SIMD setup cost.
pub struct PackageCompositeHash(pub [u8; 32]);

/// Parsed lockfile: package snapshots plus the dependency graph between them.
pub struct ParsedLockfile {
    pub packages: HashMap<String, PackageSnapshot>,
}

/// Parses a lockfile and returns the full parsed structure.
pub fn parse_lockfile(path: &Path, vfs: &dyn Vfs) -> Result<ParsedLockfile>;

/// Computes composite hashes for all packages by walking the dependency
/// graph bottom-up: leaf packages hash their own identity, and each
/// parent hashes its own identity + the composite hashes of its deps.
pub fn compute_composite_hashes(
    lockfile: &ParsedLockfile,
) -> HashMap<String, PackageCompositeHash>;

/// Computes the set of package names whose composite hash changed.
pub fn diff_lockfiles(
    old: &HashMap<String, PackageCompositeHash>,
    new: &HashMap<String, PackageCompositeHash>,
) -> HashSet<String>;

/// Extended affected-set computation that includes lockfile-based changes.
pub fn affected_with_deps(
    graph: &ImportGraph,
    changed_files: &[FileId],
    changed_packages: &HashSet<String>,
) -> AffectedSet;
```

### CLI integration

```bash
# Existing: source-only affected set
filescope affected --changed a.ts b.ts

# New: include lockfile changes
filescope affected --changed a.ts --lockfile-old pnpm-lock.yaml.old --lockfile-new pnpm-lock.yaml

# Shortcut: diff lockfile against git HEAD
filescope affected --changed a.ts --lockfile-diff pnpm-lock.yaml
```

The `--lockfile-diff` variant reads the current file from disk and the old version from
`git show HEAD:<path>`, avoiding the need to materialize two files.

---

## Tradeoffs

### 1. Granularity: package-level vs file-level

**Chosen:** Package-level. If `lodash` changes, ALL files importing `lodash` are
affected — even if only `lodash/fp` changed internally.

**Why:** We don't resolve into `node_modules/`, and lockfiles don't describe
sub-package changes. This is conservative (no false negatives) but may over-report.

**Impact:** For widely-used packages (react, lodash), a version bump marks many files
as affected. This is the correct safety behavior — the alternative (ignoring lockfile
changes) is a false negative.

### 2. Lockfile detection: auto-detect vs explicit

**Chosen:** Auto-detect lockfile format from filename, with explicit override.

**Why:** Projects have exactly one lockfile type. Auto-detection by filename is
unambiguous (`package-lock.json` ≠ `yarn.lock` ≠ `pnpm-lock.yaml` ≠ `bun.lock`).

### 3. Two-lockfile diff vs hash-only

**Chosen:** Two-lockfile diff (old vs new) rather than hashing the entire lockfile.

**Why:** Hashing the entire lockfile is too coarse — any metadata change (e.g.,
lockfile version bump, comment change) would invalidate all external imports. Parsing
to package-level snapshots and diffing gives precise change detection.

**Cost:** Parsing lockfiles adds complexity. Each format needs its own parser.

### 4. Workspace packages in lockfiles

**Tradeoff:** Lockfiles contain entries for workspace packages (e.g., `link:../utils`).
These should be **excluded** from the diff — workspace package changes are already
tracked through source file changes. Including them would double-count.

**Approach:** Filter out entries with `link:` protocol or `file:` protocol during
parsing.

### 5. Composite hash vs raw integrity comparison

**Chosen:** Compute our own composite hash per package (version + integrity + transitive
dep composite hashes) rather than comparing raw registry integrity hashes.

**Why:** Registry integrity hashes only cover the package tarball, not its resolved
dependency tree. Composite hashing propagates transitive and peer dep changes correctly.
The cost is a topological sort + hash computation per lockfile parse, but BLAKE3 makes
this near-instant even for large lockfiles (< 2000 packages typical), and it runs once
per affected-set calculation.

---

## Gaps and limitations

### Gap 1: No `node_modules/` graph traversal

FileScope treats external packages as opaque. It does not parse source files inside
`node_modules/` to discover re-export relationships between external packages.

**Mitigation:** Composite hashing (see design section) makes this a non-issue for
**dependency** relationships: if `react-dom` depends on `react` and `react` changes
version, `react-dom`'s composite hash changes too, so files importing `react-dom`
are correctly marked affected.

**Remaining gap:** If package A re-exports from package B but does NOT declare B as
a dependency (relies on hoisting or implicit availability), the composite hash won't
capture this relationship. This is an npm anti-pattern and extremely rare in practice.

### Gap 2: Lockfile must exist and be committed

This feature requires a lockfile in version control. If a project doesn't commit
lockfiles (bad practice but exists), or uses a package manager not yet supported, the
feature silently does nothing — graceful degradation, but the false negative gap
remains.

### Gap 3: Monorepo hoisting ambiguity

In hoisted `node_modules/` layouts (npm, yarn classic), multiple workspace packages may
resolve the same bare specifier to different versions via nested `node_modules/`. The
lockfile diff sees all versions, but the `external_imported_by` index maps package name
→ files without version discrimination. A version change to `lodash@4.17.21` marks ALL
files importing `lodash` as affected, even if some workspace packages are pinned to
`lodash@4.17.20` (unchanged).

**Impact:** Over-reporting (false positives), not false negatives. Acceptable under
the conservative safety model.

### Gap 4: Peer dependency tracking on yarn v1

Composite hashing includes peer deps when the lockfile format records them (pnpm, npm,
yarn berry, bun). For yarn v1, peer deps are not in the lockfile.

**Mitigation:** Read `node_modules/<pkg>/package.json` for each package to extract
`peerDependencies` declarations. Cross-reference peer dep names with the lockfile to
get their resolved versions, then include in the composite hash.

This requires `node_modules/` to exist (i.e., `yarn install` has been run). When
`node_modules/` is absent (bare clone, CI without install), fall back to regular-deps-only
composite hash — no false negatives are introduced, the peer dep precision improvement
is simply unavailable.

**Impact:** Fully closed when `node_modules/` exists. Graceful degradation otherwise.

### Gap 5: No Cargo.lock support

This brief covers Node.js ecosystem only. Rust projects using `cargo` have a similar
problem with `Cargo.lock` changes. A separate brief should address this with the same
architecture (parse lockfile → diff → inject into affected set).

### Gap 6: Yarn PnP (Plug'n'Play)

Yarn berry with PnP has no `node_modules/` directory. The lockfile serves as both
dependency manifest and resolution map. The lockfile diff approach works identically,
but the lack of `node_modules/` means there's no fallback path resolution. Since
FileScope already treats externals as opaque, this is not an issue for affected-set
calculation.

### Gap 7: Optional and platform-specific dependencies

Lockfiles contain optional deps and platform-specific packages (e.g., `@esbuild/linux-x64`).
A lockfile diff will report these as changed even if they're not installed on the current
platform. This leads to over-reporting for optional deps that no source file actually imports.

**Impact:** False positives only. Low frequency — optional deps are rarely imported directly.

---

## Verification strategy

```bash
# Unit tests: lockfile parsing for each format
cargo xtask verify --filter lockfile_parse

# Unit tests: lockfile diffing
cargo xtask verify --filter lockfile_diff

# Unit tests: affected set with dependency changes
cargo xtask verify --filter affected_with_deps

# Integration: end-to-end with real lockfiles from OSS repos
cargo xtask verify --post-plan

# Manual: run against trpc repo with simulated lodash bump
filescope affected \
  --lockfile-old fixtures/pnpm-lock-before.yaml \
  --lockfile-new fixtures/pnpm-lock-after.yaml
```

---

## Task breakdown (sketch)

Type-first decomposition:

1. **Types** — `PackageSnapshot`, `LockfileDiff`, `LockfileFormat` enum
2. **Traits** — `LockfileParser` trait with `parse()` method
3. **Parsers** — npm, pnpm, yarn v1, yarn berry, bun (one task each or batched)
4. **Diff** — `diff_lockfiles()` function
5. **Graph index** — `external_imported_by` reverse index in `ImportGraph`
6. **Affected set** — `affected_with_deps()` integrating lockfile diff
7. **CLI** — `--lockfile-old`, `--lockfile-new`, `--lockfile-diff` flags
8. **Integration tests** — fixture lockfiles, end-to-end scenarios
