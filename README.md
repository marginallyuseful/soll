# Soll

Static import graph analyzer for TypeScript/TSX, Rust, Kotlin, and PHP projects. Scopes developer workflows — tests, lint, builds — to only the files affected by a change.

## What it does

Soll builds a file-level import graph and computes the minimal affected set for any diff. Instead of running all tests when code changes, it determines exactly which tasks need to re-run.

- **Precise scoping** — file-level and best-effort symbol-level import analysis
- **No false negatives** — ambiguous cases conservatively expand to file-level.
  Symbol-level filtering through barrel files assumes that a re-exported module has no top-level side effects.
  ESM evaluates every re-exported module, so a top-level throw or side effect in a re-exported file can affect a test that soll skips.
- **Fast** — Rust binary with content-hash caching for incremental updates
- **Explainable** — shows why each file/test was included in the affected set
- **Monorepo-ready** — workspace discovery, cross-package resolution, multiple tsconfigs

## How it works

1. Parses source files with tree-sitter (TS/TSX, Rust, Kotlin, PHP grammars) to extract imports and exports
2. Resolves modules using language-specific resolution (TS bundler semantics, Cargo module paths, etc.)
3. Builds a DAG of file dependencies with content hashes
4. Given a diff, walks the graph to compute the transitive affected set

## Getting started

```bash
brew tap marginallyuseful/tap
brew install soll

soll diagnose --write   # auto-detect your project and write soll.toml, with the generated-file setup
soll inspect src/foo.ts # explore the import graph
soll affected --base main  # see what your branch changed
```

See the full [getting started guide](docs/guides/getting-started.md) for install options, configuration, and troubleshooting.

### Preview builds (per-PR experimental binaries)

Every open PR publishes a public Homebrew formula on the
[`marginallyuseful/soll-preview`](https://github.com/marginallyuseful/homebrew-soll-preview)
tap. Each formula installs its binary under a PR-qualified name so multiple
preview builds can coexist with stable `soll`:

```bash
brew tap marginallyuseful/soll-preview
brew install marginallyuseful/soll-preview/soll-pr-123
soll-pr-123 --version
```

Preview formulae are removed automatically when the PR closes. Binaries are
unsigned and explicitly experimental — see
[`docs/briefs/soll-preview-tap.md`](docs/briefs/soll-preview-tap.md) for the
full design.

## CLI

```sh
soll affected --base main           # Files affected since main
soll affected --changed src/foo.ts  # Files affected by specific changes
soll inspect src/baz.ts             # Show imports/exports for a file
soll diagnose                       # Auto-detect provisions, recommend config
soll config                         # Show active configuration
```

Output is machine-readable JSON by default.

## Tool adapters

Integration with test runners happens through dedicated adapter packages:

- [`@soll/jest`](packages/jest/README.md) — scoped test runs for Jest
- [`@soll/bun`](packages/bun/README.md) — scoped test runs for Bun

Each adapter reads the tool's native config and translates the affected set into tool-specific filtering.

## Architecture

- **Core:** Rust binary using tree-sitter for parsing, with git-aware content-addressed caching
- **Node binding:** napi-rs for zero-copy in-process calls from adapters

## License

Proprietary — closed source.
