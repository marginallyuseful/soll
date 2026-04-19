# @marginallyuseful/soll-build-tools

Shared build utilities for soll workspace packages.

## Why this package exists

The soll monorepo uses a `-/` root-relative import alias during development. At build time, these imports must be rewritten to either bare package names (`@soll/native`) or relative `.js` paths. This package provides the rewriting logic so each package's build script doesn't duplicate it.

## API

### `getWorkspacePackages(repoRoot)`

Scans `packages/*/` and `crates/napi/` for `package.json` files. Returns a `Map<string, string>` mapping directory prefixes to published package names.

### `rewriteImportPaths(source, sourceFileRootRel, repoRoot, workspacePackages)`

Rewrites `-/<root-relative-path>.ts` imports in source code:

- If the target is inside a workspace package, rewrites to the bare package name
- Otherwise, rewrites to a file-relative `.js` path

## Usage

```js
import { getWorkspacePackages, rewriteImportPaths } from "@marginallyuseful/soll-build-tools";

const packages = getWorkspacePackages(repoRoot);
const output = rewriteImportPaths(source, "packages/jest/src/index.ts", repoRoot, packages);
```
