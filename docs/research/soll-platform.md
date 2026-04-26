# Soll — an overlay for world class engineering teams

-----

## Table of Contents

1. Defining world-class engineering
-  1.1. The Case for a Next-Generation Engineering Platform
2. Soll Architecture
- 2.1. Soll Standards and Provisions
- 2.2. Soll Platform — Framework, infrastructure and toolchain
  - 2.2.1. Runtime infrastructure
  - 2.2.2. Development toolchain
  - 2.3.3. Agent-first coding environment

-----

# 1. Defining world-class engineering

World-class engineering means shipping high **quality** customer experiences with rapid **velocity**. 

Soll's mission is to provide as many engineers as possible with the tools they need to achieve world-class engineering performance.

**Quality**
- **Reliability**: 99.999% availability, <1% change failure rate

**Velocity**
- **Inner loop**
  - <1s dev environment start/rebuild (p90)
  - <1s validate (typecheck/lint/test) (p90)
- **Outer loop**
  - <5 min time-to-CI result (mean)
  - <10 min deployment frequency


-----

## 1.1. The Case for a Next-Generation Engineering Platform

Our engineers are customers of our platforms, processes, and tools. Empowering them to achieve 2x or 10x impact requires removing the friction that slows daily work and makes rapid iteration impossible—world-class engineering supercharges the creativity, flow, and delivery power of those building the product.

Many engineers feel held back by the limits of our ecosystem and infrastructure. Even those eager to experiment, ship faster, or adopt new ways of working run into the same walls:

- **Coding friction** — Engineers in many organizations are unable to fully leverage AI tooling because common large codebases tend to be fragmented, highly customized, or rely on proprietary frameworks. This fragmentation makes it challenging for both models and humans to efficiently reason about and manipulate the codebase as a cohesive whole.
- **Change throughput bottlenecks** — The pipeline for getting changes into production is tuned for today's pace, not tomorrow's. If an engineer (human or agent) could produce changes 10x faster, the CI/CD systems, reviews, and infrastructure would grind to a halt—it simply can't absorb or process changes at that rate without ballooning cost or risk.
- **Feedback & confidence gaps** — AI acceleration should let builders try more ideas and rapidly evolve the product. But without automated guardrails and clear, instant feedback, even a 2x productivity gain can quickly hit a ceiling: humans shouldn't review every line and every branch, but must still trust the quality and safety of what's shipping. The absence of the right signals and feedback loops keeps people from pushing the limits safely.

Engineering can only go 2x or 10x faster if our platform is designed as a force-multiplier for builders. Missing guardrails, slow feedback, or process friction keeps even the most ambitious engineers stuck at the old speed ceiling.

-----

# 2. Soll Architecture

Many of the thorniest engineering problems—defects, bugs, performance cliffs, or bottlenecks in velocity—can be traced back to an invisible but critical factor: the *conceptual distance* between code and its effects. When it is difficult for humans (and our systems and processes) to intuitively understand the consequences of a code change, two negative patterns emerge:

- **Defects slip through:** If engineers can't easily reason about the impact of a change, especially in complex or interconnected systems, errors become much more likely. Code might have wide-reaching or subtle effects far beyond what its author intended or anticipated.
- **Velocity stalls:** Fear of unintended side effects, lack of actionable feedback, and uncertainty around necessary tests or validation pathways all contribute to slower development cycles. Teams compensate with extra reviews, broad test runs, or rigid processes, sacrificing speed for confidence.

Bridging this conceptual gap—making the impact of code changes visible, explorable, and predictable—is where Soll makes its most important contribution. At its core, Soll aligns the *surface area of change* with its actual *blast radius* in the system: a small, well-scoped change only affects a tightly bounded set of files, tests, and behaviors. With precise, incremental tracking of the dependency graph and effect propagation, Soll lets both humans and automated agents reason about, verify, and ship changes with unprecedented accuracy and speed.

By compressing the "distance" between making a code change and understanding its real impact, Soll unlocks safer, faster iteration, dramatically reduces the opportunity for defects, and enables teams to move at the pace demanded by modern products.


## 2.1. Soll Standards and Provisions

To allow Soll to deliver its best performance and the fullest developer experience, we’ve defined an ideal shape for applications and codebases. When projects adopt these standards—covering code organization, APIs, and architectural patterns—Soll can optimize builds, deliver maximum quality, and unlock advanced features with world-class velocity.

However, it’s not required to conform fully to these standards to benefit from Soll. Existing codebases and apps can still take advantage of much of Soll’s power—especially fast incremental workflows and scoped verification—even if their structure isn’t ideal. Full adoption simply unlocks further improvements in build times, developer ergonomics, and automation.

### Standards — the ideal shape

The platform’s core performance properties (per-file caching, O(changes) workflows, CDN overlays, per-file output independence) all depend on a small set of structural properties in the source code. These are Soll’s **standards** — the constraints that, when met, allow the system to deliver its strongest guarantees with the simplest possible pipeline.

| Standard | Why it matters |
|----------|---------------|
| **ESM imports/exports** | Static analysis of the import graph requires statically-visible import and export statements. `require()` and `module.exports` are opaque to static analysis. |
| **Relative imports with extensions** | `./foo.ts` resolves to exactly one file with zero ambiguity. No probing, no config lookup, no environment-dependent behavior. Resolution is O(1) per specifier. |
| **Explicit named exports** (no `export *` barrels) | Symbol-level affected sets require knowing exactly which symbols a file re-exports. `export * from ‘./utils’` forces recursive parsing of the target at resolution time and prevents per-file transform independence. |
| **Root-relative paths as module IDs** | Per-file output caching uses the git-root-relative path (e.g. `src/components/App.tsx`) as the module identifier (see §2.2.2). Root-relative paths are inherently unique and derivable from a single file’s location — no global lookup table, no content hashing of dependencies, portable across machines and worktrees. |
| **No import cycles** | The graph must be a DAG for affected-set traversal, topological ordering of type-check / build tasks, and cache invalidation correctness. Cycles are a hard error. |
| **No dynamic imports with computed specifiers** | `import(‘./foo’)` with a literal string is fine — the specifier is statically visible. `import(variable)` is opaque and forces file-level fallback. |
| **Isolated declarations** | Per-file type-checking requires each file’s public API to be expressible without type inference from other files. This is the TypeScript `isolatedDeclarations` flag — it brings type-check work from O(project) to O(changed files + their declarations). |

A codebase that meets all of these standards gets the full Soll experience with the simplest, fastest pipeline: `ExactMatchReducer` resolves every specifier in one pass, every file’s output is independently cacheable, and the graph is a clean DAG with symbol-level precision.

### Provisions — absorbing brownfield complexity

Real codebases rarely meet every standard. TypeScript projects use path aliases (`@ui/tokens`), monorepos use workspace protocols (`workspace:*`), projects accumulate barrel files, and lockfiles gate which packages are valid. Rather than requiring migration before adoption, Soll handles these patterns through **provisions**: optional resolution strategies and analysis passes that absorb non-standard complexity at the platform level, so that downstream consumers (graph engine, affected-set, caching, output) see a normalized graph indistinguishable from a standards-conforming codebase.

Each provision maps to a specific config flag in `soll.toml`:

| Provision | What it absorbs | Default |
|-----------|----------------|---------|
| `file-relative` | Extension probing for extensionless relative imports (`./foo` → `./foo.ts`) | on |
| `tsconfig-paths` | Path alias resolution through tsconfig `paths`/`baseUrl` | off |
| `workspaces` | Cross-package resolution via workspace protocols (`workspace:*`, `workspace:^`) | on |
| `package-manager` | Lockfile-based validation of bare specifiers against npm/pnpm/yarn/bun lockfiles | off |
| `package-imports` | `#`-prefixed subpath imports via `package.json` `imports` field | on |
| `barrels` | Detection of barrel files and `export *` diagnostics | on |

Plugins extend provisions with language-specific and framework-specific reducers (Rust module resolution, Kotlin import resolution, Jest/Vitest config wiring, etc.) that follow the same principles.

Provisions are **not** degraded modes or compatibility shims. They are first-class resolution strategies that produce the same quality of graph output as standards-conforming code. The tradeoff is that each provision adds work to the resolution pipeline — a wider search space, more config to precompute, more specifier patterns to try. Standards-conforming code avoids this work entirely.

### Provision discovery: `soll diagnose`

Rather than requiring users to manually determine which provisions their codebase needs, Soll provides an auto-detection mechanism. `soll diagnose` runs the full pipeline with all provisions enabled, then uses **attribution** — tracking which reducer resolved each specifier — to determine the minimal set of provisions the project actually requires. The output is a recommended `soll.toml` with evidence comments showing exactly which reducers contributed and how many specifiers they resolved. This makes adoption data-driven rather than configuration-driven.

### Required internal properties of provisions

For provisions to support brownfield adoption without undermining the platform’s core guarantees, every provision must satisfy the following properties:

**1. Graph normalization**

A provision translates non-standard source patterns into the same normalized graph representation that standards-conforming code produces. When `tsconfig-paths` resolves `@ui/tokens` to `packages/ui/src/tokens.ts`, the resulting graph edge is identical to what `./tokens.ts` would produce. Downstream consumers — affected-set computation, per-file output caching, CDN overlays, the `soll inspect` API — are provision-agnostic. They operate on resolved file paths and never see the original non-standard specifiers.

This is the foundational property. It means that every platform capability described in §2.2 (per-file caching, browser-as-linker, agent-first dev) works identically for standards-conforming and provisioned codebases. The provision layer is the last place non-standard patterns are visible.

**2. Per-file locality**

Each provision resolves specifiers using only the current file’s content and precomputed static context (tsconfig, workspace topology, lockfile). No provision may require cross-file iteration at resolution time. This preserves the O(changes) property: when a file changes, only that file needs re-resolution. The static context (tsconfig, lockfile, workspace map) changes rarely and is recomputed as a whole when it does — but individual file resolution remains local.

Concretely: `ExtensionProbeReducer` probes the file index for candidate paths. `TsconfigPathsReducer` looks up the specifier in a precomputed alias map. `WorkspaceReducer` checks a precomputed workspace package index. None of these iterate over other source files.

**3. Monotonic precision**

Provisions can only improve resolution (turning unresolved specifiers into resolved edges), never degrade it. Disabling a provision may produce more `UnresolvedImport` diagnostics, but never incorrect resolutions. Enabling a provision may resolve specifiers that were previously unresolved, but cannot change or remove existing resolutions.

This is enforced by the pipeline’s reducer ordering: each reducer either resolves a specifier or passes it to the next reducer. A resolved specifier is never re-visited. The `ExactMatchReducer` runs first and catches the simplest cases; provisions handle progressively more complex patterns.

**4. Static precomputation**

All context a provision needs must be derivable from static project configuration: `tsconfig.json`, `package.json`, lockfiles, `Cargo.toml`. No provision in the resolution pipeline depends on runtime state, build output, or type information. This keeps the fast path fast — provisioned resolution is a lookup into precomputed data structures, not an on-demand computation.

The `bundler` and `browser-test` analysis provisions are a deliberate exception: they restore graph edges from previous build/test runs stored in plugin-specific stores. These are classified as *analysis provisions* (post-resolution enrichment), not *resolution provisions*, and their input is still a static artifact — just one produced by a previous pipeline stage rather than by project configuration.

**5. Attributable**

Every resolution a provision makes is traceable. The pipeline records which reducer resolved each specifier (the attribution map), enabling `soll diagnose` to auto-detect requirements and enabling operators to understand exactly what work the provision layer is doing. When a provision emits a `ProvisionAvailable` diagnostic (informing the user that a disabled provision could handle a pattern they’re encountering), the diagnostic names the specific provision and suggests the `soll.toml` change.

Attribution also enables provision cost analysis: a project can see that `tsconfig-paths` is resolving 12,000 specifiers and decide whether migrating to relative imports would be worth the reduction in pipeline work.

**6. Incremental safety**

Changing provision configuration (enabling/disabling a provision) changes the config content hash, which invalidates the graph cache entirely — the cache rebuilds from scratch for the new provision set. But within a cache epoch, provisions don’t introduce cross-file invalidation chains. Each file’s resolution depends on its own content + the static context, so a change to file A never forces re-resolution of file B through a provision (only through a direct import edge, which is core graph behavior).

**7. Complexity containment**

All provision-specific logic lives in the reducer pipeline (specifier reducers, graph reducers, enrichment reducers). The graph engine, affected-set computation, store/cache layer, CLI output, and napi bindings are completely provision-agnostic. This means that adding a new provision for a new non-standard pattern requires implementing a new reducer and a config flag — it does not touch the graph engine, the cache format, or the output contract.

### Provisions and the platform vision

The properties above are designed not just for the current tool (static import graph analyzer) but for the full platform vision described in §2.2:

- **Per-file output caching** (§2.2.2): Provisions normalize non-standard import patterns to root-relative path module IDs. A file that uses `import { theme } from ‘@ui/tokens’` gets resolved to `import { theme } from ‘packages/ui/src/tokens.ts’` in the output, making the output depend only on the file’s own content + resolved root-relative paths — cacheable per-file even though the source uses path aliases.

- **Browser-as-linker** (§2.2.2): CDN/localhost split loading works because the resolved graph has stable, location-independent module IDs regardless of how imports were written in source. Provisions ensure that a file compiled on CI (where `@ui/tokens` was resolved by `tsconfig-paths`) and a file compiled locally (where the same resolution happens) produce identical module references.

- **Agent-first environment** (§2.3.3): Agents operating on overlays don’t need to understand tsconfig paths, workspace protocols, or lockfile semantics. The provisions layer absorbs this complexity into the graph, and agents interact with the normalized graph API (`soll inspect`, `soll affected`) which speaks only in resolved file paths.

- **`soll diagnose` as onboarding**: New projects run `soll diagnose` once, get a data-driven `soll.toml`, and the platform works. There’s no manual configuration burden, no guessing which features to enable. The existing reducers *are* the detection logic.

### Standards as a migration target

Provisions make Soll usable today for brownfield codebases. Standards represent the ideal destination. The system is designed so that migrating toward standards is always beneficial and never required:

- Moving from `@ui/tokens` to `./tokens.ts` eliminates the `tsconfig-paths` provision → faster resolution, simpler config, one fewer thing that can break.
- Replacing `export *` barrels with explicit named exports → enables symbol-level affected sets through those modules.
- Adding `isolatedDeclarations` to tsconfig → enables per-file type checking at O(changes).

Each migration step is independent and immediately improves the codebase’s interaction with the platform. There is no cliff where you must adopt everything at once. Provisions ensure the platform works at every point along the migration spectrum.


-----

## 2.2. Soll Platform — Framework, infrastructure and toolchain

This document details Soll Platform’s core architecture and design.

### 2.2.1. Runtime infrastructure

Soll's runtime section is intentionally kept minimal. Rather than reinventing runtime infrastructure, Soll may provide thin adapters for common deployment targets (such as overlaying development builds onto production systems for rapid validation), but does not prescribe or ship a custom runtime stack. 

Soll does not aim to replace your server, dev server, or core production infra—instead, it focuses on static analysis, graph tracking, and build/test verification. Runtime architecture, request flows, and data handling remain the responsibility of the application and platform teams, with Soll tooling integrating as-needed at the development and CI/CD layer.

### 2.2.2. Development tooling

The Soll toolchain performs work only on files that have changed—when they change. It opportunistically integrates with existing developer tooling (such as test runners), and strategically wraps or replaces components like the dev server when deeper integration unlocks significant efficiency gains. You never need to process the entire repository, rebuild the full application, or repeat work already completed. Builds, linting, type-checking, and testing scale with the size of each change, not the size of the codebase: `O(changes)` instead of `O(repo)`.

#### Working in *O(changes)* rather than *O(repo)*

We can’t escape the need to parse files, but we can change *when we do it*. Parsing all files on demand means **repeating work already done**: other developers, CI jobs, and previous build steps have already parsed those files.

But it’s not as simple as “caching” the work we did previously. We need to ensure we have a *correct* cache, and that means we need a clear understanding of what we’re caching and when it gets invalidated.

*Write-time* for a source code file means when *that file is modified* (i.e. in your editor or in a PR etc).

#### What we need from our source files

There are two types of task being performed, regardless of what task we’re trying to perform:

|**Metadata**                                                                        |**Contents**                                           |
|------------------------------------------------------------------------------------|-------------------------------------------------------|
|Gathering information about the code, such as understanding exports and imports etc.|Transforming the code (e.g. to produce production code)|

#### Metadata

We want to move the work of understanding **metadata** from *read-time* to *write-time*.

We do that by *collecting metadata* from each file via a per-file pipeline: `source → parse → extract`

#### Facts collecton

**Don’t repeat work you’ve already done** — start from an existing cache, extract metadata from changed files only, then write a new up-to-date cache.

**Facts Update:** Read cache → extract changed files → retain unchanged → write cache

Example with 8 files (3 changed, 5 unchanged):

- Work done: 3/8 files (37%)
- Savings: 63% of work skipped

We extract only what the toolchain needs, encoded efficiently—a *succinct summary* of source files, not their content.

|Number of files|Metadata size|Cache size|
|---------------|-------------|----------|
|500k           |100 bytes    |50MB      |
|500k           |5KB          |**25GB**  |

JSON would take *many seconds* to read and write at this scale. Instead, we memory-map the file (the OS pages only what’s read) and zero-copy serialize the data (no work before write or after read).

With incremental updates, only a few files change at a time. Rather than rewriting the entire cache, we use an append-only file: new records append to the end and take precedence, with occasional compaction to reclaim space.

> Locally, we don’t want to apply compression because that would mean more work on read/write. We always compact and compress before sending caches across the network.

#### Facts Cache Structure

Append-only file of serialized Facts records, indexed by path (last record wins).

**Append-Only File structure:**

- Records are appended; old records are never modified or deleted.
- On read, scan forward and build index: `path → last offset`.
- Later records for the same path overwrite earlier ones in the index.
- Compaction: optionally rewrite file with only latest records.

#### Cache Structure & Cold Starts

Typically, developers must build everything from scratch the first time. We call these **Cold Starts**.

Because cache records depend only on individual file contents, they can be shared between CI and local development. **This eliminates cold starts entirely—for new developers and for large jumps between commits.**

**Remote caches** — Fetch CI cache at merge-base, update locally with changed files:

1. Fetch `cache@C` from CI (CI builds cache for every master commit)
1. Update with local changes → Facts Update (only re-extract facts for changed files)
1. Result: up-to-date local cache `cache@Z` ✓ Ready to bundle

> **Key insight:** CI already built the cache for every commit on master. We fetch the cache from the merge-base commit (the last common ancestor), then only need to re-extract facts for files changed in our branch. This avoids a full rebuild and saves significant time.

#### Contents

Each file also needs to be transformed for different purposes—development, production, etc. This is conceptually a pipeline:

**`source → Parse → Transform → Print → output`**

Our goal is to move as much of this work from *read-time* to *write-time* as possible—ideally producing the production output for a file the moment it is modified, eliminating a huge amount of repeated work.

Existing toolchains struggle with this because production output often *mixes* information from many files. For Soll, we need to identify and eliminate all *external info*. The key question for any piece of transformed output: *where does this information come from, and when does it need to change?*

**The Problem: External Information in Transformed Output**

Traditional bundlers produce module IDs from external information (content hashes of dependencies, resolved paths, global look-aside tables). All three depend on OTHER files — output cannot safely be cached per-file.

**The Solution: Use Root-Relative Paths as Module Identifiers**

Soll uses git-root-relative paths (e.g. `src/components/App.tsx`) as module identifiers throughout. All `FileId` values, graph nodes, cache keys, and output references use forward-slash-separated paths relative to the repository root.

- ✓ **Inherently unique** — two files cannot share the same path
- ✓ **Derivable from each file’s location** — no global table required
- ✓ **Stable across machines and worktrees** — the same file always gets the same ID
- ✓ **Not invalidated by other files changing** — a file’s path depends only on its own location
- ✓ **Output depends ONLY on this file’s content + its root-relative path — safely cacheable**

**Comparison:**

|Property            |Traditional (content hash)|Incremental (root-relative path)|
|--------------------|--------------------------|--------------------------------|
|Module ID source    |`hash(file_content)`      |`root_relative(path)`           |
|Dependency ID source|`resolve(specifier)`      |`root_relative(resolved_path)`  |
|Invalidated by      |Any dependency change     |Only this file’s change         |
|Cacheable per-file? |✗ No                      |✓ Yes                           |
|Write-time work?    |✗ Must redo at read time  |✓ Done once, cached             |
|Portable?           |✗ Varies by environment   |✓ Same across machines          |

**Module Identifiers Across Bundlers**

*Scenario: `src/App.tsx` imports `src/SummaryHeading.tsx`*

|Bundler                                         |ID Source                                                     |Blocks per-file caching?|
|------------------------------------------------|--------------------------------------------------------------|------------------------|
|**Webpack** (deterministic, default prod)       |`hash(dep’s path)` — resolved at bundle time                  |Yes — Other file        |
|**Rspack** (webpack-compatible)                 |`hash(dep’s path)` — mirrors Webpack exactly                  |Yes — Other file        |
|**Parcel** (xxHash base62 encoded)              |`hash(dep’s path)` — xxHash of relative path from project root|Yes — Other file        |
|**Turbopack** (numeric hash from path + content)|`hash(dep’s path)` — hash of dep’s resolved path              |Yes — Other file        |
|**Rolldown** (ESM, scope hoisting / concat)     |Global scope analysis — symbol names from global analysis     |Yes — Global analysis   |

We cannot safely cache the result of **transform**ing *this file* whilst information from other files forms part of its output.

Soll solves this by exclusively using **root-relative paths** as module identifiers:

- **Derivable from each file’s location** — no external information needed.
- **Not part of resolution** in the traditional sense — the path is the identity, not invalidated by other files changing.
- **Uniqueness guaranteed by the filesystem** — unlike file stems, which can collide across directories.

#### Tasks — Making each tool O(changes)

Each tool in our toolchain needs to use this differently:

|Tooling              |How does this become *O(changes)*?                                                                                                                                                                                                                                                                                                                                                                                                     |
|---------------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
|**Linting**          |We eliminate the idea entirely of a lint rule operating based on other code (including reading package.json’s). Lint rules are there to validate *local* conditions — i.e. that all variables are used, that you spread the fragments of components you import etc. *Note: It’s fine to have some config, which can be static and passed in the lint rule setup. That way, if the lint config changes we necessarily re-run all lints.*|
|**Global Validation**|These are a derived validation on top of the FactsMap. Examples: checking that all files are globally unique; checking that all imports are resolvable; understanding the full set of third-party dependencies (including which named exports are being used); validating that there’s no unused exports.                                                                                                                              |
|**Type Checking**    |All files want to be independently checkable. That requires Isolated Declarations to bring the work per PR to: check [changed files + declarations of their dependencies]. That still leaks to long-paths of signatures, so we also require Project References to ensure that those types form a non-cycling DAG of packages so they can be built and summarised / cached in topologically order.                                      |
|**Testing**          |The FactsMap core powers dependency graph driven test selection (as it does today in our existing test selection system).                                                                                                                                                                                                                                                                                                              |
|**Bundling**         |Detailed in *Near instantaneous chunking and packaging*.                                                                                                                                                                                                                                                                                                                                                                               |
|**Serving**          |See below.                                                                                                                                                                                                                                                                                                                                                                                                                             |

#### Development Server — Re-using production assets

Now that we’ve made the compilation of each file independent of other inputs, we’re able to move that work to write-time.

**Development Toolchain** — How write-time metadata and content flow from CI to local development:

```
CI side:
  500,000+ files (on every commit to main)
    ↓ Per-file pipeline (each file processed independently)
      METADATA: Parse source, extract facts
                Imports, exports, types, hooks, components
      CONTENT:  Transform with file-stem IDs
                No cross-file dependencies needed
      Work done at write-time, not read-time
    ↓
  Facts Cache + Output Cache
    Stored at each git commit
    Published to cache store

DEVELOPER side:
  Merge-base cache (from CI) + ~10 files (local changes)
    ↓ fetch at mergebase
  Per-file pipeline (changed files only)
    METADATA: Parse, extract facts
    CONTENT:  Transform
    Same pipeline, fewer files
    ↓
  Merge: CI cache + new results
    ↓
  Facts Cache + Output Cache
    Complete for entire repo
    Without downloading all source files

✗ NOT needed: 499,990 unchanged source files
              Not downloaded. Not processed. Not stored locally.

✓ Developer only needs: Merge-base cache + ~10 changed files
                        = complete, up-to-date metadata and transforms for the entire repo
```

This pattern is common in distributed build systems like Buck or Bazel. Because those tools target native development—where each binary is built from a DAG of intermediate compilation artifacts—they lean on Remote Execution and intermediate artifact caching.

#### Browser as Linker

CI builds to CDN. Dev server rebuilds only changes. Browser links both sources at runtime.

```
CI / WRITE TIME:
  50,000+ source files → Per-file Pipeline → Facts Cache + Output Cache → publish → CDN

DEVELOPER / LOCAL:
  Merge-base Cache (from CI)  ─┐
                               ├→ Dev Server ──────────────────────────→ CDN
  ~10 Changed Files ──────────→  (Merges cache + local output)          49,990 module files
  (Pipeline: changed only)       page.html: CDN refs + local refs        Unchanged, immutable
                                                                          Published by CI

Browser:
  ~44 modules from CDN  +  6 modules from dev server
```

Browsers are effectively *linkers*. They’ll run 10 script tags from localhost (as most bundlers do) or 10 from a CDN (as users get in production). What if you give them 5 from localhost and 5 from production? **It just works.** Because each file is built independently, the browser links them at runtime. The dev server serves only changed files—all unchanged production assets come directly from CDN.

-----

### 2.3.3. Agent-first coding environment

The toolchain’s latency and cost reductions are key to high-scale AI-native development. We can go further by removing the need to provision a full dev machine, clone the repo, and install dependencies before starting an agent session. Soll’s toolchain operates only on changed files and eliminates the local dev server requirement—agents can read files from the mergebase via a virtual filesystem and write changes to an *overlay layer* (replacing the concept of a git branch). Changed files are overlaid by Soll’s dev server on top of production assets for local dev, testing, staging, and deployment.

CI/CD pipelines will work with *pointers to overlays* instead of branches and commits. Git constructs remain for version control and reviews, but for most of the inner and outer dev loop we avoid the overhead of clones, branches, and pull requests for agent sessions—enabling hundreds or thousands of agents to operate on the codebase in parallel.

