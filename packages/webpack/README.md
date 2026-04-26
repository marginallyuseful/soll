# @marginallyuseful/soll-webpack

Webpack 5 plugin for soll — extracts chunk-to-source mappings for browser test selection.

## Usage

```js
// webpack.config.js
const SollWebpackPlugin = require("@marginallyuseful/soll-webpack");

module.exports = {
  plugins: [new SollWebpackPlugin()],
};
```

## How it works

1. Hooks into `compiler.hooks.afterEmit` after webpack writes output
2. Iterates `compilation.chunks` and extracts modules via `chunkGraph.getChunkModules()`
3. Normalizes absolute module paths to git-root-relative paths
4. Writes chunk-to-source mappings to the soll bundler plugin store

The `@marginallyuseful/soll-playwright` fixture reads these mappings for test selection.

## Options

| Option | Type     | Default     | Description       |
| ------ | -------- | ----------- | ----------------- |
| `root` | `string` | auto-detect | Git root override |
