# soll-cli

The `soll` binary — Soll's command-line interface.

**User guide:** see the [getting started guide](../../docs/guides/getting-started.md) for install and usage.

## Why this crate exists

Provides the user-facing entry point for Soll's affected-set computation. The `soll affected` sub-command accepts changed source files and outputs the affected set as JSON. Dependency-manifest changes (lockfiles, `package.json`) among the changed files are auto-detected — see [Lockfile / manifest handling](#lockfile--manifest-handling) below.

## Architecture position

```
cli crate (soll binary)
    │
    ├── soll-graph   — AffectedSet::compute_with_deps
    ├── soll-lockfile — parse → hash → diff pipeline
    └── soll-core    — Vfs, FileId
```

## How to use

```bash
# Source-file-only affected set:
soll affected --changed src/a.ts src/b.ts

# Lockfile / manifest changes are auto-detected -- no flag needed:
soll affected --changed src/a.ts pnpm-lock.yaml
soll affected --base main

# Bazel labels of the packages with an affected file:
bazel test $(soll affected --base main --format bazel-labels)
```

`--format` is `json` (default) or `bazel-labels`. See the
[getting started guide](../../docs/guides/getting-started.md#run-the-affected-tests-with-bazel)
for the rules of the label output.

## Lockfile / manifest handling

When a changed path classifies as a dependency manifest (`pnpm-lock.yaml`,
`package-lock.json`, `yarn.lock`, `bun.lock`, `package.json`, `Cargo.lock`),
`soll affected` handles it automatically — there are no `--lockfile-*` flags:

- **Supported JS lockfiles** are diffed precisely against their base
  pre-image (`--base`, defaulting to `HEAD`): the changed packages feed into
  `AffectedSet::compute_with_deps`, so files importing a bumped dependency
  are correctly included.
- **A pnpm lockfile** is also diffed by importer (a workspace package). A
  specifier change or an added or removed dependency in one importer selects
  only the files under that importer's directory that use the changed names.
  A change of an importer field outside its dependency groups, a link
  dependency, or an importer without a `package.json` deopts that importer's
  directory. A change outside the importers keeps the workspace deopt.
- **Ambient types.** A changed `@types/*` package, or a changed package that
  the importer's `tsconfig.json` lists in `compilerOptions.types`, selects
  every file under the importer directory, also files that import nothing
  from it. This holds for a pnpm importer change and for a `package.json`
  dependency edit. `tsconfig.json` is read as JSONC. A relative `extends` is
  followed (the last array entry that lists `types` wins, and a `types` list
  of the child replaces the list of the extended config). An `extends` of a
  package is not read: it matches only a change of that package. An
  unparsable `tsconfig.json` selects every file of the importer.
- **`package.json`** is diffed by field: a registry dependency edit feeds
  the changed name into `compute_with_deps`, and a changed `name` feeds the
  old and the new name. A `workspace:`, `link:`, `file:` or `portal:`
  dependency edit, and a change of any field outside the inert list
  (`version`, `description`, `keywords`, `license`, `author`,
  `contributors`, `repository`, `homepage`, `bugs`, `funding`, `private`),
  deopts the manifest's package as below.
- **Everything else** (an unparseable/unsupported lockfile, or no base
  pre-image available) is conservatively **deopted**: the manifest's package (or the whole
  workspace, for a root manifest) is unioned into the affected set and a
  deopt record is surfaced in the JSON envelope's `data.deopts`. A
  manifest-only change is never silently pruned to an empty affected set.

The sole enable/disable mechanism is `soll.toml`:

```toml
[affected]
manifest-deopt = false  # default: true
```

This is not CLI-only: the same logic (`soll_lockfile::manifest` +
`AffectedSet::apply_deopts`) is shared with the napi and JNI bindings, so
`@soll/jest`, `@soll/vitest`, `@soll/bun`, `@soll/playwright`, and the
Kotlin/Gradle integration all get identical F-1 handling.

## How to develop

```bash
# Build:
cargo build -p soll-cli

# Run CLI tests:
cargo xtask verify --filter lockfile_cli

# Run all tests:
cargo xtask verify
```
