# Forbidden Provisions Policy (`package-overrides` + `soll check`)

> **Status:** Draft for review. Once approved, this becomes the input to the writing-plans skill.

## Goal

Let a repository declare that certain soll resolver **provisions** are *not permitted*, and have soll fail when it detects that the project requires one of them. The first concrete rule: ban `resolutions` / `overrides` / `pnpm.overrides` in workspace `package.json` files. The mechanism is general — any provision can be marked forbidden.

This is soll's home for the structural-rule R9 from `docs/superpowers/specs/2026-04-30-frontend-constraints-design.md`. R9 becomes a single line in `soll.toml`: `package-overrides = "forbidden"`.

The work also closes a latent inconsistency: `package.json` is currently parsed ad-hoc in three call sites, despite soll having a well-established **data-file fact collector** mechanism that every other config file (`bunfig.toml`, `jest.config.json`, `tsconfig.json`, `vite.config.*`, etc.) already uses. We bring `package.json` into the same pipeline.

## Background

### Provisions

Soll classifies resolver capabilities as **provisions** (`file-relative`, `tsconfig-paths`, `workspaces`, `package-manager`, `package-imports`, `barrels`, etc.). The `soll diagnose` command builds the graph with every provision enabled and uses reducer-win attribution to infer which provisions a project actually requires.

### Facts pipeline (the existing precedent)

Soll's structure is **discovery → parse → facts → reducers → graph**. The facts crate (`crates/facts/`) has a first-class **data-file collector** mechanism: a collector declares a `data_file_filter` glob and a `collect()` method that receives `AstContext::Json { value: &serde_json::Value }`. The pipeline handles parsing, caching the resulting `FileFact` as a `CachedFileFact` (content-hash keyed, persistent across processes), and exposing it via `FactsMap` to reducers.

Existing data-file collectors using this pattern: `bun_config`, `jest_config`, `vitest_config`, `vite_config`, `playwright_config`, `tsconfig_dep`.

### The `package.json` anomaly

`package.json` predates the data-file collector mechanism and is parsed ad-hoc in three sites:

| Site | Field needed | How it parses |
|---|---|---|
| `crates/resolver/src/package_json_discovery.rs` | `workspaces` | `vfs.read_to_string` + `serde_json::from_str`, then plucks the field |
| `crates/lockfile/src/composite.rs` | `peerDependencies` | same pattern, different field |
| `crates/graph/src/reducer/builtins/package_imports.rs` | full `PackageJson`, with a per-reducer `HashMap<PathBuf, Option<Arc<PackageJson>>>` in `ReducerCache` because no shared cache exists | works around the absence of a shared cache |

`PackageJson::from_path` in `crates/resolver/src/types.rs` is the closest thing to a canonical parser, but it lives in the wrong crate (resolver, below which lockfile sits) and reads from disk on every call. Unchanged manifests get re-parsed on every fresh `soll` invocation even though `crates/store/` already has a content-hash-keyed persistent KV.

## Design overview

Four coordinated changes:

1. **Tri-state provisions.** `Provision = "enabled" | "disabled" | "forbidden"` in `[resolve]` / `[analysis]`. Hard cutover from `bool`.
2. **`package.json` as a data-file fact.** New `PackageJsonCollector` in `crates/facts/src/custom/`, following the established pattern. `PackageJson` struct moves to `crates/core/` so both the collector and reducer consumers can reach it. All three ad-hoc parsers replaced by `FactsMap` lookups.
3. **`package-overrides` provision.** New resolver reducer reads the `PackageJson` fact, claims wins on imports covered by an override, annotates the edge.
4. **`[policy]` config + `soll check`.** New top-level subcommand reads policy + `PackageJson` facts and emits structured errors for forbidden provisions.

Each block is independently shippable.

## Tri-state provisions

### Schema

```toml
[resolve]
file-relative      = "enabled"
tsconfig-paths     = "enabled"
workspaces         = "enabled"
package-manager    = "enabled"
package-imports    = "enabled"
package-overrides  = "forbidden"

[analysis]
barrels            = "enabled"
rust-test-filters  = "disabled"
bundler            = "disabled"
browser-test       = "disabled"
```

`Provision` is a new three-variant enum (`Enabled`, `Disabled`, `Forbidden`) serde-deserialised from the lowercase string. **No `bool` compat layer.** Every existing `soll.toml` in the repo is updated as part of this work.

### Semantics

| Variant | Reducer runs? | Counts as violation if detected? |
|---|---|---|
| `disabled` | No | No |
| `enabled` | Yes | No |
| `forbidden` | Yes (so detection fires) | Yes |

Internally the runtime model is `(active: bool, forbidden: bool)`; the tri-state is a config-surface refinement. `core_only()` sets every provision to `Disabled`; `all_provisions()` sets every provision to `Enabled`.

### Validation

- `Provision` is the only accepted shape; passing `true` or `false` fails deserialization with a clear error pointing at the field. No silent coercion.
- A run-time invariant check rejects `core_only` configs that still contain `Forbidden` entries (nonsensical: forbidden requires active detection).
- `SollConfig::content_hash` covers the new enum via the existing serde-canonical TOML hash.

## `package.json` as a data-file fact

### `PackageJson` struct in `crates/core/`

Move `PackageJson` + `ExportsField` + parse helpers from `crates/resolver/src/types.rs` to a new `crates/core/src/package_json.rs`. Justification:

- `crates/facts/` (which hosts collectors) depends on `crates/core/` and does not depend on `crates/resolver/`. The collector needs to construct the typed struct; the type must live somewhere `facts` can reach.
- `crates/lockfile/` also depends on `core` (not on resolver). It needs the type too.
- `crates/core/` already holds shared types (`FileId`, `RootRelativePath`, `Annotations`, `Vfs`, `FileCategory`). One more belongs there.

Promotion to a dedicated `crates/package-json/` crate is deferred — `core` is the right home until the struct outgrows it.

### New fields

```rust
pub struct PackageJson {
    // existing
    pub name:              Option<String>,
    pub main:              Option<String>,
    pub types:             Option<String>,
    pub exports:           Option<ExportsField>,
    pub imports:           Option<ExportsField>,
    pub dependencies:      HashMap<String, String>,
    pub dev_dependencies:  HashMap<String, String>,
    // new
    pub workspaces:        Option<Workspaces>,
    pub peer_dependencies: HashMap<String, String>,
    pub resolutions:       HashMap<String, String>,
    pub overrides:         HashMap<String, String>,
    pub pnpm_overrides:    HashMap<String, String>,
}

pub enum Workspaces {
    Array(Vec<String>),                 // ["packages/*", "apps/*"]
    Object { packages: Vec<String> },   // { "packages": ["packages/*"] }
}
```

Override keys may be glob-shaped (`"**/foo/bar"`); values are raw version-range strings. No interpretation at parse time.

### `PackageJsonCollector`

New collector under `crates/facts/src/custom/package_json.rs`, structured identically to `bun_config` / `jest_config`:

```rust
pub struct PackageJsonCollector {
    data_file_filter: FileFilter,
}

impl PackageJsonCollector {
    pub fn new() -> Self {
        Self {
            // node_modules and dist excluded by the workspace-scoped facts pipeline;
            // the glob just selects files of interest.
            data_file_filter: FileFilter::Glob(vec!["**/package.json".to_owned()]),
        }
    }
}

impl FactCollector for PackageJsonCollector {
    fn data_file_filter(&self) -> Option<&FileFilter> { Some(&self.data_file_filter) }

    fn collect(&self, ctx: &CollectorContext, ast: &AstContext<'_>, ...) -> CollectorOutput {
        let value = match ast {
            AstContext::Json { value } => value,
            _ => return CollectorOutput::default(),
        };
        let pkg = PackageJson::from_json_value(value);  // pure, no I/O
        let mut output = CollectorOutput::default();
        output.annotations.insert(PACKAGE_JSON_KEY, pkg.into_annotation());
        output
    }
}
```

The annotation key + type tag (`AnnotationKey::new("package_json", TypeTag::PackageJson)`) registers in the existing annotations machinery alongside `bun_config`, `jest_config`, etc. Caching is automatic — collector outputs are part of `FileFact` → `CachedFileFact` → KV store.

### Discovery

The facts pipeline already includes data files declared by collector filters in its discovered set. No discovery changes needed beyond registering the new collector.

In-scope `package.json` files for the workspace are the root + workspace packages (everything the existing workspace-manifest walk produces). `node_modules/**/package.json` is excluded by the workspace scope used by the facts pipeline; the lockfile composite hasher, which *does* read `node_modules` manifests, runs outside the workspace scope (see "lockfile" below).

### Conditional registration: pay only for what you use

`PackageJsonCollector` is **not unconditionally registered**. It joins the default registry only when at least one active consumer needs `PackageJson`. The activation predicate:

```rust
fn needs_package_json(config: &SollConfig) -> bool {
    config.resolve.workspaces.is_active()
        || config.resolve.package_manager.is_active()
        || config.resolve.package_imports.is_active()
        || config.resolve.package_overrides.is_active()
}
```

`Provision::is_active()` is the runtime rollup of the tri-state — `true` for `Enabled` and `Forbidden`, `false` for `Disabled`. If every consumer provision is `Disabled` (e.g. `core_only`), the collector is not registered, the facts pipeline does not parse any `package.json`, and the per-manifest work is exactly zero.

For `soll check`: the policy mechanism is a consumer of the `package-overrides` provision. `package-overrides = "forbidden"` makes the provision active → collector registers → manifests get parsed → policy check has data. If no resolve-provision is `Forbidden` or `Enabled`, `soll check` has nothing to check and correctly does no work.

This matches the existing pattern for implicit collectors (e.g., the `tsconfig_dep` collector that lives under the `tsconfig-paths` provision).

### Consumers — they all read from `FactsMap`

Every consumer that today calls `PackageJson::from_path` or rolls its own `serde_json::from_str` reads the typed annotation from `FactsMap`:

```rust
let pkg: &PackageJson = facts
    .get(manifest_file_id)
    .and_then(|f| f.annotations.get::<PackageJson>(PACKAGE_JSON_KEY))?;
```

Consumers updated:
- `crates/resolver/src/package_json_discovery.rs` — workspace discovery.
- `crates/resolver/src/workspace_util.rs` — workspace package metadata.
- `crates/resolver/src/typescript.rs` — `exports` map lookup.
- `crates/graph/src/reducer/builtins/package_imports.rs` — subpath imports reducer.
- `crates/graph/src/reducer/builtins/package_manager.rs` — package-manager provision.
- New: the `package-overrides` reducer.
- New: `soll check`.

### `PackageJson::from_path` shrinks or disappears

With every production caller reading from `FactsMap`, `from_path` has no consumers in the build pipeline. It either:

- **(a)** Disappears outright. Tests construct `PackageJson` via `PackageJson::from_json_value(serde_json::json!({...}))` directly or via fact-collector unit tests.
- **(b)** Stays as a thin wrapper around `from_json_value` for one-off CLI utility code (e.g., `soll diagnose` if it ever needs a manifest outside the facts pipeline).

Default: **(a)**. We'll discover during implementation whether any caller genuinely needs a non-facts path; if so we add (b) at that point.

### Lockfile composite hasher special case

`crates/lockfile/src/composite.rs` reads `node_modules/<pkg>/package.json` to find `peerDependencies` of installed packages. These are **not workspace files** and are not part of the facts pipeline's workspace scope.

Two options:

- **(i)** Extend the facts pipeline scope to include `node_modules/*/package.json` during composite-hash runs. Heavy, leaks workspace boundaries.
- **(ii)** Reuse `PackageJson::from_json_value` directly for these one-off `node_modules` reads. They're keyed by lockfile content rather than per-file changes, so caching them in the facts store would mostly waste space.

Default: **(ii)**. The composite hasher continues to read `node_modules` manifests synchronously, but it calls the unified `PackageJson::from_json_value` (parsing `serde_json::Value` into the typed struct) instead of plucking fields off raw JSON. One parser implementation, even if not one cache layer. This is the only call site that needs the synchronous path; it's the reason `from_json_value` is public.

## New provision: `package-overrides`

### Resolver reducer

A new reducer in `crates/resolver/src/` participates in normal graph builds whenever `package-overrides` is `Enabled` or `Forbidden`. For each specifier:

1. Walks from the importing file to the nearest workspace `package.json`.
2. Reads its `PackageJson` fact from `FactsMap`.
3. If the specifier matches an override key (yarn-style nested keys handled as simple globs), the reducer **claims** the resolution and annotates the resulting edge with the override origin.

The resolved file path is unchanged — `node_modules` walking still produces the same edge. The override claims attribution and adds an annotation. This is what gives `soll diagnose` the signal that `package-overrides` is required, and what makes `soll inspect` show the override on the edge.

### Edge annotation

```json
"annotations": {
  "package-overrides": {
    "source": "package.json",
    "key":    "lodash",
    "target": "4.17.21"
  }
}
```

### Why a reducer if `soll check` doesn't use it

The reducer earns its keep on the *other* commands. `affected`, `inspect`, and `diagnose` need attribution for richer output, accurate diagnose recommendations, and edge annotations. `soll check` skips the reducer because the `PackageJson` fact alone answers the policy question — no graph or attribution needed.

## CLI surface: `soll check`

Top-level `soll check` (no plugin argument) is the policy check.

### Behaviour

1. Loads `soll.toml`. Collects the set of provisions in `Forbidden` state.
2. Runs the facts pipeline scoped to workspace `package.json` files only. The `PackageJsonCollector` produces facts; the cache hits on unchanged manifests.
3. For each forbidden provision, walks the relevant `PackageJson` fields and emits one `CliError` per site:
   - `code: "FORBIDDEN_PROVISION"`
   - `message: "package.json declares forbidden field 'resolutions' (provision: package-overrides)"`
   - `file`, `line`, `column` — resolved by a one-off key locator (see below).
   - `help: "remove the resolutions block, or allowlist this file in [[policy.allow]] of soll.toml"`
4. Allowlisted sites (see `[policy]` below) are suppressed silently.
5. Exit code: `0` on no violations; `1` on any violation. No `--strict` flag — `soll check` is the strict mode by definition.

**No graph build.** `soll check`'s data dependency is the facts pipeline scoped to manifests. On a warm cache it's tens of milliseconds.

### Line/column for error reporting

`serde_json::Value` discards span info. Threading a span-aware parser through the collector would burden every existing data-file collector for a feature only `soll check` cares about. Instead, when `soll check` is about to emit a violation, a small hand-rolled key locator re-reads the offending file and finds the line/column of the JSON key (`"resolutions":`, etc.). Runs only on the violation path; zero overhead in the green case.

### Backward compatibility

Existing `soll check <plugin> --strict` is unchanged. The no-plugin invocation today errors with "missing plugin name"; that surface becomes the new policy-check entry point.

### Relationship to `soll diagnose`

- `diagnose` *recommends* config from observed signals (graph + attribution).
- `check` *enforces* the policy declared in `soll.toml`.

Diagnose is unchanged by this work but starts reporting `package-overrides` as required wherever its reducer fires.

## Escape hatches: `[policy]`

```toml
[[policy.allow]]
rule   = "package-overrides"
file   = "packages/legacy/package.json"
reason = "vendored upstream override; tracked in ISSUE-123"
```

- `policy.allow` entries require `rule`, `file` (root-relative), and a non-empty `reason`.
- `[policy]` exists only for escape hatches. The `forbidden` state lives in `[resolve]` / `[analysis]` (one place per provision).
- `deny_unknown_fields` on the new struct.

File-level only in v1. Line-level annotations (`// soll-allow:...`) deferred — `package.json` has no comments, removing the v1 motivation.

## Code to delete and interfaces to clean up

This work removes more code than it adds. Tracked here so reviewers can verify the deletions land.

### Deletions

| File | What | Why |
|---|---|---|
| `crates/resolver/src/package_json_discovery.rs` | `extract_workspace_patterns` helper (~20 LOC) | Replaced by `pkg.workspaces` field access |
| `crates/resolver/src/package_json_discovery.rs` | The `vfs.read_to_string` + `serde_json::from_str` block in `discover()` (~15 LOC) | Replaced by `FactsMap` lookup |
| `crates/resolver/src/package_json_discovery.rs` | `ErrorCode::WorkspaceDiscoveryFailed` arms for "failed to read" and "invalid JSON" | Both subsumed by the diagnostics surfaced by the facts pipeline |
| `crates/lockfile/src/composite.rs` | The `manifest.get("peerDependencies")` ad-hoc field plucking (~15 LOC) | Replaced by `pkg.peer_dependencies` field access on a `PackageJson` parsed via `from_json_value` |
| `crates/graph/src/reducer/builtins/package_imports.rs` | `type PackageJsonCache = HashMap<PathBuf, Option<Arc<PackageJson>>>` and all `pkg_cache.get` / `pkg_cache.insert` plumbing in `resolve_with_cache` (~30 LOC) | Subsumed by `FactsMap` |
| `crates/graph/src/reducer/builtins/package_imports.rs` | `resolve_with_cache` helper itself | Collapses into `resolve` once the cache parameter is gone |
| `crates/graph/src/reducer/builtins/package_imports.rs` | `ctx.reducer_cache.get::<PackageJsonCache>()` / `ctx.reducer_cache.insert(pkg_cache)` clone-and-write pattern + `cache_scope()` method on this reducer | No longer needed; `ReducerCache` itself stays (used by other reducers) |
| `crates/resolver/src/types.rs` | The whole `PackageJson` + `ExportsField` + parse helpers section | Moved to `crates/core/src/package_json.rs` |
| `crates/resolver/src/types.rs::PackageJson::from_path` | Method itself (production callers all go through `FactsMap`) | One synchronous helper, `from_json_value`, replaces it for the lockfile composite hasher |

Approximate total: ~120 lines deleted across the unification, against ~80 lines added for the collector, new struct fields, and `Workspaces` enum.

### Interface cleanups

- **`PackageJson` API.** `from_path(&Path, &dyn Vfs) -> Result<Self, Diagnostic>` is removed. Replaced by `from_json_value(&serde_json::Value) -> Self` (pure, no I/O, no diagnostics; malformed inputs produce a `PackageJson` with `None` / empty fields, mirroring serde-style permissive parsing). Diagnostics for malformed JSON now come from the facts pipeline itself (which already handles them for every data file) and from `from_json_value`'s caller surface where applicable.

- **Annotation-typed access.** A small typed helper on `FactsMap`-adjacent code: `fn package_json(facts: &FactsMap, id: FileId) -> Option<&PackageJson>` so call sites don't repeat the `annotations.get::<PackageJson>(PACKAGE_JSON_KEY)` boilerplate. Lives next to `PackageJson` in `crates/core/`.

- **`PackageImportsReducer` no longer needs `cache_scope()`.** The method exists today purely to declare which slot of `ReducerCache` this reducer owns. With facts as the cache, the reducer has no `ReducerCache` slot. The trait method either becomes optional (default `None`) on the reducer trait, or this reducer returns a sentinel — decided during implementation based on how it's read.

- **`package_json_discovery.rs` shrinks dramatically.** Once `extract_workspace_patterns` and the ad-hoc parse are gone, the file is mostly `expand_workspace_globs` glue. Worth considering whether `PackageJsonWorkspaceDiscovery` collapses into a thin function in `workspace_util.rs` instead of being its own file. Decided during implementation.

- **Diagnostic codes.** `ErrorCode::MalformedPackageJson` is removed; the facts pipeline already surfaces JSON parse errors as `MalformedJsonDataFile` (or equivalent) for every data file uniformly. `ErrorCode::WorkspaceDiscoveryFailed` narrows to "the workspaces field is missing or malformed-shaped" only.

### What does *not* get touched

- `ReducerCache` itself stays — used by `vitest_alias`, `package_manager`, and other reducers.
- The `crates/store/` blob store, `CachedFileFact` shape, content-hash machinery — all reused unchanged. We add no new cache type. `package.json` flows through the same path as `bun_config`, `jest_config`, etc.
- `AstContext::Json`, `FileFilter`, `data_file_filter`, `CollectorOutput` — all reused unchanged.
- `ExportsField` parsing logic — moves with `PackageJson` but is unchanged.

## Error model

Errors flow through the existing `CliResponse` envelope. Multiple violations produce multiple `errors[]` entries, sorted by `file` then `line`. `soll check` exits `1` whenever `errors` is non-empty; `ok: true` because the command itself succeeded (the violations are data, not a soll bug).

## Testing

- **Unit** (`PackageJson::from_json_value`): fixtures for each new field — yarn `resolutions`, npm/pnpm `overrides`, `pnpm.overrides`, `peerDependencies`, both `workspaces` forms, glob keys. Assert parsed fields contain expected entries.
- **Unit** (collector): standard data-file collector tests modelled on `bun_config_collector_tests`. Fixture manifests in, annotation out, with cache-hit assertions.
- **Unit** (conditional registration): assert `PackageJsonCollector` is absent from the registry under `core_only` and present when any consumer provision is `Enabled` or `Forbidden`. Assert `package-overrides = "forbidden"` alone is sufficient to activate the collector even when every other resolve-provision is `Disabled`.
- **Unit** (config): tri-state deserialization rejects `bool`, accepts all three string variants, rejects unknown strings. `core_only` config with `Forbidden` entry fails the invariant check.
- **Unit** (key locator): given a manifest and a key name, returns the correct line/column.
- **Unit** (reducer): given a `PackageJson` fact with overrides, the reducer claims the right specifiers and annotates the edge correctly.
- **Integration** (`crates/integration-tests/`):
  - Fixture workspace with one offending manifest; assert `soll check` emits the expected `CliError` and exits `1`.
  - Same fixture with a matching `[[policy.allow]]` entry; assert exit `0` and no errors emitted.
  - Default `soll.toml` (provision not forbidden): assert exit `0` even with overrides present.
  - Two consecutive `soll check` runs: instrument the collector to assert zero parses on the second run.
- **Snapshot**: `soll inspect` snapshot showing the `package-overrides` edge annotation.

## Migration

The branch lands as a sequence of independently-shippable commits matching the design overview:

1. **Tri-state schema.** Mechanical rewrite of any existing `soll.toml` `bool` values to `"enabled"` / `"disabled"`. `cargo xtask verify` green.
2. **Move `PackageJson` to `crates/core/`.** Pure relocation, no behaviour change. All `use` paths updated. `from_path` still present at this point.
3. **Add new fields** (`workspaces`, `peer_dependencies`, `resolutions`, `overrides`, `pnpm_overrides`). Tests for parsing each. Introduce `from_json_value` alongside `from_path`.
4. **Land `PackageJsonCollector`.** New collector under `crates/facts/src/custom/`. Registered in the default registry **conditionally** via `needs_package_json(config)` so `core_only` runs don't parse manifests. `soll diagnose` already shows the new annotation surface in fact dumps when consumers are active.
5. **Migrate consumers off `from_path`.** Rewrite `package_json_discovery.rs`, `workspace_util.rs`, `typescript.rs`, `package_imports.rs`, `package_manager.rs`, and the lockfile composite hasher (composite uses `from_json_value` synchronously; everything else reads from `FactsMap`). Delete `from_path`. Delete the local `PackageJsonCache`.
6. **`package-overrides` provision + reducer.** `soll diagnose` starts reporting it informationally when overrides are present.
7. **`[policy]` config + `soll check`** with the on-demand key locator. Add a `soll check` step to the JS lane of `cargo xtask verify`.
8. **Flip `package-overrides = "forbidden"`** in this repo's `soll.toml`. Remove or allowlist any flagged manifests.

Steps 1–5 carry their own correctness win even without the policy work and could land independently.

## Acceptance

- `Provision` enum + tri-state TOML schema across `ResolveConfig` and `AnalysisConfig`. No `bool` accepted.
- `PackageJson` in `crates/core/src/package_json.rs`, with all new fields. `from_path` deleted; `from_json_value` is the synchronous constructor.
- `PackageJsonCollector` in `crates/facts/src/custom/`, registered in the default collector registry **conditionally** via `needs_package_json(config)`.
- All three ad-hoc parsers deleted. All production consumers read from `FactsMap`.
- `PackageImportsReducer`'s local `PackageJsonCache` deleted.
- `package-overrides` provision wired through `KNOWN_PROVISIONS`, `enable_provision`, `core_only`, `all_provisions`, plus the resolver reducer.
- On-demand JSON key locator for translating field names to line/column at error-emission time.
- `[policy]` section parsed, validated (`deny_unknown_fields`), and content-hashed into `SollConfig::content_hash`.
- `soll check` (no plugin) implemented per §"CLI surface"; existing `soll check <plugin>` unchanged.
- Documentation: short section in `crates/cli/README.md` covering tri-state provisions, `[policy]`, and `soll check`. README in `crates/core/` updated to mention `PackageJson`.
- Integration test fixtures per §"Testing". Cache-hit instrumentation test included.
- `cargo xtask verify` green.

## Out of scope

- pnpm catalog protocol.
- Line-level escape hatches (`// soll-allow:...`).
- Banning manifest fields beyond override-shaped ones (e.g., `engines`, `scripts.*`). Additions to `PackageJson` + future provisions; separate design.
- Banning provisions other than `package-overrides`. The mechanism supports it once another provision has manifest-shaped detection; future work.
- Promotion of `PackageJson` to its own `crates/package-json/` crate.
- Caching `node_modules` manifests in the facts store (composite hasher reads them synchronously).

## Resolved decisions

- **`Provision::is_active()`** is the runtime rollup name (`true` for `Enabled` and `Forbidden`).
- **Yarn nested-key globs (`"**/foo/bar"`)** — simple glob match, no escape semantics.
- **Key locator** — hand-rolled top-level `"<key>":` scan (~30 LOC), sufficient for unique top-level keys (`resolutions`, `overrides`, `pnpm.overrides`).
- **`PACKAGE_JSON_KEY` + `TypeTag::PackageJson`** — lives in the annotations registry in `crates/core/`, alongside the existing tags.
