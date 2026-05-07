# @marginallyuseful/soll-eslint-plugin

ESLint plugin for soll. Enforces workspace-root-relative imports of the form
`<prefix><root-relative-path>` (default `-/`) for every local import — anything
that resolves to a file inside the workspace.

## Install

```sh
npm install -D @marginallyuseful/soll-eslint-plugin
# or: bun add -D @marginallyuseful/soll-eslint-plugin
```

The plugin depends on `@marginallyuseful/soll-native`. Platform-specific binaries
are distributed as optional dependencies; reinstall your package manager's
lockfile to ensure the right binary is fetched for your platform.

## Usage (flat config)

```js
// eslint.config.mjs
import sollPlugin from "@marginallyuseful/soll-eslint-plugin";

export default [
  {
    plugins: { soll: sollPlugin },
    rules: {
      "soll/prefer-root-relative-imports": "error",
    },
  },
];
```

Or use the bundled preset:

```js
import sollPlugin from "@marginallyuseful/soll-eslint-plugin";

export default [{ plugins: { soll: sollPlugin } }, ...sollPlugin.configs.recommended];
```

## Rule: `soll/prefer-root-relative-imports`

Reports any local import whose specifier doesn't equal `<prefix><resolved-root-relative-path>`. Fully autofixable. See the design spec for full semantics.

### Options

```ts
type Options = {
  prefix?: string; // default: "-/"
  unresolved?: "skip" | "report"; // default: "skip"
};
```
