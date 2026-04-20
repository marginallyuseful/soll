# napi Generated-File Stamping — Design Spec

## Overview

Integrate the `@soll-generated` header stamping system with the Bun build pipeline for JavaScript GitHub Actions. Expose stamping primitives via the napi bindings so `build.mjs` can compute graph-compatible hashes and stamp dist files in a single build-then-write pass. Add a CI freshness check in the scope job.

## Motivation

The `.github/actions/*/dist/index.js` bundles are generated from TypeScript sources via `Bun.build()` but currently carry no `@soll-generated` headers. This means:

- No way to detect stale bundles (source changed but dist wasn't rebuilt)
- No integration with the existing generated-file freshness plugin
- CI can't catch forgotten rebuilds

## Technology

- **napi bindings** (`crates/napi`): Expose three new methods on the `Soll` class
- **Bun build** (`.github/actions/build.mjs`): In-memory build → stamp → write
- **soll CLI**: `soll config generated --strict` for CI validation
- **Rust crates**: `soll-plugin` (header, comment syntax, input hash), `soll-lockfile` (lockfile hashes)

## Section 1: napi API Surface

Three new methods on the existing `Soll` napi class, backed by `SollInner` methods for testability:

### `getGeneratedHeader(distPath: string): ParsedHeader | null`

Reads a dist file from disk and parses its `@soll-generated` header block.

- `distPath` is root-relative
- Resolves to absolute using `self.root`
- Detects `CommentSyntax` from the file extension via `CommentSyntax::for_path`
- Calls `parse_header` from `soll_plugin::builtins::generated::header`
- Returns `null` when no complete header is found

```typescript
interface ParsedHeader {
  /** Source paths from @soll-source lines */
  sources: string[];
  /** Hash from @soll-hash line, or null if absent */
  hash: string | null;
}
```

### `computeGeneratedHash(distPath: string, sources: string[]): string`

Computes the full input hash for a generated dist file using the instance's already-built graph.

- `distPath` and `sources` are root-relative paths
- Loads lockfile hashes by probing workspace root for `pnpm-lock.yaml`, `package-lock.json`, `yarn.lock`, `bun.lock`
- Builds a file-to-externals index from the graph's `external_imported_by` index
- Computes config hash from `GeneratedConfig { files: vec![] }` (explicit stamping, no glob config needed)
- BFS-walks from the dist file node + source entrypoints through the graph's imports
- Collects content hashes from `self.result.content_hashes` and external dep composite hashes from the lockfile
- Calls `compute_input_hash` from `soll_plugin::builtins::generated::input_hash`
- Returns a 16-character lowercase hex string

This mirrors the hash computation in `run_config_generated_write` (CLI), ensuring hash compatibility.

### `stampGeneratedContent(content: string, sources: string[], hash: string, extension: string): string`

Pure string manipulation — stamps content with a `@soll-generated` header. No disk I/O, no graph access.

- `content`: the file content to stamp
- `sources`: root-relative source paths for `@soll-source` lines
- `hash`: the 16-char hex hash for the `@soll-hash` line
- `extension`: bare file extension (e.g., `"js"`) for comment syntax detection
- Calls `CommentSyntax::for_extension` then `replace_or_prepend_header`
- Returns the stamped content string
- Throws if the extension is not recognised

## Section 2: Rust Implementation

### New dependencies

`crates/napi/Cargo.toml` adds:

```toml
soll-plugin = { path = "../plugin" }
soll-lockfile = { path = "../lockfile" }
```

### `SollInner` methods

All three methods are implemented on `SollInner` (pure Rust, no napi dependency) for unit testing:

- `get_generated_header(&self, dist_path: &str) -> Option<ParsedHeader>` — reads file via `std::fs`, parses header
- `compute_generated_hash(&self, dist_path: &str, sources: &[String]) -> Option<String>` — BFS + hash computation using `self.result` fields
- `stamp_generated_content(content: &str, sources: &[&str], hash: &str, extension: &str) -> Result<String, String>` — pure function, delegates to plugin header functions

The `compute_generated_hash` method duplicates the BFS + hash logic currently in `compute_expected_hash_for_dist` (CLI `main.rs`). Both follow the same algorithm: BFS from dist node + entrypoints, collect content hashes + external dep hashes, call `compute_input_hash`. The duplication is acceptable for now — the algorithm is straightforward and both call sites have different surrounding context (CLI uses `HashMap` lookups from a `GraphBuildOutput`, napi uses `SollInner` fields). A shared extraction into `soll-plugin` can happen later if a third consumer appears.

### napi wrappers

The `#[napi]` impl block on `Soll` gets three new methods that delegate to `self.inner.*` and convert types via `JsParsedHeader`.

### `JsParsedHeader` conversion type

Added to `conversions.rs`:

```rust
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsParsedHeader {
    pub sources: Vec<String>,
    pub hash: Option<String>,
}
```

## Section 3: TypeScript Types

`crates/napi/src/index.ts` additions:

- `ParsedHeader` interface (exported)
- Three new methods on the `SollInstance` interface:
  - `getGeneratedHeader(distPath: string): ParsedHeader | null`
  - `computeGeneratedHash(distPath: string, sources: string[]): string`
  - `stampGeneratedContent(content: string, sources: string[], hash: string, extension: string): string`
- `NativeBindings` interface updated to include the standalone functions (if any are standalone) or the methods flow through the class

## Section 4: `build.mjs` Integration

Replace the current build loop with a build-then-stamp pipeline:

```javascript
import { Soll, getGitRoot } from "../../crates/napi/src/index.ts";
import { relative } from "path";

// ... existing action discovery ...

const root = getGitRoot();
const soll = new Soll({ root, include: [] });

for (const name of actionNames) {
  const entrypoint = join(actionsDir, name, "src", "index.ts");

  const result = await Bun.build({
    entrypoints: [entrypoint],
    target: "node",
    outdir: join(actionsDir, name, "dist"),
    sourcemap: "linked",
    minify: false,
  });

  if (!result.success) {
    console.error(`Failed to build ${name}:`, result.logs);
    process.exit(1);
  }

  for (const output of result.outputs) {
    if (output.kind !== "entry-point") continue;

    const distRel = relative(root, output.path);
    const sourceRel = relative(root, entrypoint);
    const content = await output.text();
    const hash = soll.computeGeneratedHash(distRel, [sourceRel]);
    const stamped = soll.stampGeneratedContent(content, [sourceRel], hash, "js");

    await Bun.write(output.path, stamped);
    console.log(`Built and stamped ${distRel}`);
  }
}
```

Key properties:
- Bun builds to `outdir` (writes JS + sourcemap), then the entry-point output is read back from the `BuildArtifact`, stamped, and overwritten
- Source entrypoints come from what we pass to `Bun.build()`, becoming `@soll-source` lines
- Dist path comes from `output.path` on the build result
- Sourcemaps are not stamped (only `entry-point` kind outputs)

## Section 5: soll.toml Configuration

Add a `[plugins.generated]` section so the CLI can discover these dist files for freshness checks:

```toml
[plugins.generated]
files = [".github/actions/*/dist/*.js"]
```

This enables `soll config generated` (read-only) and `soll config generated --strict` (CI validation). The build script stamps explicitly and doesn't depend on this config.

## Section 6: CI Freshness Validation

Add a step to the `scope` job in `.github/workflows/ci.yml`, after the soll scope check:

```yaml
- name: Check generated file freshness
  run: ~/.local/bin/soll config generated --strict
```

The soll binary at `~/.local/bin/soll` is already built and cached by the `bootstrapSoll()` function in the soll action. The cache key is `soll-binary-{lockHash}-{treeHash}-{sha}` with prefix-match restore, so it's warm on any run where `Cargo.lock` and `crates/` haven't changed. No extra build or cache setup needed.

`--strict` exits non-zero when any generated file is stale or unstamped, catching forgotten rebuilds in PRs.

## Section 7: Initial Bootstrap

Existing dist files need an initial stamp. Two paths:

1. **Via build.mjs**: Run `bun run .github/actions/build.mjs` once after implementation. The build script stamps all outputs from scratch since `stampGeneratedContent` uses `replace_or_prepend_header` which prepends when no existing header is found.

2. **Via CLI**: `soll config generated --write --source <entrypoint>` for each dist file. More explicit but more manual.

Option 1 is the natural path — the first build after this change stamps everything.

## Out of Scope

- Stamping sourcemap files (`.js.map`) — only JS entry points are stamped
- Freshness checks for `packages/*/dist/` — separate concern, can be added later with the same pattern
- Bun build plugin integration — Bun's plugin API lacks post-build hooks
