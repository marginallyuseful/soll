# Feature Brief 30 — `soll mcp`: Code-Graph MCP Server for LLM Agents

## Problem

LLM coding agents burn tokens reconstructing structure soll already knows:
they grep for callers, read files to trace imports, and guess at blast radius.
Soll has the import graph, the affected-set engine, and (with brief 29) a
symbol catalog with spans — but no surface an arbitrary LLM harness can call.
The `.pi/extensions/soll-tools.ts` extension proves the value in one harness;
MCP generalizes it to all of them (Claude Code, Cursor, Zed, custom agents).

## API alignment: `@ttsc/graph`

The tool surface deliberately mirrors samchon's `@ttsc/graph` MCP server —
a proven, token-efficient design. Adopted wholesale:

- **One tool, request-type dispatch** — a single `inspect_code_graph` tool
  whose `request.type` selects the operation. No tool-list sprawl.
- **Enforced chain-of-thought envelope** — every call carries `question`
  (restated user question), `draft { reason, type }` (initial plan),
  `review` (self-correction), then `request` (final operation).
- **Index, not bodies** — responses return names, kinds, signatures, edges,
  and 1-based file/line evidence spans. Never source text.
- **Hard output caps + `truncated` flags** — flat responses regardless of repo
  size; refine the query instead of raising limits.
- **`next` steering** — every response ends with
  `next: { action: "answer" | "inspect" | "outside" | "clarify", reason }`
  plus a human-readable `guide` string.
- **Stable node IDs** — `path/to/file.ts#QualifiedName:kind`,
  position-invariant.
- **`candidates[]` on ambiguity**, `escape` as explicit no-op hatch.

Two deltas from ttsc (approved in design):

1. **`tour` is cut** (composite of the other operations; YAGNI for v1).
2. **`affected` is added** — soll's differentiator: diff-driven blast radius
   with the `SoundnessReport` attached. ttsc's `trace direction:"impact"`
   answers "what breaks if I change this symbol?"; soll's `affected` answers
   "what does *this git diff* break?" with soundness guarantees.

## Scope

### In scope

- New crate `crates/mcp` (`soll-mcp`): MCP protocol layer (JSON-RPC 2.0 over
  stdio: `initialize`, `tools/list`, `tools/call`) with zero new heavy deps
  (serde_json + std io only).
- The `inspect_code_graph` tool with request types: `entrypoints`, `lookup`,
  `trace`, `details`, `overview`, `affected`, `escape`.
- Handlers backed by the existing graph pipeline and the brief-29 catalog.
- Graceful degradation by language: TS files answer at symbol granularity;
  Rust/Kotlin/PHP answer at file granularity with `granularity: "file"`
  marked on every affected node (no lying about precision).
- `soll mcp` CLI subcommand: builds/loads the graph once (warm from store),
  serves requests in-memory, rebuilds incrementally on graph-version change.
- Coverage verdicts on responses: every response carries the coverage of the
  files it touched, so the agent knows `Complete` facts from `Partial` ones.

### Out of scope

- `tour` request type.
- HTTP/SSE transports (stdio only; MCP hosts spawn the process).
- Write operations of any kind (the server is read-only).
- Watch-mode push notifications (client re-queries; staleness is detected per
  request via the store's git-aware validation).
- Non-code evidence (configs-as-docs, README indexing) — `escape` handles it.

## Design

### Crate layout

```
crates/mcp/src/
  lib.rs          // McpServer: run(reader, writer) loop
  protocol.rs     // JSON-RPC + MCP handshake types (initialize, tools/list, tools/call)
  envelope.rs     // InspectRequest { question, draft, review, request: RequestUnion }
  node_id.rs      // NodeId <-> "path#QualifiedName:kind" encode/parse
  caps.rs         // per-request caps + truncation bookkeeping
  handlers/
    entrypoints.rs lookup.rs trace.rs details.rs overview.rs affected.rs escape.rs
  view.rs         // GraphView: read-only facade over ImportGraph + catalogs
```

`GraphView` is the single seam between the MCP crate and the engine: handlers
never touch `ImportGraph` internals directly. This keeps handlers pure
(input + view → response), unit-testable with a fixture view, and gives napi a
future reuse point.

### Request types (aligned signatures)

| type | request params (beyond envelope) | response core |
|------|----------------------------------|---------------|
| `entrypoints` | `query`, `limit=4`, `neighbors=0` | ranked `hits[]` (id, name, kind, file, line, signature, score), `mentions[]`, `neighborhood[]` |
| `lookup` | `query` (name / dotted / phrase), `limit=5` | ranked `hits[]`, `candidates` semantics on ambiguity |
| `trace` | `from`, `to?`, `direction=forward\|reverse\|impact`, `focus=all\|execution\|types`, `maxDepth=2 (impact 4, path 12)`, `maxNodes=6 (impact 16)` | `hops[]` (from, to, kind, depth, evidence), `reached[]` (+ `roles: ["exported"\|"test"]` on impact), `path[]`/`steps[]` in path mode |
| `details` | `handles[] (1–3)`, `neighbors=false`, `neighborLimit=2`, `memberLimit=6` | per-node facts: signature, members, dependsOn/dependedOnBy, evidence, `unknown[]` |
| `overview` | `aspect=all\|layers\|hotspots\|publicApi` | `counts`, `layers[]` (dir, files, exported), `hotspots[]` (fanIn/fanOut), `publicApi[]` |
| `affected` | `base?` (git ref) XOR `changed[]` (files), `granularity=symbol\|file`, `maxNodes=50` | categorized affected files (tests/sources/configs), `affectedTests[]` (file, testName, span), `soundness` report summary, `truncated` |
| `escape` | `reason`, `nextStep?` | `{ skipped: true, reason }` |

Ranking for `entrypoints`/`lookup`: exact name match > dotted-suffix match >
identifier substring > file-stem match, tie-broken by export status then
fan-in. Deterministic, no embedding/fuzzy dependencies in v1.

### Edge kinds

Soll's graph is import-granular, not call-granular. Exposed edge kinds map
honestly to what the engine knows: `imports`, `reexports`, `contains`
(file→decl), `exports` (file→decl), `references` (decl→decl, from the brief-29
symbol graph), `tests` (test block→referenced decl). No fabricated
`calls`/`instantiates` kinds — the tool description states the granularity so
the LLM calibrates.

### Soundness in responses

Every response includes `coverage: "complete" | "partial" | "opaque"` computed
as the meet over files touched by the answer, and `affected` responses embed
the deopt list (reason, file, span) that widened the result. The tool
description instructs agents: `partial`/`opaque` answers are still sound
(over-approximate), never under-approximate.

### Server lifecycle

`soll mcp` (in `soll-cli`): open store → build or load graph + catalogs →
serve stdio loop. Each `tools/call` revalidates cheaply against the git index
(same mechanism as the CLI); on change, incremental rebuild before answering.
Diagnostics from the build ride the standard `DiagnosticBag` → surfaced once
in `initialize` result metadata and per-response `coverage`.

## Tradeoffs

- **Single-tool dispatch vs many tools**: one schema is heavier per-call
  (envelope fields) but forces plan-before-query and keeps host tool lists
  clean. Proven by ttsc; adopted unchanged.
- **No `calls` edges**: soll can't match ttsc's execution-flow fidelity
  (compiler-resolved call graph). Honest `references` edges from the catalog
  cover "what uses this symbol" — the dominant agent question — without
  a typechecker.
- **In-process graph vs shell-out per call**: in-memory serving is required
  for sub-100ms responses; cost is the revalidation path must be correct
  (reuses the store's existing git-aware validation).
- **Deterministic lexical ranking** may rank worse than embeddings for vague
  queries; acceptable for v1, `entrypoints` exists precisely to iterate on
  ranking without schema change.

## Dependencies

Requires brief 29's catalog (`FileCatalog`, symbol graph, `SoundnessReport`)
for `entrypoints`/`lookup`/`details` symbol data, `trace` reference edges, and
`affected --granularity symbol`. File-level `trace`/`overview`/`affected`
degrade gracefully if a repo has no TS files or catalogs are absent.

## Test scenarios (spec anchors for the plan)

1. Protocol: `initialize` → `tools/list` → `tools/call` round-trip over
   in-memory pipes; malformed JSON-RPC → error response, loop survives.
2. Envelope: missing `draft`/`review` → tool error with corrective `guide`.
3. `lookup` ambiguity: two `create` methods → `candidates[]`,
   `next.action == "clarify"`.
4. `trace` impact: change-seed symbol → reached test nodes carry
   `roles: ["test"]`; caps produce `truncated: true`.
5. `trace` path mode: known `from`/`to` → ordered path, unreachable → empty
   `steps` + `next.action == "outside"`.
6. `affected` with `base`: matches CLI `soll affected` output for the same
   diff (single source of truth), plus soundness summary.
7. Node ID round-trip: encode/parse inverse for exotic paths (dots, `#` in
   test names).
8. Degradation: Rust-only fixture repo → `lookup` returns file nodes,
   `granularity: "file"` marked, no symbol claims.
