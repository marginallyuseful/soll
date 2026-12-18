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
tsconfig-paths = false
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

- Minimal resolution (file-relative only — soll's own imports are simple)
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
- An invalid rule stops soll with the message `invalid [plugins.generated-sources] in soll.toml: ...`.

Resolution:

1. The rule applies to a relative import and to an import of a workspace package (the `exports` map with the `types` condition first, then the default condition, then the plain subpath, and the entry fields for the package root). soll applies the usual extension candidates to each target (`file_pb.js` gives `file_pb.ts`).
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
- `[plugins.generated]` is a different plugin: it checks the freshness of tracked generated files that have a `@soll-generated` header.
- Limit: an import that only resolves through tsconfig `paths` to an untracked output is not covered.

## `[analysis] vitest-factory-mock-exclusion` (Vitest factory mocks)

Each `vi.mock`, `vi.doMock`, `vi.unmock`, `vi.doUnmock`, `vi.importActual` and `vi.importMock` call with a literal path gives an edge from the file to the module. For one form, Vitest never loads the real module in the test file: a mock with an inline factory that has no parameters. For this form soll removes the direct edge from the test file to the module, so a change of the module does not select the test through that edge.

```toml
[analysis]
vitest-factory-mock-exclusion = true
```

| Value | Result |
|-------|--------|
| `true` (default) | soll removes the direct edge for a safe factory mock and adds an edge to a `__mocks__` file for an automock. |
| `false` | soll changes no edge. Each Vitest call keeps its edge and no `__mocks__` edge is added. |

`vi.mock("<path>", <factory>)` removes the direct edge when all these conditions are true:

- The file is a test file: the file name contains `.test.` or `.spec.`, or the file matches the `include` patterns of a Vitest config.
- The file is not a `setupFiles` module (or a different file reference) of a Vitest config, and no such module imports it.
- The call is a statement at the top level of the file.
- The path is a string literal.
- The factory is an inline arrow function or function expression with no parameters.
- The body of the factory has no `vi.importActual`, `vi.importMock` or `import()` of the same path, and no such call with a path that is not a literal.
- The file has no `vi.unmock`, `vi.doUnmock`, `vi.importActual` or `vi.importMock` for that module, no second mock of that module in a different form, and no re-export of that module.
- The file has a static import or a literal `import()` that resolves to the same file as the mock path. soll resolves the two specifiers and compares the files, so `./x` and an alias of `./x` are equal. If the mock path resolves to a different file, the two edges stay.

`vi.doMock("<path>", <factory>)` uses the same factory and file conditions, but the call can be at any position. The direct edge is removed only when the file has no static import of the module and no literal `import()` of the module before the first `vi.doMock` call for that path. A type-only import does not count.

What is removed and what stays:

- Only the direct runtime edges from the test file to the module are removed: the static import, the literal `import()` and the mock edge.
- A type-only import edge stays.
- A path through a different module stays. If the test imports `a.ts` and `a.ts` imports the mocked module, a change of the mocked module selects the test.
- If a specifier in a `vi.unmock`, `vi.doUnmock`, `vi.importActual` or `vi.importMock` call does not resolve, soll removes no edge in that file.

These forms keep the edge:

- An automock (`vi.mock("./x")` with no factory). If the file `__mocks__/<name>.<ext>` is adjacent to the module, soll also adds an edge from the file to that `__mocks__` file. soll looks for the same file name first, then for the same name with a different JavaScript or TypeScript extension.
- A factory with a parameter (`importOriginal`) or a rest parameter.
- `vi.mock(import("./x"), factory)`.
- A factory that is not inline (a variable) and a second argument that is an options object.
- A `vi.mock` call that is not at the top level.
- A path that is not a literal. The `UnresolvedImport` diagnostic stays.
- A mock in a `setupFiles` module.
- `jest.mock` and Bun `mock.module` calls. This option does not change them.

A removed edge is recorded on the test file in the `excluded_edges` annotation, with the reason `vitest-factory-mock`. `soll inspect` shows the annotation. `soll affected --explain` adds `data.excludedEdges`, one entry for each removed edge whose target is in the affected set:

```json
{ "from": "src/a.test.ts", "to": "src/x.ts", "specifier": "./x", "reason": "vitest-factory-mock" }
```

The option is part of the config hash. A change of the option invalidates the caches.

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
