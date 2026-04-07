# Brief: Jest Mock Fact Collector & Manual Edge API

## Problem

The current `JestMockCollector` treats `jest.mock('./foo')` as a real dependency edge — identical to a static import. This is wrong: `jest.mock` replaces the module with an auto-mock, so the test's behavior does not depend on `./foo`'s implementation. Conversely, `jest.requireActual('./foo')` inside a mock factory does create a real dependency, but isn't detected today.

Additionally, Jest tests have implicit dependencies on config files (e.g. `jest.config.ts`, `babel.config.js`, `tsconfig.json`) that don't appear in the import graph. There's no mechanism to express "this test should be marked affected if `jest.config.ts` changes."

## Current State

| Capability | Status |
|---|---|
| `jest.mock('./path')` detection | Detected by `JestMockCollector`, added as `DynamicImportRecord` → becomes a normal edge |
| `jest.requireActual('./path')` | Not detected |
| `jest.unmock('./path')` | Not detected |
| `jest.doMock()` / `jest.dontMock()` | Not detected |
| Edge severance (removing edges) | Not possible — `ImportGraph` has no `remove_edge()` |
| Manual edge addition (config deps) | Not possible — no post-construction mutation API |
| Persistence of manual edges | Does not exist |

## Desired Behavior

### 1. Edge severance for `jest.mock()`

When a test file contains:

```ts
jest.mock('./utils');
import { helper } from './utils';
```

The static import `→ ./utils` edge should be severed (excluded from affected-set traversal). The test should NOT be marked affected when `./utils` changes, because Jest replaces it entirely with an auto-mock.

### 2. Edge preservation for `jest.requireActual()`

When a mock factory uses `requireActual`:

```ts
jest.mock('./utils', () => ({
  ...jest.requireActual('./utils'),
  expensiveFn: jest.fn(),
}));
```

The `→ ./utils` edge should be kept (or re-added if severed by the `jest.mock` call above). The test depends on the actual implementation of everything except `expensiveFn`.

### 3. Edge restoration for `jest.unmock()`

```ts
jest.mock('./utils');
jest.unmock('./utils');
import { helper } from './utils';
```

> what about this

```ts
beforeAll(() => {
  jest.mock('./utils');
});

afterAll(() => {
  jest.unmock('./utils');
});
import { helper } from './utils';
```

`jest.unmock('./specifier')` cancels a prior `jest.mock()` for the same specifier. The edge `→ ./utils` should be kept — the module is no longer mocked at runtime.

### 4. Manual edges for implicit config dependencies

The Jest integration should be able to declare additional edges like:

```
test-file.test.ts → jest.config.ts
test-file.test.ts → tsconfig.json
```

These don't come from import analysis — they're implicit runtime dependencies. If `jest.config.ts` changes, all tests that refer to it according to test data should re-run.

## Decisions

### 1. Edge severance lives in the collector output, not a graph reducer

Extend `CollectorOutput` with a `removed_imports` field. During fact extraction, the pipeline removes any static import whose specifier matches a `removed_imports` entry before edges are ever created.

No edge churn (build then remove), no new reducer type, collector owns full logic — detection and intent in one place.

### 2. Manual edges via NAPI fluent API

`scope.addEdge(from, to)` and `scope.removeEdge(from, to)` on the `FileScope` instance. The Jest integration calls these before `getAffectedFiles()`. The NAPI `removeEdge` is for use cases like config-driven mocks or other test runners — not needed for Jest mock severance (which the collector handles).

### 3. No persistence

The Jest integration re-supplies manual edges on every invocation. The Rust core stays stateless.

## Design

### Assumptions

- **Specifier matching is string-equal.** `removed_imports` matches against raw specifiers, not resolved FileIds. `jest.mock('./utils')` only severs an import of `'./utils'`, not `'../foo/utils'` even if they resolve to the same file. In practice people use the same specifier string in both the mock call and the import.
- **`addEdge` auto-adds missing nodes.** If the target file (e.g. `jest.config.ts`) isn't in the graph because it wasn't in the `include` glob, `addEdge` creates a node for it (with content hash for change detection).
- **`requireActual` always wins.** `jest.requireActual('./path')` unconditionally preserves the edge regardless of any `jest.mock` for the same specifier. It is not scoped to the enclosing factory — it's a global signal for that specifier within the file.

### CollectorOutput changes

```rust
enum ImportAction {
    Add,    // requireActual, or mock cancelled by unmock — append to imports
    Remove, // mock/doMock with no requireActual or unmock — subtract from static imports
}

CollectorOutput {
    import_actions: HashMap<ModuleSpecifier, ImportAction>,
    annotations: ...,
}
```

A single map with one verdict per specifier. No ambiguity when a specifier appears in multiple jest calls — the collector resolves conflicts internally and the pipeline just reads the final action. `dynamic_imports` is replaced by this field. This is a breaking rename across all collectors (`DynamicRequireCollector`, `ReactLazyCollector`) and the extraction pipeline — they now emit `import_actions` with `ImportAction::Add` entries instead of `dynamic_imports`.

### JestMockCollector evolution

The collector detects all five Jest mock APIs:

| Call | Effect |
|---|---|
| `jest.mock('./path')` | Severs edge → adds specifier to `removed_imports` |
| `jest.doMock('./path')` | Severs edge → adds specifier to `removed_imports` |
| `jest.unmock('./path')` | Restores edge → cancels a prior `mock` for that specifier |
| `jest.dontMock('./path')` | Restores edge → cancels a prior `doMock` for that specifier |
| `jest.requireActual('./path')` | Preserves edge → adds specifier to `added_imports`, cancels severance |

The collector resolves all calls into a single `import_actions` map — one verdict per specifier:

- `jest.mock('./utils')` → `{ './utils': Remove }`
- then `jest.requireActual('./utils')` → `{ './utils': Add }` (overwrites — requireActual always wins)
- `jest.mock('./foo')` + `jest.unmock('./foo')` → entry removed from map (no action, static import untouched)

No downstream conflict resolution needed.

### Pipeline integration

```
Parse phase:
  JestMockCollector detects jest.mock/unmock/doMock/dontMock/requireActual
  → returns added_imports and removed_imports

Fact merge phase:
  Pipeline merges collector output into FileFact
  For each entry in import_actions:
    Add → append to the file's import list
    Remove → subtract matching specifier from static imports
  → edges for severed specifiers are never created

Post-construction (JS side):
  Jest integration calls scope.addEdge() / scope.removeEdge()
  Then scope.getAffectedFiles(changedFiles)
```

### NAPI surface

```ts
const scope = new FileScope({ root, include });

scope
  .addEdge('src/app.test.ts', 'jest.config.ts')
  .addEdge('src/app.test.ts', 'tsconfig.json')
  .removeEdge('src/app.test.ts', 'src/mocked-util.ts');

const affected = scope.getAffectedFiles(changedFiles);
```

Requires:
- `ImportGraph::add_edge(from, to)` already exists — needs NAPI exposure with path-to-FileId resolution; auto-adds target node if missing
- `ImportGraph::remove_edge(from, to)` — new method, removes from both `imports` and `imported_by` indices
- NAPI methods `addEdge(from: string, to: string): this` and `removeEdge(from: string, to: string): this` — return `this` for chaining
- Path-to-FileId resolution in the NAPI layer for both methods
