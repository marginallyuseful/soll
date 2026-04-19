# Dual-Format Build + Exports Map for Published Packages

## Overview

Move the three published packages (`soll-jest`, `soll-vitest`, `soll-bun`) to dual-format builds (ESM + CJS) with conditional exports maps. Fixes module format errors caused by ESM syntax in `.js` files without `"type": "module"`.

## Affected Packages

| Package | Entry points |
|---------|-------------|
| `@marginallyuseful/soll-jest` | `.`, `./jest-preset`, `./sequencer`, `./watch-plugin` |
| `@marginallyuseful/soll-vitest` | `.`, `./sequencer` |
| `@marginallyuseful/soll-bun` | `.`, `./preload` |

`@marginallyuseful/soll-build-tools` (private) gains a new helper but stays ESM-only.

## Build Pipeline

### Current

Source (ESM `.ts`) → oxc-transform → `.js` (ESM) + `.d.ts`

### New

Source (ESM `.ts`) → oxc-transform → `.js` (ESM) + `.d.ts`
                   ↘ esbuild transformSync → `.cjs` (CJS)
                   ↘ copy `.d.ts` → `.d.cts`

Each source file produces 5 artifacts: `.js`, `.js.map`, `.cjs`, `.d.ts`, `.d.cts`.

### CJS Transform

esbuild's `transformSync` converts the ESM output to CJS with `format: "cjs"`, `platform: "node"`. This handles `import`→`require`, `export`→`module.exports`, and `import.meta.url`→`__filename` conversion.

A shared `transformToCjs(esmCode, filename)` helper is added to `@marginallyuseful/soll-build-tools`.

## Package.json Structure

Each published package gets:

```json
{
  "type": "module",
  "main": "./dist/index.cjs",
  "module": "./dist/index.js",
  "types": "./dist/index.d.ts",
  "exports": {
    "./<entry>": {
      "import": { "types": "./dist/<entry>.d.ts", "default": "./dist/<entry>.js" },
      "require": { "types": "./dist/<entry>.d.cts", "default": "./dist/<entry>.cjs" }
    }
  }
}
```

- `"type": "module"` — `.js` files are ESM
- `main` — CJS fallback for legacy `require()` without exports map support
- `module` — ESM entry for bundlers that don't read exports maps
- `types` — TypeScript fallback
- `exports` — conditional exports with `types` listed first per TypeScript recommendation

## jest-preset.ts ESM Conversion

The current `jest-preset.ts` uses CJS syntax (`module.exports`, `require.resolve`). Convert to ESM:

```ts
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);

export default {
  testSequencer: require.resolve("./sequencer.js"),
  watchPlugins: [require.resolve("./watch-plugin.js")],
};
```

`createRequire` provides `require.resolve` for path resolution (returns file paths, not URLs). esbuild converts `import.meta.url` to `__filename` in the CJS output. Jest 30 (the peerDep) supports ESM.

## Dependencies

- Add `esbuild` as a devDependency of `@marginallyuseful/soll-build-tools`
- No new runtime dependencies in any published package
