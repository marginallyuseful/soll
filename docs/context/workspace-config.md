# Workspace Config

## Rust workspace (`Cargo.toml`)

```toml
[workspace]
resolver = "2"
members = ["crates/*"]

[workspace.package]
edition = "2021"
license = "LicenseRef-Proprietary"

[workspace.lints.clippy]
todo = "deny"
unimplemented = "deny"
```

- Edition 2021, resolver v2
- Proprietary license (closed-source)
- `todo!()` and `unimplemented!()` are denied by clippy

## npm workspace (`package.json`)

```json
{
  "workspaces": ["packages/*", "sites/*", "crates/napi", ".github/actions"]
}
```

Members: adapter packages, documentation site, napi JS loader, CI actions.

Root scripts: `build`, `test`, `typecheck`, `format`, `format:check`.

## Toolchain (`.mise.toml`)

| Tool | Version |
|------|---------|
| Rust | latest |
| Node | 24 |
| pnpm | 10 |
| Bun | latest |
| cargo-nextest | 0.9.132 |
| cargo-mutants | latest |
| tdd-guard-rust | latest |

Install all: `mise install`.

## Formatters

| Language | Formatter | Check command |
|----------|-----------|--------------|
| Rust | `cargo fmt` | `cargo fmt --check` |
| TS/JS/MDX | `oxfmt` (via `.oxfmtrc.json`) | `bun run format:check` |

## soll.toml (project self-config)

```toml
[resolve]
file-relative = true
workspaces = false
package-manager = false

[analysis]
barrels = false
rust-test-filters = true

[cache]
source-versioned = false  # Soll dogfoods on itself; every commit changes source

[plugins.generated]
files = [".github/actions/*/dist/*.js"]
```

- Minimal resolution (file-relative only — soll's own imports are simple). The TypeScript replay resolves script files in every configuration, so `resolve.tsconfig-paths` is not set; the key has no effect and gives a warning.
- Source-versioned caching disabled (frequent source changes would invalidate cache)
- Generated files (action dist bundles) excluded from analysis

## `[plugins.generated-sources]` (untracked generator output)

Some packages export files that a generator writes at install time. The output directory is gitignored, so soll finds no source file for the import and reports `UnresolvedImport`. A change of the generator input then selects nothing. A rule tells soll which tracked files an untracked output comes from.

```toml
[plugins.generated-sources]
rules = [
  { output = "packages/proto/src/generated/{path}_pb.ts", sources = ["proto/{path}.proto", "packages/proto/scripts/generate.mjs"] },
]
```

| Key | Meaning |
|-----|---------|
| `output` | Root-relative pattern of a generated file. |
| `sources` | Root-relative patterns of the tracked files that the generator reads. At least one is necessary. |

Pattern rules:

- `{name}` captures one or more characters. The captured text can contain `/`. A name uses letters, digits and `_`.
- Text outside of `{name}` matches literally. There are no glob characters.
- Two placeholders need literal text between them. A placeholder occurs one time at most in `output`.
- A source can use each placeholder of `output` zero or more times. A source without a placeholder (the generator script) applies to each output of the rule.
- A pattern is relative to the root. A leading `/` and a `..` component are not permitted.
- An invalid rule is an error. soll prints the JSON envelope with the message `invalid [plugins.generated-sources] in soll.toml: ...` and exits with code 1.

Resolution:

1. The rule applies to a relative import and to an import of a workspace package. For the package root, the candidates are the entry fields (`types`, then `main`), then the `exports` map with the `types` condition first, then the default condition. For a subpath, the candidates are the `exports` map in the same order, then the plain subpath. soll applies the usual extension candidates to each target (`file_pb.js` gives `file_pb.ts`).
2. If a candidate is a discovered file, the usual resolution applies and the rule does nothing.
3. If no candidate is a discovered file, the first candidate that matches an `output` pattern and has one or more discovered sources after substitution becomes a virtual graph node. The node has the annotation `generated-output = true` and no file on disk is necessary.
4. The virtual node gets one edge to each discovered source. A change of a source selects each importer of the output and the tests of those importers.
5. If no source is a discovered file, the import stays unresolved and the `UnresolvedImport` diagnostic stays.
6. If an output matches two or more rules, the node gets the sources of all those rules.

Notes:

- "Discovered" means in the set of files that soll found (tracked files, plus untracked files that are not ignored in local mode). An ignored output that is on disk after an install does not change the result, so a local run and a CI run select the same files.
- Each discovered file is a graph node, also a file that soll does not parse (`.proto`, `.yaml`). No more configuration is necessary for the sources.
- The virtual output path is in `data.files` of `soll affected` when a source changes. Use the `generated-output` annotation to remove it from a list of files to run.
- The rules are part of the config hash. A change of the rules invalidates the caches.
- `soll diagnose --write` writes the rules for the imports that it can pair with tracked files. See the getting started guide.
- `[plugins.generated]` is a different plugin: it checks the freshness of tracked generated files that have a `@soll-generated` header.
- Limit: an import that only resolves through tsconfig `paths` to an untracked output is not covered.

## Other config files

| File | Purpose |
|------|---------|
| `tsconfig.base.json` | Base TypeScript config (referenced by package tsconfigs) |
| `.oxfmtrc.json` | oxfmt formatter configuration |
| `vercel.json` | Vercel deployment config for sites |
| `Cargo.lock` | Pinned Rust dependencies |
| `bun.lock` | Pinned npm dependencies |
| `deno.lock` | Pinned Deno dependencies (benchmark scripts) |
| `.cargo/mutants.toml` | Mutation testing scope (examine_globs, exclude_globs) |
