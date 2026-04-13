# Feature Brief — GitHub Actions as a Soll Language

## Problem

Soll's CI scope action (`scope.ts`) force-rebuilds all artifact groups when any
file under `.github/workflows/` changes. This is because soll cannot reason about
the dependency structure within CI configuration: which jobs reference which
actions, and which jobs depend on each other via `needs:`.

In practice, editing a single step in the `build-napi` job triggers a full
rebuild of CLI binaries, npm publishing, Homebrew updates, and everything else.
The existing path-prefix heuristics in `scope.ts` handle source-to-job mapping
well, but CI-infra-to-CI-infra dependencies are a blind spot that forces the
blunt `forceAll` fallback.

### Concrete scenario

```
# Developer edits .github/actions/build-napi/action.yml
# to change a caching strategy

# Current behavior:
#   scope.ts sees .github/ change → forceAll = true
#   All 3 build-cli targets, 3 build-napi targets, check-packages,
#   publish-npm, publish-homebrew all run (~15 min CI time)

# Desired behavior:
#   soll sees build-napi/action.yml changed
#   Graph shows: ci.yml#build-napi → build-napi/action.yml (uses edge)
#   ci.yml#check-packages → ci.yml#build-napi (needs edge)
#   ci.yml#publish-npm → ci.yml#build-napi (needs edge)
#   Only build-napi matrix + check-packages + publish-npm run
#   build-cli matrix + publish-homebrew skipped
```

---

## Scope

### In scope

- Add `Language::GitHubActions` variant to soll's language system
- Parse `.github/workflows/*.yml` and `.github/actions/*/action.yml` files
- Extract import edges: local `uses:` references, `needs:` job dependencies,
  reusable workflow calls
- Structural diff for workflow files: per-job content hashing with shared-key
  folding, producing changed virtual job nodes
- Virtual job nodes in the import graph with `gha.job` annotation
- Unified output model: `data.files` and `data.changedFiles` always use the
  annotated `AffectedFileEntry` type (dropping `Simple`/`Explained` enum)
- Update `scope.ts` to consume annotations instead of path-prefix heuristics
  for CI-infra changes

### Out of scope

- Parsing `run:` step contents for file references (unreliable, shell is
  not statically analyzable)
- External action resolution (`actions/checkout@v6` → treated as external
  package, no graph edge into repo files)
- Source-file-to-job bridging (stays in `scope.ts` as path-prefix rules;
  soll handles CI-to-CI edges only)
- `Cargo.lock` force-all removal (separate concern)
- Reusable workflow `inputs`/`outputs` tracking (reusable workflows are
  treated as opaque file nodes)

---

## Design

### 1. Language and file detection

Add a `Language::GitHubActions` variant. File classification is **path-based**,
not purely extension-based, because `.yml` files are already classified as
`DataLanguage::Yaml`. Detection uses path pattern matching:

| Pattern | Classification |
|---------|---------------|
| `.github/workflows/*.yml` / `.yaml` | `Source(Language::GitHubActions)` — workflow file |
| `.github/actions/*/action.yml` / `.yaml` | `Source(Language::GitHubActions)` — composite action |
| All other `.yml` / `.yaml` | `Data(DataLanguage::Yaml)` — unchanged |

`FileCategory::from_path` gains a path-aware pre-check: if the path matches
a GHA pattern, return `Source(Language::GitHubActions)` before falling through
to extension-based dispatch. This is the minimal change to the classification
system — existing YAML handling remains untouched.

### 2. Node granularity

**Composite action files** — one `FileNode` per file, same as any other source
file. The file path is `.github/actions/<name>/action.yml`.

**Workflow files** — one virtual `FileNode` per job defined in the workflow. The
virtual node path uses a `#` fragment separator:

```
.github/workflows/ci.yml#build-cli
.github/workflows/ci.yml#build-napi
.github/workflows/ci.yml#scope
```

Virtual nodes carry a `gha.job` annotation (see section 5). The workflow file
itself does NOT get a node — only its jobs do. This ensures that when a job
is affected, consumers know exactly which job, not just "something in ci.yml."

### 3. Parser

A new `GitHubActionsParser` implementing the `LanguageParser` trait. It handles
both workflow files and composite action files, dispatching on the path pattern.

The `LanguageParser::parse` method returns a single `ParsedFile`. For workflow
files, which produce multiple virtual nodes, the parser returns a
`ParsedFile` containing a `Vec<VirtualNode>` — one entry per job. Each
`VirtualNode` carries its own path (`ci.yml#build-cli`), content hash,
import records, and `GhaJobInfo` annotation. The graph builder expands these
into individual `FileNode` + `FileEdge` entries. This keeps the parser trait
unchanged while supporting the one-file-to-many-nodes expansion.

**For composite action files (`action.yml`):**

Parse YAML, extract `runs.steps[].uses` values. For each `uses:` value:
- If starts with `./` → local action reference → `ImportRecord` with specifier
  resolved to `<repo-root-relative path>/action.yml`
- Otherwise → external action → external package record (e.g.,
  `actions/checkout@v6`)

**For workflow files (`*.yml` under `.github/workflows/`):**

Parse YAML, iterate `jobs.<key>` entries. For each job:
- Emit one `VirtualNode` per job
- Extract `steps[].uses` → same rules as composite actions
- Extract `needs` list → `ImportRecord` with specifier pointing to sibling
  virtual node path (e.g., `ci.yml#scope`)
- Extract `uses` at job level (reusable workflow call) → `ImportRecord`
  with edges to every job virtual node in the target workflow (since workflow
  files have no file-level node, the edge targets are the individual jobs)

**Import kinds:**

| Source | Target | Edge kind |
|--------|--------|-----------|
| Job step `uses: ./.github/actions/foo` | `.github/actions/foo/action.yml` | `Resolved` |
| Job `needs: [scope]` | `.github/workflows/ci.yml#scope` | `Resolved` |
| Job `uses: ./.github/workflows/deploy.yml` | Every virtual job node in `deploy.yml` | `Resolved` |
| Step `uses: actions/checkout@v6` | External package | External edge |

### 4. Change detection — structural diff

Follows the lockfile pattern: parse old and new versions of a file, compute
per-node content hashes, diff to find changed nodes.

**For composite action files:** Standard file-level content hashing applies
unchanged. If the file's content hash differs between old and new, it is
changed.

**For workflow files:** Per-job structural diff.

1. Parse old workflow YAML → extract shared keys + per-job subtrees
2. Parse new workflow YAML → extract shared keys + per-job subtrees
3. Compute per-job content hash: `blake3(canonical(shared_keys) + canonical(job_subtree))`
4. Diff old hashes vs new hashes per job key

**Shared keys** are the workflow-level YAML keys that affect all jobs:
`on`, `env`, `permissions`, `concurrency`, `defaults`. These are folded into
every job's hash. A change to any shared key marks all jobs as changed.

**Job content** is the job's own YAML subtree: `runs-on`, `steps`, `strategy`,
`if`, `env`, `outputs`, `services`, `container`, `timeout-minutes`, `needs`,
etc. The `needs` key names are included in the hash (adding/removing a `needs`
entry is a content change to this job that also changes its edges). The hashes
of referenced jobs are NOT included — dependency propagation is handled by BFS
along `needs` edges.

**Canonicalization:** YAML keys are sorted alphabetically before hashing to
ensure deterministic hashes regardless of key ordering in the source file.

**Diff output:**
- Job key present in old but not new → job removed (mark as changed to trigger
  cleanup in dependents)
- Job key present in new but not old → job added (mark as changed)
- Job key in both, hash differs → job modified (mark as changed)
- Job key in both, hash identical → job unchanged

Changed job keys are converted to virtual node `FileId`s (e.g.,
`.github/workflows/ci.yml#build-napi`) and added to the changed file set.
The standard affected-set BFS then propagates from these seeds through `needs`
edges and `uses` edges.

### 5. Annotations

Virtual job nodes carry a `gha.job` annotation:

```rust
/// Annotation key for GitHub Actions job nodes.
pub const GHA_JOB_KEY: &str = "gha.job";

/// Metadata for a virtual GitHub Actions job node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhaJobInfo {
    /// The job key as defined in the workflow YAML (e.g., "build-cli").
    pub job_key: String,
    /// The workflow file path relative to repo root.
    pub workflow: String,
}
```

This annotation is serialized via `set_json` (not postcard) so that CLI JSON
output and the scope action can read it without a Rust deserializer.

### 6. Unified output model

Today, `AffectedData.files` is `AffectedFiles::Simple(Vec<String>)` by default
and `AffectedFiles::Explained(Vec<AffectedFileEntry>)` with `--explain`. The
`changedFiles` field is always `Vec<String>`.

**New model:** Both `files` and `changedFiles` always use `Vec<AffectedFileEntry>`.
The `AffectedFiles` enum is removed.

```rust
/// A single entry in the affected or changed file set.
pub struct AffectedFileEntry {
    /// Git-root-relative path. For virtual job nodes, includes the
    /// `#<job-key>` fragment (e.g., ".github/workflows/ci.yml#build-napi").
    pub path: String,
    /// Node annotations (barrel info, gha.job, etc.). Always present,
    /// may be empty for plain source files.
    pub annotations: HashMap<String, serde_json::Value>,
    /// Why this file is in the affected set. Only populated with `--explain`.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub reason: Option<AffectedReason>,
}

pub struct AffectedData {
    pub files: Vec<AffectedFileEntry>,
    pub changed_files: Vec<AffectedFileEntry>,
    pub changed_packages: Vec<String>,
    pub node_count: usize,
    pub edge_count: usize,
}
```

**JSON output (default):**
```json
{
  "data": {
    "files": [
      { "path": "crates/napi/src/lib.rs", "annotations": {} },
      { "path": ".github/workflows/ci.yml#build-napi",
        "annotations": { "gha.job": { "jobKey": "build-napi", "workflow": ".github/workflows/ci.yml" } } }
    ],
    "changedFiles": [
      { "path": ".github/actions/build-napi/action.yml", "annotations": {} }
    ],
    "changedPackages": [],
    "nodeCount": 1234,
    "edgeCount": 5678
  }
}
```

**JSON output (`--explain`):**
```json
{
  "data": {
    "files": [
      { "path": ".github/actions/build-napi/action.yml", "annotations": {},
        "reason": "changed" },
      { "path": ".github/workflows/ci.yml#build-napi",
        "annotations": { "gha.job": { "jobKey": "build-napi", "workflow": ".github/workflows/ci.yml" } },
        "reason": "imports", "via": [".github/actions/build-napi/action.yml"] }
    ]
  }
}
```

**Breaking change:** Consumers that expect `data.files` to be `string[]` must
update to handle `object[]`. The NAPI layer already uses `JsAffectedFile`
with annotations, so it aligns naturally. The scope action TypeScript code
will be updated in the same change.

### 7. Scope action updates

`scope.ts` changes from path-prefix CI-infra heuristics to annotation-based
job detection:

**Current logic:**
```typescript
const forceAll = changedFiles.some(
  (f) => f.startsWith(".github/workflows/") || f === "Cargo.lock"
);
// + path-prefix rules for .github/actions/build-cli/, etc.
```

**New logic:**
```typescript
// Workflow changes are handled by soll's graph — no more forceAll for them.
// Cargo.lock forceAll stays (separate concern).
const forceAll = changedFiles.some((f) => f.path === "Cargo.lock");

// Extract affected CI jobs from annotations
const affectedJobs = new Set(
  allFiles
    .filter((f) => f.annotations?.["gha.job"])
    .map((f) => f.annotations["gha.job"].jobKey)
);

// Source-to-job mapping stays as path-prefix rules (unchanged)
const cliAffected = affectedFiles.some((f) => f.path.startsWith("crates/cli/"));
const napiAffected = affectedFiles.some((f) => f.path.startsWith("crates/napi/"));

// Combine: job is needed if source code requires it OR CI infra changed
const buildCli = cliAffected || affectedJobs.has("build-cli");
const buildNapi = napiAffected || affectedJobs.has("build-napi");
```

The explicit path-prefix rules for `.github/actions/build-cli/`,
`.github/actions/build-napi/`, etc. are removed — soll's graph handles those
edges now. The source-to-job path-prefix rules (`crates/cli/` → `buildCli`)
remain because that relationship is not expressed in YAML.

### 8. Graph integration

Virtual job nodes are regular `FileNode` instances in the `ImportGraph`. No
structural changes to `ImportGraph` are needed:

- `FileNode.path` = `.github/workflows/ci.yml#build-cli`
- `FileNode.annotations` contains `gha.job` key
- `FileEdge` connects job nodes to action files and to sibling job nodes
- BFS propagation works unchanged — `needs` edges and `uses` edges are
  just `FileEdge`s with `kind: Resolved`

The `#` in the path is purely conventional. It does not require special
handling in the graph — it's just a string. Consumers that need to distinguish
virtual nodes from real files check for the `gha.job` annotation.

### 9. Discovery integration

The discovery layer (`GitSourceDiscovery`) already returns GHA files via
`git ls-files`. The change is in how changed files are determined:

1. `git diff` reports `.github/workflows/ci.yml` as changed
2. Discovery recognizes this as a GHA workflow file (path pattern match)
3. Instead of adding one changed `FileId` for the whole file, it invokes
   the structural diff: parse old content (`git show <base>:<path>`) and
   new content, compute per-job hashes, produce changed job keys
4. Changed job keys become changed `FileId`s (virtual node paths)
5. For composite action files, standard file-level change detection applies

This expansion happens in the discovery/change-detection layer before the
affected-set computation begins.

---

## Tradeoffs

### 1. Path-based detection vs extension-based

**Chosen:** Path-based for GHA files. `.yml` under `.github/workflows/` is
GHA; `.yml` elsewhere is data.

**Why:** Extension-only detection would classify all YAML as GHA or require
a new extension. Path-based is unambiguous for GHA's well-known directory
structure.

**Cost:** `FileCategory::from_path` gains a path prefix check, breaking its
current extension-only purity. This is a one-time special case — no other
language in soll requires path-based detection.

### 2. Virtual nodes vs separate sub-graph

**Chosen:** Virtual nodes as regular `FileNode`s in the existing graph.

**Why:** Reuses all existing infrastructure (BFS, explain, caching, NAPI).
A separate sub-graph would require duplicating traversal logic.

**Cost:** The graph now contains nodes that don't correspond to real files.
Code that assumes all nodes are stat-able files must be updated to handle
virtual nodes (annotation check).

### 3. Structural diff vs content-hash-only

**Chosen:** Structural YAML diff (parse both versions, compare per-job
semantically).

**Why:** Content hashing alone would be sensitive to YAML formatting
(whitespace, key ordering, comment changes). Structural diff with sorted
canonicalization ensures that semantically identical jobs hash identically.

**Cost:** Requires YAML parsing of both old and new versions. Adds a
dependency on a YAML parser in the GHA module (serde_yaml is already a
dependency via the pnpm lockfile parser).

### 4. `#` fragment separator

**Chosen:** `<workflow-path>#<job-key>` for virtual node paths.

**Why:** `#` is not valid in filesystem paths, so it unambiguously marks a
sub-file node. It's familiar from URL fragment syntax. No encoding/escaping
needed.

**Cost:** Any code that constructs filesystem paths from node paths must
handle the `#` case (virtual nodes are not on disk). In practice this is
limited to cache key generation and file-stat operations, both of which
already need virtual-node awareness.

### 5. Unified output model (breaking change)

**Chosen:** Always emit `Vec<AffectedFileEntry>` with annotations for both
`files` and `changedFiles`.

**Why:** Enables annotation-based discrimination (file vs job node) without
a separate output field. Aligns CLI and NAPI output models. Eliminates the
`Simple`/`Explained` enum complexity.

**Cost:** Breaking change for CLI consumers that parse `data.files` as
`string[]`. Must be coordinated with scope action update and documented in
changelog.

---

## Gaps and limitations

### Gap 1: `run:` step file references

Shell commands in `run:` steps may reference files (e.g., `cp artifacts/...`,
`cd crates/napi && npx tsc`). These are invisible to static YAML analysis.

**Mitigation:** The source-to-job mapping in `scope.ts` handles the most
important case (source file changes → job flags). `run:` step changes within
a job are captured by the structural diff (the job's hash changes), which
triggers the job and its dependents. The gap is limited to: a `run:` step
references a file that changed, but the job itself didn't change and no
source-to-job path rule covers it. This is rare and can be addressed with
explicit path rules in `scope.ts` if needed.

### Gap 2: External action version changes

`uses: actions/checkout@v6` is treated as an external package. If the user
bumps this to `@v7`, soll sees the job's content hash change (the `uses:`
string changed), so the job is correctly flagged. However, if the external
action is updated on the remote without a version bump (e.g., a mutable tag),
soll cannot detect this — the YAML content is identical.

**Mitigation:** External action tags should use immutable refs (SHA pins)
for reproducibility. Soll cannot enforce this but the gap is inherent to
mutable tag references.

### Gap 3: Matrix strategy changes

A job's `strategy.matrix` is part of its YAML subtree and included in the
content hash. However, soll does not model individual matrix combinations
as separate nodes. A change to the matrix (adding a target, changing a
runner) marks the entire job as changed.

**Impact:** Over-reporting only. Acceptable — matrix granularity would
require modeling matrix expansion, which is runtime-dependent (expressions,
`fromJSON`, etc.).

### Gap 4: Conditional jobs (`if:` expressions)

Job-level `if:` expressions may reference variables, secrets, or
`github.*` context. Soll includes the `if:` string in the content hash
but does not evaluate it. A job whose `if:` condition is always false
will still be modeled as a graph node.

**Impact:** Over-reporting at worst. The `if:` condition is already
evaluated by GitHub Actions at runtime.

### Gap 5: Reusable workflow granularity

Reusable workflows (`.github/workflows/deploy.yml` called via
`uses: ./.github/workflows/deploy.yml`) are modeled as file-level nodes,
not job-level virtual nodes. A change to any job in the reusable workflow
marks the whole file as changed.

**Mitigation:** Reusable workflows are typically small and focused. If
granularity becomes an issue, they can be split into per-job virtual nodes
in a future enhancement (same mechanism as regular workflows).

---

## Verification strategy

```bash
# Unit: GHA YAML parser — extract imports from workflow and action files
cargo xtask verify --filter gha_parser

# Unit: structural diff — per-job hash computation and diffing
cargo xtask verify --filter gha_diff

# Unit: unified output model — AffectedFileEntry serialization
cargo xtask verify --filter affected_output

# Integration: GHA files in graph — virtual nodes, BFS propagation
cargo xtask verify --filter gha_graph

# Integration: scope action — annotation-based job detection
# (TypeScript tests in .github/actions/soll/)

# Post-plan: full pipeline with GHA files
cargo xtask verify --post-plan
```

---

## Task breakdown (sketch)

Type-first decomposition:

1. **Types** — `Language::GitHubActions` variant, `GhaJobInfo` annotation type,
   `GHA_JOB_KEY` constant
2. **File detection** — path-based `FileCategory` classification for GHA files
3. **Parser** — `GitHubActionsParser` implementing `LanguageParser` trait,
   handling both workflow and composite action files
4. **Structural diff** — per-job content hashing with shared-key folding,
   YAML canonicalization, diff producing changed job keys
5. **Discovery integration** — expand changed workflow files into changed
   virtual job nodes during change detection
6. **Unified output model** — replace `AffectedFiles` enum with always-annotated
   `Vec<AffectedFileEntry>`, update `changedFiles` to same type
7. **Scope action** — update `scope.ts` to consume annotations, remove
   workflow force-all and path-prefix CI-infra heuristics
8. **Integration tests** — fixture workflow files, end-to-end scenarios
