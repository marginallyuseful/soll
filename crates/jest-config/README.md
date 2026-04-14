# soll-jest-config

Jest configuration file parsing for Soll.

## Why this crate exists

Soll's import graph needs to include Jest-specific file relationships — presets,
transformers, environment packages, and setup files — so that changing a Jest
preset or transformer is correctly recognised as affecting the test files that
use it. This crate extracts those relationships statically from `jest.config.json`
(and, via other modules, from `jest.config.js/ts` files).

Without this crate, a repository-wide Jest preset change would produce zero
graph edges and the affected-set BFS would miss every test file.

## Architecture position

```
jest-config crate
    │
    ├── json.rs  — parse_json(&serde_json::Value) → JestConfig
    └── types.rs — JestConfig, ConfigFileRef, ConfigOption,
                   SkippedConfigKey, SkipReason
```

Upstream: `soll-facts` calls `parse_json` (or the JS/TS parser from JCFG-002)
as part of its fact collection pipeline for Jest config files.

Downstream: `soll-graph` consumes `JestConfig::file_refs` to add edges from the
config file node to each referenced package/file node.

This crate has **no graph knowledge** — it is pure extraction. It does not
resolve module specifiers to file paths, and it does not interact with the file
system beyond what its callers provide.

## How to use

```rust
use soll_jest_config::parse_json;

// Caller reads and parses the JSON file.
let content = std::fs::read_to_string("jest.config.json")?;
let value: serde_json::Value = serde_json::from_str(&content)?;

let config = parse_json(&value);

for file_ref in &config.file_refs {
    println!("{:?} -> {}", file_ref.option, file_ref.specifier);
}
// ConfigOption::Preset -> ts-jest
// ConfigOption::TestEnvironment -> jest-environment-node
// ...
```

## Extracted config keys

| Key | Type | Notes |
|-----|------|-------|
| `preset` | string | Package name or path |
| `globalSetup` | string | Module path |
| `globalTeardown` | string | Module path |
| `testEnvironment` | string | `"node"` → `jest-environment-node`, `"jsdom"` → `jest-environment-jsdom` |
| `resolver` | string | Custom resolver package |
| `testRunner` | string | Custom test runner |
| `runner` | string | Custom runner |
| `snapshotResolver` | string | Custom snapshot resolver |
| `dependencyExtractor` | string | Custom dependency extractor |
| `testResultsProcessor` | string | Results processor package |
| `prettierPath` | string | Path to prettier |
| `setupFiles` | string[] | One ref per entry |
| `setupFilesAfterFramework` | string[] | One ref per entry |
| `snapshotSerializers` | string[] | One ref per entry |
| `transform` | object | Values: `string` or `[string, options]` |
| `testMatch` | string[] | Defaults to Jest built-ins if absent |
| `testPathIgnorePatterns` | string[] | Stored verbatim |

## How to develop

```bash
# Run all jest-config tests:
cargo nextest run -p soll-jest-config

# Run via xtask (with fmt + clippy):
cargo xtask verify --filter package(soll-jest-config)
```
