# soll-resolver

Module resolution across TypeScript, Rust, Kotlin, and PHP.

## Why this crate exists

A raw import specifier (`"../utils/helpers"`, `"@scope/pkg"`, `"crate::foo"`) is just a string. The resolver maps it to a concrete file path or marks it as an external package. Each language has its own resolution algorithm — this crate implements them all behind a common `Resolve` trait.

## Architecture position

```
soll-parser (raw import specifiers)
    │
    ▼
soll-resolver
    ├── typescript  — tsconfig paths, node_modules, extension probing
    ├── rust        — Cargo.toml, workspace members, mod paths
    ├── cargo_targets — lib, bin, test, bench, example and build script roots of a package
    ├── kotlin      — package/class mapping
    └── php         — namespace resolution
    │
    ▼
soll-graph (resolved edges)
```

## Resolution strategies

| Strategy | What it does |
|---|---|
| **File-relative** | `./foo` / `../bar` — resolve relative to the importing file |
| **Extension probing** | Try `.ts`, `.tsx`, `.js`, `.jsx`, `.mts`, `.cts` and `/index.*` |
| **Compiled output** | A relative `.js`, `.mjs` or `.cjs` path with no file maps to the TypeScript source next to it or in the source folder that `outDir`, `rootDir` and `include` of a tsconfig name (`CompiledOutputMap`) |
| **tsconfig paths** | Replay TypeScript resolution with `oxc_resolver` (`TsReplay`): `extends`, `paths`, `baseUrl`, `customConditions` and `exports` |
| **Workspaces** | Cross-package resolution in monorepos (pnpm, npm, yarn, Cargo) |
| **Package manager** | Walk `node_modules` for bare specifiers |
| **Barrel detection** | Classify index files as barrels for precise affected-set scoping |

These map to the provisions you configure in `soll.toml` — see the [getting started guide](../../docs/guides/getting-started.md).

### TypeScript replay

`ts_replay::TsReplay` resolves an import as `ts.resolveModuleName` does, with bundler resolution. It wraps `oxc_resolver`, which is pinned to an exact version because a resolver update can change which file an import resolves to. An upgrade is a deliberate change: bump the pin, run the differential against TypeScript and review each changed edge.

The resolver reads the files of the build through a `RepoSnapshot`, not the working tree. A `WorkspaceOverlayFs` adds `node_modules/<package>` links for the workspace packages in memory, so a checkout without an install resolves like one with an install. `ReplayOutcome` separates a missing file (`NotFound`) from a failed replay (`Error`). An `Error` has a `ReplayErrorKind`: `Manifest` for a malformed `package.json`, `Config` for a tsconfig error, `Io` for an I/O error and `Unresolvable` for the other `ResolveError` variants. oxc_resolver 11.25.0 ignores a broken `tsconfig.json`, so `Config` does not occur in practice.

## How to use

```rust
use soll_resolver::{Resolve, ResolvedModule};

// Language-specific resolvers implement the Resolve trait.
let resolved = resolver.resolve(specifier, importing_file);
match resolved {
    ResolvedModule::File(path) => { /* internal dependency */ }
    ResolvedModule::External(pkg) => { /* npm/crate dependency */ }
    ResolvedModule::Unresolved => { /* diagnostic */ }
}
```

## How to develop

```bash
cargo nextest run -p soll-resolver
cargo xtask verify --filter resolver
cargo xtask verify
```
