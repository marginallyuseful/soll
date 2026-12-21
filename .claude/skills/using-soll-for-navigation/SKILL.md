---
name: using-soll-for-navigation
description: Use whenever a question involves imports, exports, dependencies, dependents, blast radius, "what calls this", "what does this import", or "what tests cover this file" in the soll repo. Prefer over grep/rg for any structural/semantic question about the import graph.
---

# Using soll for code navigation

soll is the import-graph analyzer this repo *is*. Use its CLI for any question about how files relate. It's faster and more accurate than grep for structural questions because it uses the resolved graph, not text patterns.

**Decision rule:** if the question mentions a file's imports, importers, dependents, dependencies, or "blast radius", use `soll`. If it's a textual search ("where is the string 'foo' written"), use `bun scripts/grep.ts`.

## When to reach for which command

| Question | Command |
|----------|---------|
| What does file X import (transitively)? | `soll inspect <X>` → `data.edges[].to` filtered where `from == X` (1-hop), or `data.nodes` for full reachable set |
| What imports file X? | `soll inspect <X>` → look at `data.edges[]` where `to == X` (only collected when reachable from `X`'s **reverse** root). For a global "who imports X" answer, the reverse-edge set is in the same payload. |
| What's the blast radius of changing files A, B, C? | `soll affected --changed A B C` → `data.files[]` |
| What tests cover file X? | `soll affected --changed X` → look in `data.files[]` for paths matching `**/*test*` / `**/*spec*` / `crates/*/tests/**` |
| What changed since a base ref (e.g. main)? | `soll affected --base main` → `data.files[]` (uses git diff automatically) |
| Which package was touched? | `soll affected --changed X` → `data.changedPackages[]` |

## Output shape (real, verified)

`soll inspect <file>` returns:

```jsonc
{
  "ok": true,
  "data": {
    "root": "crates/cli/src/main.rs",
    "nodes": [{ "path": "...", "annotations": { "rust.kind": {...} } }, ...],
    "edges": [{ "from": "...", "to": "...", "kind": "Resolved",
                "isTypeOnly": false, "symbols": [] }, ...],
    "nodeCount": 203,
    "edgeCount": 1557
  },
  "errors": [],
  "timing": { ... }
}
```

`soll affected --changed <files...>` returns:

```jsonc
{
  "ok": true,
  "data": {
    "files":          [{ "path": "...", "annotations": {...} }, ...],
    "changedFiles":   ["..."],
    "changedPackages": ["..."],
    "deopts":         [{ "reason": "...", "path": "...", "scope": "...", "precise": false }, ...],
    "bazelChanges":   [{ "path": "pkg/BUILD.bazel", "kind": "build" | "workspace" | "macro", "package": "pkg" }, ...],
    "nodeCount": ..., "edgeCount": ...
  }
}
```

> **Note:** `inspect` does **not** return top-level `imports` / `importedBy` arrays. Older docs may suggest it does — they're stale. Use `edges[]` filtered by `from`/`to`.

## Idiomatic patterns

### Question: "What tests do I need to run after changing `crates/resolver/src/foo.rs`?"

```bash
cargo run --quiet --bin soll -- affected --changed crates/resolver/src/foo.rs \
  | jq -r '.data.files[].path | select(test("test|spec"))' | sort -u
```

Or just run `cargo xtask verify --affected` which does this for you.

### Question: "Who depends on `soll-core`?"

```bash
cargo run --quiet --bin soll -- affected --changed crates/core/src/lib.rs \
  | jq -r '.data.changedPackages[]'
```

### Question: "What does `crates/cli/src/main.rs` transitively reach?"

```bash
cargo run --quiet --bin soll -- inspect crates/cli/src/main.rs \
  | jq -r '.data.nodes[].path' | head -20
```

### Question: "What's the direct import set of file X?"

```bash
cargo run --quiet --bin soll -- inspect crates/cli/src/main.rs \
  | jq -r --arg f crates/cli/src/main.rs '.data.edges[] | select(.from == $f) | .to' \
  | sort -u
```

## When NOT to use soll

- **Substring search** ("find every file containing the word `Interner`"): `bun scripts/grep.ts "Interner" "**/*.rs"`.
- **Globbing for files by name pattern**: `bun scripts/glob.ts "**/*test*.rs"`.
- **Reading file contents**: `bun scripts/head.ts <file>` / `bun scripts/tail.ts <file>`.
- **Anything outside the import graph** (CSS, plain JSON config, generated artifacts).

## Performance

`soll inspect` and `soll affected` are fast (cached in `.git/soll/`). First call may be ~1s; subsequent calls under 200ms. If you find yourself running many small `inspect` calls, prefer one `affected` call with all changed files at once.

## Tips

- Always pipe through `jq` (or `bun -e`) to extract just the field you need; the raw JSON is verbose.
- Use `--strict` to make the command exit non-zero on resolution errors — useful in scripts where stale references should fail loudly.
- Use `--no-cache` only when debugging cache correctness; never in normal navigation.
