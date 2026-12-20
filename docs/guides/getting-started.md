# Getting Started

Install soll and set up your project in under five minutes.

## Install

### Homebrew (macOS)

```bash
brew tap marginallyuseful/tap
brew install soll
```

### Verify

```bash
soll --version
```

## Set up your project

Run `diagnose` from your project root. Soll scans your repo and recommends which resolution strategies to enable:

```bash
soll diagnose
```

This prints a `soll.toml` to stdout. Review it, then write it:

```bash
soll diagnose --write
```

The generated `soll.toml` lives in your project root. Commit it so your team shares the same config.

### What diagnose detects

| Provision | What it enables |
|---|---|
| `file-relative` | Resolve `./foo` style relative imports |
| `tsconfig-paths` | Resolve path aliases from `tsconfig.json` |
| `workspaces` | Cross-package resolution in monorepos |
| `package-manager` | Resolve bare specifiers via `node_modules` |
| `barrels` | Track barrel file (index.ts) re-exports for precise scoping |

## Explore your import graph

### Inspect a single file

Pick any source file and inspect it:

```bash
soll inspect src/components/Button.tsx
```

Paths are relative to the git root. The output is JSON:

```json
{
  "data": {
    "path": "src/components/Button.tsx",
    "imports": [
      { "path": "src/utils/classnames.ts", "specifier": "../utils/classnames" }
    ],
    "importedBy": [
      { "path": "src/pages/Home.tsx", "specifier": "./Button" }
    ]
  },
  "errors": []
}
```

- **imports** — files this file depends on (what it pulls in)
- **importedBy** — files that depend on this file (what breaks if you change it)

### Visualize as SVG

```bash
soll inspect src/components/Button.tsx --format svg --output graph.svg
```

Opens a visual dependency graph centered on the inspected file.

## Find affected files

The core use case: given a set of changes, what else is affected?

### From explicit files

```bash
soll affected --changed src/utils/classnames.ts
```

### From a git diff

```bash
soll affected --base main
```

This diffs your current branch against `main` and computes the transitive affected set.

### Lockfile / manifest changes

Dependency-manifest changes (`pnpm-lock.yaml`, `package-lock.json`,
`yarn.lock`, `bun.lock`, `package.json`, `Cargo.lock`) among the changed
files are auto-detected — no flag needed. The affected set expands to cover
files importing a bumped dependency:

```bash
soll affected --base main
```

Disable this via `soll.toml` if needed: `[affected] manifest-deopt = false`.

### Bazel files

`--task` sets the task the selection is for. `typecheck` is the default and follows every edge. `test` skips explicit type-only edges.

A change to a Bazel file affects the files of its Bazel package, or the whole workspace. The change is a `BUILD` or `BUILD.bazel` file, a `MODULE.bazel`, `MODULE.bazel.lock`, `WORKSPACE`, `WORKSPACE.bazel`, `.bazelrc` or `.bazelversion` file, or a `*.bzl` file.

- With `--task typecheck` (the default), each Bazel file gives a deopt and selects files of its scope.
- With `--task test`, a Bazel file gives no deopt. It selects only the files with a graph edge to it, for example a test that imports it.

For both tasks, `data.bazelChanges` lists each changed Bazel file. The list is sorted by `path`, has each file once and is empty when no Bazel file changed.

```json
{
  "data": {
    "bazelChanges": [
      { "path": "MODULE.bazel.lock", "kind": "workspace", "package": "" },
      { "path": "pkg/BUILD.bazel", "kind": "build", "package": "pkg" },
      { "path": "pkg/rules/macros.bzl", "kind": "macro", "package": "pkg" }
    ]
  }
}
```

- **path**: the repo-relative path of the changed file.
- **kind**: `build` for `BUILD` and `BUILD.bazel`, `macro` for `*.bzl`, `workspace` for the other files above.
- **package**: the Bazel package directory relative to the repository root, without a leading `//` and without a trailing `/`. The root is the empty string. The package of a `build` file is its directory. The package of a `macro` file is the directory of the nearest `BUILD` or `BUILD.bazel` at or above it, or the root when there is none. The package of a `workspace` file is the root.

### Understand why a file was included

```bash
soll affected --base main --explain
```

Each affected file gets a `reason` and `via` chain showing the import path that caused inclusion.

## Review your config

See the active configuration after merging `soll.toml` with any CLI overrides:

```bash
soll config
```

## Troubleshooting

### Unresolved imports

Run inspect on the file with unresolved imports:

```bash
soll inspect src/problem-file.ts
```

Check the `errors` array for diagnostics. Common fixes:

- **Missing provision** — re-run `soll diagnose --write` to pick up new resolution strategies
- **Path alias not found** — ensure your `tsconfig.json` `paths` entries are correct and `tsconfig-paths` is enabled
- **Workspace package not resolved** — enable the `workspaces` provision

### Start fresh

To bypass the cache and re-parse everything:

```bash
soll affected --base main --no-cache
```

With `--no-cache`, `soll affected` and `soll inspect` read each file from the working tree. They read and write no cache: no facts cache, no manifest, no OID snapshot and no git pack reader. Each run with the flag is a cold run, so do not pass it in a CI job that must use the cache.

## Next steps

- **CI integration** — see the [CI/CD setup guide](ci-setup.md)
- **Jest** — install `@soll/jest` for scoped test runs ([docs](../../packages/jest/README.md))
- **Bun** — install `@soll/bun` for scoped Bun test runs ([docs](../../packages/bun/README.md))
