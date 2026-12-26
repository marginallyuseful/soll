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
| `workspaces` | Cross-package resolution in monorepos |
| `package-manager` | Resolve bare specifiers via `node_modules` |
| `barrels` | Track barrel file (index.ts) re-exports for precise scoping |

### Generated files

`soll diagnose --write` also writes the setup for generated files.

An import can point into a directory that git ignores, for example `packages/proto/src/generated`. A generator writes that directory at install time. Soll finds no source file and reports `UnresolvedImport`. Diagnose collects these imports and writes one `[plugins.generated-sources]` rule for each group that it can pair with tracked input files:

```toml
[plugins.generated-sources]
rules = [
  { output = "packages/proto/src/generated/{path}_pb.d.ts", sources = ["proto/{path}.proto", "packages/proto/scripts/generate.mjs"] },
]
```

- Diagnose groups the imports by the ignored directory and the output suffix (`_pb`, `_grpc_pb`, `.pb`, `.gen` and the file extension).
- A rule needs one input pattern, such as `proto/{path}.proto`, that matches every output of the group.
- The tracked scripts that a `generate` script of the package runs are sources without a placeholder.
- A group without a consistent input pattern gets no rule. Diagnose prints its import count on stderr.
- Diagnose ignores an import into a `node_modules` directory.
- A second `--write` keeps every section, key and comment of the existing `soll.toml` that diagnose does not write. Diagnose replaces the values of the `[resolve]`, `[analysis]` and `[plugins]` keys that it writes. It appends the detected globs and rules to the generated-file sections. A rule that you wrote wins over a detected rule with the same output.
- A glob or a rule that matches no discovered file stays in the file. Diagnose never removes an entry.
- Diagnose prints on stderr the unmatched rules, the unmatched globs and the uncovered groups. It prints the import count of each rule. It writes no note into `soll.toml`.
- Diagnose stops with an error when the file or a generated-file section does not parse.

Tracked files with a `@soll-generated` header in a `dist`, `build`, `generated` or `out` directory give the `files` globs of `[plugins.generated]`:

```toml
[plugins.generated]
files = [".github/actions/*/dist/*.js"]
```

See [workspace config](../context/workspace-config.md) for the rule syntax.
Soll resolves the imports of script files as TypeScript does in every configuration, including path aliases from `tsconfig.json`. The key `resolve.tsconfig-paths` has no effect and gives a warning.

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

A changed `Cargo.toml` or `Cargo.lock` selects the tests of the packages that reach a changed dependency, and their dependents. Rules and limits: [crates/cli/README.md](../../crates/cli/README.md#cargotoml-and-cargolock).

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

### Run the affected tests with Bazel

```bash
labels=$(soll affected --base main --format bazel-labels)
[ -z "$labels" ] || bazel test $labels
```

Bazel exits with an error when it gets no target, so the example skips `bazel test` when soll prints no label.

The `--format` flag has two values: `json` (default) and `bazel-labels`.

With `bazel-labels`, stdout has one label per line, sorted, without duplicates, and nothing else. Each label is `//<dir>:all`, where `<dir>` is the nearest ancestor directory of an affected file that has a `BUILD` or `BUILD.bazel` file. The root package is `//:all`.

- Every affected file gives the label of its package, whatever its language. `bazel test //<dir>:all` runs only the test rules of the package.
- A file in no Bazel package gets no label. One line on stderr gives the count of these files.
- A change that widens the selection to the whole workspace, for example a change to `MODULE.bazel`, prints `//...` only.
- When no file is affected, stdout is empty and the exit code is 0.
- The format does not combine with `--explain` or a plugin name.
- Soft errors go to stderr, one line each. With `--strict`, the exit code is 1.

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
- **Path alias not found** — ensure your `tsconfig.json` `paths` entries are correct; soll resolves them in every configuration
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
