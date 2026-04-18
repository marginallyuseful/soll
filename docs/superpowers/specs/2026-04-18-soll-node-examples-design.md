# soll-node-examples

Standalone GitHub repo demonstrating soll-powered test selection with bun test, jest, and vitest.

## Goal

Show prospective and existing users how to wire soll into each major Node.js test runner, with a dependency graph non-trivial enough to demonstrate that soll actually skips unrelated tests.

## Repo structure

Bun workspace monorepo at `github.com/marginallyuseful/soll-node-examples`.

```
soll-node-examples/
  package.json              # bun workspace root
  bun.lock
  .github/workflows/ci.yml  # PR-triggered CI showing --base main
  README.md
  packages/
    app/                    # shared source library
      package.json          # name: @soll-node-examples/app
      src/
        math.ts
        format.ts
        validate.ts
        index.ts
    bun-example/
      package.json
      bunfig.toml
      tests/
        math.test.ts
        format.test.ts
        validate.test.ts
    jest-example/
      package.json
      jest.config.ts
      tests/
        math.test.ts
        format.test.ts
        validate.test.ts
    vitest-example/
      package.json
      vitest.config.ts
      tests/
        math.test.ts
        format.test.ts
        validate.test.ts
```

## App library (`packages/app`)

Four modules forming this import graph:

```
index.ts --> format.ts --> math.ts
         --> validate.ts (standalone)
```

### Modules

**math.ts** — pure arithmetic functions.

```ts
export function add(a: number, b: number): number {
  return a + b;
}

export function multiply(a: number, b: number): number {
  return a * b;
}
```

**format.ts** — string formatting that depends on math.

```ts
import { add, multiply } from "./math";

export function formatSum(a: number, b: number): string {
  return `${a} + ${b} = ${add(a, b)}`;
}

export function formatProduct(a: number, b: number): string {
  return `${a} * ${b} = ${multiply(a, b)}`;
}
```

**validate.ts** — standalone validation, no internal imports.

```ts
export function isPositive(n: number): boolean {
  return n > 0;
}

export function isEven(n: number): boolean {
  return n % 2 === 0;
}
```

**index.ts** — barrel re-export.

```ts
export { add, multiply } from "./math";
export { formatSum, formatProduct } from "./format";
export { isPositive, isEven } from "./validate";
```

### Demo scenario

Changing `math.ts` triggers `math.test` + `format.test` but skips `validate.test`. Changing `validate.ts` triggers only `validate.test`. This is visible in both local runs and CI logs.

## Runner packages

All three contain identical test logic, differing only in runner config.

### Dependencies

Each runner package depends on:
- `@soll-node-examples/app` (workspace)
- `@marginallyuseful/soll-native`
- Runner-specific soll adapter

| Package | Extra deps |
|---------|-----------|
| `bun-example` | `@marginallyuseful/soll-bun` |
| `jest-example` | `@marginallyuseful/soll-jest`, `jest`, `@jest/globals`, `@swc/jest`, `@swc/core` |
| `vitest-example` | `@marginallyuseful/soll-vitest`, `vitest` |

### Test files

Each runner package has three test files under `tests/`. They import from `@soll-node-examples/app` and exercise the corresponding module:

- `math.test.ts` — tests `add` and `multiply`
- `format.test.ts` — tests `formatSum` and `formatProduct`
- `validate.test.ts` — tests `isPositive` and `isEven`

### Runner config

**bun-example/bunfig.toml:**

```toml
[test]
preload = ["@marginallyuseful/soll-bun/preload"]
```

**jest-example/jest.config.ts:**

```ts
import type { Config } from "jest";

const config: Config = {
  preset: "@marginallyuseful/soll-jest",
  transform: {
    "^.+\\.tsx?$": "@swc/jest",
  },
};

export default config;
```

**vitest-example/vitest.config.ts:**

```ts
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    sequence: {
      sequencer: "@marginallyuseful/soll-vitest/sequencer",
    },
  },
});
```

## CI workflow

Single GitHub Actions workflow (`.github/workflows/ci.yml`) triggered on pull requests against `main`.

### Steps

1. Checkout with full history (`fetch-depth: 0` — needed for `--base main`)
2. Setup bun
3. `bun install`
4. Run each runner with soll test selection:
   - `cd packages/bun-example && bun test`
   - `cd packages/jest-example && bunx jest`
   - `cd packages/vitest-example && bunx vitest run`

Each runner's soll adapter uses `--base main` implicitly (detecting CI environment and PR base branch). The CI logs show which tests were selected and which were skipped.

### Workflow file

```yaml
name: CI
on:
  pull_request:
    branches: [main]

jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - uses: oven-sh/setup-bun@v2

      - run: bun install

      - name: Bun tests
        run: bun test
        working-directory: packages/bun-example

      - name: Jest tests
        run: bunx jest
        working-directory: packages/jest-example

      - name: Vitest tests
        run: bunx vitest run
        working-directory: packages/vitest-example
```

## README

The root README should cover:

1. What this repo demonstrates (one paragraph)
2. Prerequisites: bun, git
3. Setup: `bun install`
4. Running each example with instructions to modify a file and see selective test runs
5. How it works: brief explanation of soll's import graph analysis
6. Links to soll docs and each adapter package

## Out of scope

- Watch mode demos (future addition)
- Custom soll configuration (use defaults)
- Non-TypeScript examples
- Deployment or publishing of the example repo
