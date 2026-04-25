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
