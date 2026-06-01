# Forbidden Provisions Policy (`package-overrides` + `soll check`)

> **Status:** Draft for review. Once approved, this becomes the input to the writing-plans skill.
>
> **Depends on:** `2026-05-30-package-json-as-fact-design.md`. That spec moves `PackageJson` to `crates/core/`, lands `PackageJsonCollector`, and migrates every existing ad-hoc parser to read from `FactsMap`. This spec assumes that work is in place.

## Goal

Let a repository declare that certain soll resolver **provisions** are *not permitted*, and have soll fail when it detects that the project requires one of them. The first concrete rule: ban `resolutions` / `overrides` / `pnpm.overrides` in workspace `package.json` files. The mechanism is general — any provision can be marked forbidden.

This is soll's home for the structural-rule R9 from `docs/superpowers/specs/2026-04-30-frontend-constraints-design.md`. R9 becomes a single line in `soll.toml`: `package-overrides = "forbidden"`.

## Background

Soll classifies resolver capabilities as **provisions** (`file-relative`, `tsconfig-paths`, `workspaces`, `package-manager`, `package-imports`, `barrels`, etc.). The `soll diagnose` command builds the graph with every provision enabled and uses reducer-win attribution to infer which provisions a project actually requires.

The precursor spec (`2026-05-30-package-json-as-fact-design.md`) brought `package.json` into the data-file fact collector pipeline. `PackageJson` lives in `crates/core/`, parsed once per content hash via `PackageJsonCollector`, available to every consumer via `FactsMap`. This spec extends that foundation with override-related fields, a new provision, and the policy enforcement layer.

## Design overview

Three coordinated changes:

1. **Tri-state provisions.** `Provision = "enabled" | "disabled" | "forbidden"` in `[resolve]` / `[analysis]`. Hard cutover from `bool`.
2. **`package-overrides` provision.** Add `resolutions`, `overrides`, `pnpm_overrides` fields to `PackageJson` (in `crates/core/`). New resolver reducer reads them from `FactsMap`, claims wins on imports covered by an override, annotates the edge. Extend the precursor's `needs_package_json` predicate to include the new provision.
3. **`[policy]` config + `soll check`.** New top-level subcommand reads `[policy]` config + `PackageJson` facts and emits structured errors for forbidden provisions.

Each block is independently shippable on top of the precursor.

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

`Provision::is_active()` (introduced in the precursor for the `needs_package_json` predicate) becomes `true` for both `Enabled` and `Forbidden`. `Provision::is_forbidden()` is added for the policy layer.

### Validation

- `Provision` is the only accepted shape; passing `true` or `false` fails deserialization with a clear error pointing at the field. No silent coercion.
- A run-time invariant check rejects `core_only` configs that still contain `Forbidden` entries (nonsensical: forbidden requires active detection).
- `SollConfig::content_hash` covers the new enum via the existing serde-canonical TOML hash.

## New provision: `package-overrides`

### New `PackageJson` fields

Three fields are added to `PackageJson` in `crates/core/src/package_json.rs` (the home established by the precursor):

```rust
pub struct PackageJson {
    // ... existing fields from precursor
    pub resolutions:    HashMap<String, String>, // yarn-style "resolutions"
    pub overrides:      HashMap<String, String>, // npm / pnpm top-level "overrides"
    pub pnpm_overrides: HashMap<String, String>, // pnpm-specific "pnpm.overrides"
}
```

Keys may be glob-shaped (yarn `"**/foo/bar"`); values are raw version-range strings. No interpretation at parse time. `from_json_value` learns the three new fields; `PackageJsonCollector` produces them automatically because it delegates to `from_json_value`.

### Extend `needs_package_json`

The precursor's activation predicate gains one disjunct:

```rust
fn needs_package_json(config: &SollConfig) -> bool {
    config.resolve.workspaces.is_active()
        || config.resolve.package_manager.is_active()
        || config.resolve.package_imports.is_active()
        || config.resolve.package_overrides.is_active()   // new
}
```

A single function edit. The collector activates whenever any consumer is active, including `package-overrides`.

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
2. Runs the facts pipeline scoped to workspace `package.json` files only. `PackageJsonCollector` produces facts; the cache hits on unchanged manifests.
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

## Error model

Errors flow through the existing `CliResponse` envelope. Multiple violations produce multiple `errors[]` entries, sorted by `file` then `line`. `soll check` exits `1` whenever `errors` is non-empty; `ok: true` because the command itself succeeded (the violations are data, not a soll bug).

## Testing

- **Unit** (`PackageJson::from_json_value`): fixtures for the three new fields — yarn `resolutions`, npm/pnpm `overrides`, `pnpm.overrides`, glob keys (`"**/foo/bar"`).
- **Unit** (config): tri-state deserialization rejects `bool`, accepts all three string variants, rejects unknown strings. `core_only` config with `Forbidden` entry fails the invariant check.
- **Unit** (key locator): given a manifest and a key name, returns the correct line/column.
- **Unit** (reducer): given a `PackageJson` fact with overrides, the reducer claims the right specifiers and annotates the edge correctly.
- **Unit** (conditional registration): adding `package-overrides = "forbidden"` to an otherwise empty config activates `PackageJsonCollector`.
- **Integration** (`crates/integration-tests/`):
  - Fixture workspace with one offending manifest; assert `soll check` emits the expected `CliError` and exits `1`.
  - Same fixture with a matching `[[policy.allow]]` entry; assert exit `0` and no errors emitted.
  - Default `soll.toml` (provision not forbidden): assert exit `0` even with overrides present.
  - Two consecutive `soll check` runs: instrument the collector to assert zero parses on the second run (cache hit via the precursor's caching).
- **Snapshot**: `soll inspect` snapshot showing the `package-overrides` edge annotation.

## Migration

The branch lands as a sequence of independently-shippable commits on top of the precursor:

1. **Tri-state schema.** Replace `bool` with `Provision` across `ResolveConfig` and `AnalysisConfig`. Mechanical rewrite of any existing `soll.toml` `bool` values to `"enabled"` / `"disabled"`. `Provision::is_forbidden()` added. `cargo xtask verify` green.
2. **Add `resolutions` / `overrides` / `pnpm_overrides` to `PackageJson`.** Extend `from_json_value`. Extend `needs_package_json` predicate.
3. **`package-overrides` provision + reducer.** Wire through `KNOWN_PROVISIONS`, `enable_provision`, `core_only`, `all_provisions`. `soll diagnose` starts reporting it informationally when overrides are present.
4. **`[policy]` config + `soll check`** with the on-demand key locator. Add a `soll check` step to the JS lane of `cargo xtask verify`.
5. **Flip `package-overrides = "forbidden"`** in this repo's `soll.toml`. Remove or allowlist any flagged manifests.

## Acceptance

- `Provision` enum + tri-state TOML schema across `ResolveConfig` and `AnalysisConfig`. No `bool` accepted.
- `PackageJson` (in `crates/core/`, as established by the precursor) gains `resolutions`, `overrides`, `pnpm_overrides` fields.
- `needs_package_json` predicate extended to include `package-overrides`.
- `package-overrides` provision wired through `KNOWN_PROVISIONS`, `enable_provision`, `core_only`, `all_provisions`, plus the resolver reducer.
- On-demand JSON key locator for translating field names to line/column at error-emission time.
- `[policy]` section parsed, validated (`deny_unknown_fields`), and content-hashed into `SollConfig::content_hash`.
- `soll check` (no plugin) implemented per §"CLI surface"; existing `soll check <plugin>` unchanged.
- Documentation: short section in `crates/cli/README.md` covering tri-state provisions, `[policy]`, and `soll check`.
- Integration test fixtures per §"Testing". Cache-hit instrumentation test included.
- `cargo xtask verify` green.

## Out of scope

- pnpm catalog protocol.
- Line-level escape hatches (`// soll-allow:...`).
- Banning manifest fields beyond override-shaped ones (e.g., `engines`, `scripts.*`). Additions to `PackageJson` + future provisions; separate design.
- Banning provisions other than `package-overrides`. The mechanism supports it once another provision has manifest-shaped detection; future work.

## Resolved decisions

- **`Provision::is_active()`** stays as the runtime rollup name from the precursor; returns `true` for both `Enabled` and `Forbidden` under the tri-state.
- **`Provision::is_forbidden()`** is added for the policy layer.
- **Yarn nested-key globs (`"**/foo/bar"`)** — simple glob match, no escape semantics.
- **Key locator** — hand-rolled top-level `"<key>":` scan (~30 LOC).
