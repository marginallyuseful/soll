# Webpack Integration Design

## Context

Soll ships `@marginallyuseful/soll-vite`, a Vite plugin that extracts chunk-to-source mappings from Vite's module graph via the `writeBundle` hook. These mappings feed the `BundlerReducer` pipeline, enabling browser test selection: changed source -> affected chunk -> affected test.

Webpack 5 has a rich plugin API with direct access to `compilation.chunks` and `compilation.chunkGraph.getChunkModules()`. This means we follow the soll-vite pattern (build plugin) rather than the soll-turbopack pattern (post-build sourcemap scanner). The plugin approach is better because it has direct access to the module graph and does not require sourcemaps to be enabled.

## Scope

**In scope:**
- Webpack 5 plugin that extracts chunk-to-source mappings via compilation API
- Path normalization for webpack module resources (absolute paths to git-root-relative)
- Query string stripping from `module.resource` paths
- Content hashing via sha256 (consistent with soll-vite and soll-turbopack)

**Out of scope:**
- Webpack 4 support (legacy, uses different chunk/module API without `chunkGraph`)
- CSS chunk tracking (consistent with soll-vite which only processes JS chunks)
- Module Federation remote modules (external, not part of the local source graph)
- Replacing the Vite or Turbopack integrations

## Package structure

```
packages/webpack/
  src/
    index.ts                         — SollWebpackPlugin class
    path-utils.ts                    — toGitRelative(), isInsideRoot()
    __tests__/
      index.test.ts                  — Mock compilation object, verify addNode/addEdge/commit
      path-utils.test.ts             — Unit tests for path normalization
  package.json
  tsconfig.json
  README.md
```

## Public API

```ts
export interface SollWebpackConfig {
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/**
 * Webpack plugin for soll -- extracts chunk-to-source mappings from the
 * compilation module graph and commits them as bundler plugin data for
 * browser test selection.
 *
 * @example
 * ```js
 * const SollWebpackPlugin = require("@marginallyuseful/soll-webpack");
 * module.exports = { plugins: [new SollWebpackPlugin()] };
 * ```
 */
export default class SollWebpackPlugin {
  constructor(config?: SollWebpackConfig);
  apply(compiler: Compiler): void;
}
```

## Plugin algorithm

### Hook: `compiler.hooks.afterEmit`

`afterEmit` fires after webpack writes output files to disk, providing access to the finalized `Compilation` object. This is analogous to Vite's `writeBundle` hook.

```
compiler.hooks.afterEmit.tapAsync("soll", (compilation, callback) => {
  1. Resolve gitRoot (from config or auto-detect via getGitRoot)
  2. Create Soll instance with enable: ["bundler"]
  3. Resolve outputPath from compilation.outputOptions.path

  4. For each chunk in compilation.chunks:
     a. For each fileName in chunk.files:
        - Skip non-.js files
        - Get asset via compilation.getAsset(fileName)
        - Skip if no asset source
        - Compute chunkPath = toGitRelative(resolve(outputPath, fileName), gitRoot)
        - Compute contentHash = sha256(source).subarray(0, 8).toString("hex")

     b. Get modules via compilation.chunkGraph.getChunkModules(chunk)
        - Filter to modules with .resource property (NormalModule only)
        - Strip query strings from resource paths (e.g., ?type=style)
        - Convert to git-root-relative via toGitRelative()
        - Filter out null results (outside git root)
        - Filter out node_modules/ paths

     c. If sourceFiles is non-empty:
        - soll.addNode(chunkPath, { plugin: "bundler", annotations: { type: "chunk", contentHash } })
        - For each sourceFile: soll.addEdge(chunkPath, sourceFile, { plugin: "bundler" })

  5. soll.commit("bundler")
  6. callback()
})
```

### Query string stripping

Webpack module resources may contain query strings appended by loaders:
- `src/App.tsx?type=style` (CSS extraction)
- `src/image.png?width=100` (image loaders)

Strip everything from the first `?` before path normalization:

```ts
function stripQuery(resource: string): string {
  const idx = resource.indexOf("?");
  return idx === -1 ? resource : resource.slice(0, idx);
}
```

### Path normalization

Identical to soll-vite. Webpack `module.resource` values are absolute paths (same as Vite's `OutputChunk.modules` keys):

```ts
function toGitRelative(absolutePath: string, gitRoot: string): string | null {
  const normalized = absolutePath.split("\\").join("/");
  const normalizedRoot = gitRoot.split("\\").join("/");
  if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) return null;
  return normalized.slice(normalizedRoot.length + 1);
}
```

### Module type filtering

Only `NormalModule` instances have a `.resource` property pointing to a source file. Other module types in webpack 5:
- `ExternalModule` — external dependencies, no source file
- `RawModule` — runtime/bootstrap code, no source file
- `ConcatenatedModule` — optimized module, contains inner modules with resources
- `DelegatedModule` — DLL references, no local source

For `ConcatenatedModule`, webpack exposes `.modules` (the inner modules). We iterate inner modules to extract their `.resource` values, ensuring concatenated/scope-hoisted modules still contribute source file edges.

## Differences from soll-vite

| Aspect | soll-vite | soll-webpack |
|---|---|---|
| Hook | `writeBundle(options, bundle)` | `compiler.hooks.afterEmit` |
| Module source | `OutputChunk.modules` keys (absolute paths) | `chunkGraph.getChunkModules(chunk)` -> `module.resource` |
| Chunk iteration | `Object.entries(bundle)` filtering `type === "chunk"` | `compilation.chunks` filtering `chunk.files` for `.js` |
| Content hash | `sha256(chunk.code).subarray(0, 8)` | `sha256(asset.source()).subarray(0, 8)` |
| Plugin shape | Returns `Plugin` object with name + hooks | Class with `apply(compiler)` method |
| Peer dep | `vite >=5.0.0` | `webpack >=5.0.0` |
| Query strings | Not present in Vite module IDs | Must be stripped from `module.resource` |
| Concatenated modules | N/A (Vite lists all original modules) | Must unwrap `ConcatenatedModule.modules` |

## Configuration

No webpack configuration changes required. The plugin reads the module graph that webpack already builds. Sourcemaps do not need to be enabled (unlike the turbopack scanner).

```js
// webpack.config.js
const SollWebpackPlugin = require("@marginallyuseful/soll-webpack");

module.exports = {
  plugins: [new SollWebpackPlugin()],
};

// With explicit git root
module.exports = {
  plugins: [new SollWebpackPlugin({ root: "/path/to/repo" })],
};
```

## Dependencies

- `@marginallyuseful/soll-native` (workspace) — for `Soll`, `getGitRoot`
- `webpack` (peer, >=5.0.0) — compilation API types
- No external sourcemap parsing library (direct module graph access)

## Testing strategy

### path-utils.test.ts

Pure unit tests, no I/O (identical to soll-vite):
- Absolute path to git-root-relative conversion
- Backslash normalization
- Paths outside git root return null
- Partial prefix match returns null
- node_modules filtering

### index.test.ts

Mock NAPI bindings and webpack compilation objects (same pattern as soll-vite tests):
- Single chunk with source modules -> correct addNode/addEdge/commit calls
- Multiple chunks -> all processed, single commit
- node_modules filtered from source files
- Chunks with only external modules -> skipped (no node/edge added)
- Non-.js chunk files -> skipped
- Content hash differs for different chunk content
- Query strings stripped from module resources
- ConcatenatedModule inner modules -> source files extracted
- No-op when gitRoot resolution fails
- commit("bundler") called after all nodes and edges

## File manifest

| Action | Path | Description |
|---|---|---|
| Create | `packages/webpack/package.json` | Package manifest with webpack peer dep |
| Create | `packages/webpack/tsconfig.json` | TypeScript config extending workspace base |
| Create | `packages/webpack/README.md` | Usage documentation |
| Create | `packages/webpack/src/index.ts` | SollWebpackPlugin class |
| Create | `packages/webpack/src/path-utils.ts` | toGitRelative(), isInsideRoot() |
| Create | `packages/webpack/src/__tests__/index.test.ts` | Plugin tests with mock compilation |
| Create | `packages/webpack/src/__tests__/path-utils.test.ts` | Path normalization tests |
