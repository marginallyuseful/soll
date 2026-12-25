# soll-vitest-config

Vitest configuration file parsing for Soll.

## Why this crate exists

Soll's import graph needs to include Vitest-specific file relationships — setup
files, environment packages, reporters, and alias mappings — so that changing a
Vitest setup file or reporter is correctly recognised as affecting the test files
that depend on it. This crate extracts those relationships statically from
`vitest.config.ts` (and related JS/TS/JSON variants).

Without this crate, a repository-wide Vitest setup file change would produce
zero graph edges and the affected-set BFS would miss every test file that relies
on it.

## Architecture position

```
vitest-config crate
    │
    ├── js.rs   — parse_js(&Program) → Option<VitestConfig>
    │             parse_workspace_js(&Program) → Option<VitestWorkspace>
    ├── json.rs — parse_workspace_json(&Value) → VitestWorkspace
    └── types.rs — VitestConfig, VitestWorkspace, AliasEntry,
                   ConfigFileRef, ConfigOption,
                   SkippedConfigKey, SkipReason
```

Upstream: `soll-facts` calls `parse_js` (or the JSON workspace parser) as part
of its fact collection pipeline for Vitest config files.

Downstream: `soll-graph` consumes `VitestConfig::file_refs` to add edges from
the config file node to each referenced package/file node, and
`VitestWorkspace::project_globs` to discover workspace sub-projects.

This crate has **no graph knowledge** — it is pure extraction. It does not
resolve module specifiers to file paths, and it does not interact with the file
system beyond what its callers provide.

## How to use

```rust
use soll_vitest_config::{parse_js, DEFAULT_INCLUDE};

// Caller parses the source file with oxc.
let allocator = oxc_allocator::Allocator::default();
let source = std::fs::read_to_string("vitest.config.ts")?;
let ret = oxc_parser::Parser::new(
    &allocator,
    &source,
    oxc_span::SourceType::default().with_typescript(true),
)
.parse();

if let Some(config) = parse_js(&ret.program) {
    for file_ref in &config.file_refs {
        println!("{:?} -> {}", file_ref.option, file_ref.specifier);
    }
    // ConfigOption::SetupFiles -> ./src/setup.ts
    // ConfigOption::GlobalSetup -> ./global-setup.ts
    // ...
}

// Apply Vitest defaults when include is absent:
let include = if config.include.is_empty() {
    DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect()
} else {
    config.include.clone()
};
```

## Extracted config keys

| Key | Type | Notes |
|-----|------|-------|
| `test.setupFiles` | string[] | One ref per entry |
| `test.globalSetup` | string | Module path |
| `test.environment` | string | Environment package name |
| `test.snapshotSerializers` | string[] | One ref per entry |
| `test.coverage.provider` | string | e.g. `"v8"`, `"istanbul"` |
| `test.coverage.reporter` | string[] | One ref per entry |
| `test.reporters` | string[] | One ref per entry |
| `test.typecheck.checker` | string | e.g. `"tsc"`, `"vue-tsc"` |
| `test.browser.provider` | string | e.g. `"playwright"`, `"webdriverio"` |
| `test.include` | string[] | Defaults to `DEFAULT_INCLUDE` if absent |
| `test.exclude` | string[] | Stored verbatim |
| `test.includeSource` | string[] | Stored verbatim |
| `benchmark.include` | string[] | Stored verbatim |
| `benchmark.exclude` | string[] | Stored verbatim |
| `test.typecheck.include` | string[] | Stored verbatim |
| `test.typecheck.exclude` | string[] | Stored verbatim |
| `resolve.alias` | object[] | Stored as `AliasEntry` list |
| `test.alias` | object[] | Stored as `AliasEntry` list |
| `plugins[].storybookTest({ configDir })` | string | `ConfigOption::StorybookConfigDir`; defaults to `.storybook`; a computed value is recorded as skipped |

The `storybookTest` plugin adds the preview file of its `configDir` to each story test at run time. No import joins a story file to that preview file. The graph reducer links the config to `<configDir>/preview.*` and treats `**/*.stories.*` files as tests of the project. A change of the preview file or of a file that it imports then selects the story tests.

## How to develop

```bash
# Run all vitest-config tests:
cargo nextest run -p soll-vitest-config

# Run via xtask (with fmt + clippy):
cargo xtask verify --filter package(soll-vitest-config)
```
