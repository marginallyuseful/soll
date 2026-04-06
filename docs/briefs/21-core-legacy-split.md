# Brief 21: FilescopeConfig — TOML-driven pipeline composition

## Problem

Pipeline and collector composition is currently hardcoded:
- `FactsPipelineBuilder::build()` hardcodes which reducers are added (ExtensionProbe, Workspace, BarrelClassifier)
- `FactCollectorRegistry::with_defaults()` hardcodes which collectors are active (JestMock, DynamicRequire, ReactLazy)
- There is no user-facing config file — consumers cannot toggle features like workspace resolution or barrel classification

This makes it impossible for users to:
1. Disable workspace resolution in monorepo-less projects
2. Enable/disable barrel classification
3. Control which fact collectors run
4. Provide a stable config identity for cache invalidation

## Solution

Introduce a `FilescopeConfig` struct in `crates/core/` that:
1. Represents the full `filescope.toml` config file
2. Uses serde + toml for (de)serialization with kebab-case field names
3. Produces a content hash (xxHash3-64) for graph cache invalidation
4. Rejects unknown keys (hard error via `#[serde(deny_unknown_fields)]`)
5. Drives pipeline composition (`compose_pipeline()`) and collector composition (`compose_collectors()`)

## Config schema (filescope.toml)

```toml
# All fields optional, shown with defaults

[resolve]
file-relative = true        # extension probing for relative imports
tsconfig-paths = false       # tsconfig path alias resolution (future)
workspaces = true           # workspace package resolution

[analysis]
barrels = true              # barrel file detection and diagnostics
```

## Tasks (plan 21b-config)

### Phase 1: Foundation (sequential)
- **CFG-001**: Define `FilescopeConfig` struct with serde derives and content hash
- **CFG-002**: Implement TOML parsing with `deny_unknown_fields` and default values

### Phase 2: Composition (parallel, depends on CFG-002)
- **CFG-003**: `compose_pipeline()` — config-driven reducer pipeline composition
- **CFG-004**: `compose_collectors()` — config-driven fact collector composition
- **CFG-005**: Wire config into `FactsPipelineBuilder` and CLI entry point

## Design decisions

- Config lives in `crates/core/` because it is consumed by both `graph` and `facts` crates
- TOML field names use kebab-case with serde aliases for Rust snake_case
- Content hash uses xxHash3-64 (consistent with existing hashing in the codebase)
- Unknown keys are hard errors to prevent silent misconfiguration
- All fields have sensible defaults so an empty `filescope.toml` is valid
