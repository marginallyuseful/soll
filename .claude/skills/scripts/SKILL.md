---
name: scripts
description: Reference for scripts/ navigation and benchmark helpers. Use when searching files, reading file contents, listing directories, or running benchmarks. All agents must use these instead of shell commands.
---

# scripts/ Reference

Navigation and benchmark helpers. **All agents (including subagents) must use these** instead of `find`, `grep`, `ls`, `head`, `tail`, or equivalent shell commands.

**When dispatching subagents**, paste the Navigation Scripts table into their prompt.

## Navigation Scripts — Quick Reference

| Task | Command | Key options |
|------|---------|-------------|
| Find files by glob | `bun scripts/glob.ts "**/*.rs" [root]` | `--limit N` |
| Search file contents | `bun scripts/grep.ts "pattern" ["**/*.ts"] [root]` | `-i`, `-l`, `-c`, `-C N`, `-A N`, `-B N` |
| List directory | `bun scripts/ls.ts [path]` | `-r`, `-f`, `-d`, `--depth N` |
| Read start of file | `bun scripts/head.ts <file> [n]` | `-n N` |
| Read end / range | `bun scripts/tail.ts <file> [n]` | `--offset N`, `--limit N` |

All scripts: `--limit N` caps output (default 50, `0` = unlimited). Summary on stderr.

## Composite Scripts — Quick Reference

These chain primitives or wrap soll/git to answer common multi-step questions in one shot.

| Task | Command | What it does |
|------|---------|--------------|
| Blast radius summary | `bun scripts/affected.ts [--base <ref>]` | Categorized counts (tests/sources/configs/docs) + suggested verify command |
| PR body draft | `bun scripts/branch-summary.ts [--base <ref>]` | Markdown PR body from current branch state (commits + diff stats + blast radius) |
| Plan status | `bun scripts/plan-status.ts [<plan>] [--next]` | Per-plan progress bars + next unblocked task |

All three accept `--json` for machine-readable output.

## glob.ts

```bash
bun scripts/glob.ts <pattern> [root] [--limit N]
```

Fast file matching via Bun's Glob API. Excludes dotfiles.

**Output:** One path per line (relative to root). Summary on stderr: `[shown/total] matches`.

```bash
bun scripts/glob.ts "**/*.rs"                    # all Rust files
bun scripts/glob.ts "crates/**/*.rs" .            # Rust files under crates/
bun scripts/glob.ts --limit 0 "**/*.json"         # unlimited results
bun scripts/glob.ts --limit 10 "src/**/*.{ts,tsx}" packages/ui
```

## grep.ts

```bash
bun scripts/grep.ts <pattern> [glob] [root] [OPTIONS]
```

Recursive content search with regex. Skips binary files.

| Flag | Effect |
|------|--------|
| `-i` | Case-insensitive |
| `-l` | File paths only (like `grep -l`) |
| `-c` | Match counts per file |
| `-n` | Show line numbers (default: on) |
| `-C N` | Context lines (before + after) |
| `-A N` | Lines after match |
| `-B N` | Lines before match |
| `--limit N` | Max files shown (default: 50) |

**Output:**
- Default: `path:line_number:line_content`
- `-l`: one path per line
- `-c`: `path:count`
- Summary on stderr: `[printedFiles/totalFiles] files, totalMatches matches`

```bash
bun scripts/grep.ts "fn main" "**/*.rs"           # find main functions
bun scripts/grep.ts -i "todo" "**/*.ts" packages/  # case-insensitive
bun scripts/grep.ts -l "use serde" "**/*.rs"       # files only
bun scripts/grep.ts -C 2 "impl Display" "**/*.rs"  # with context
bun scripts/grep.ts -c "import" "**/*.ts"          # count per file
```

## ls.ts

```bash
bun scripts/ls.ts [path] [OPTIONS]
```

List directory contents. Directories end with `/`.

| Flag | Effect |
|------|--------|
| `-r`, `--recursive` | Recurse into subdirectories |
| `-f`, `--files-only` | Files only |
| `-d`, `--dirs-only` | Directories only |
| `--depth N` | Max recursion depth |
| `--limit N` | Max entries (default: 50) |

```bash
bun scripts/ls.ts                                 # current directory
bun scripts/ls.ts crates/                         # list crates/
bun scripts/ls.ts -r --depth 2 packages/          # recursive, 2 levels
bun scripts/ls.ts -f crates/core/src/             # files only
```

## head.ts

```bash
bun scripts/head.ts <file> [n]
```

Print first N lines with line numbers (default: 50).

**Output:** `<line_number>\t<content>`. Summary on stderr: `[shown/total] lines`.

```bash
bun scripts/head.ts crates/core/src/lib.rs        # first 50 lines
bun scripts/head.ts -n 30 Cargo.toml              # first 30 lines
bun scripts/head.ts crates/cli/src/main.rs 100    # first 100 lines
```

## tail.ts

```bash
bun scripts/tail.ts <file> [n] [--offset N] [--limit N]
```

Print last N lines, or a range starting at `--offset`.

| Flag | Effect |
|------|--------|
| `--offset N` | Start from line N (1-based) |
| `--limit N` | Lines to show (with `--offset`) |
| `-n N` | Last N lines (without `--offset`) |

**Output:** `<line_number>\t<content>`. Summary on stderr: `[start-end] of [total] lines`.

```bash
bun scripts/tail.ts crates/core/src/lib.rs                # last 50 lines
bun scripts/tail.ts -n 30 Cargo.toml                      # last 30 lines
bun scripts/tail.ts --offset 100 crates/cli/src/main.rs   # from line 100
bun scripts/tail.ts --offset 100 --limit 20 src/main.rs   # lines 100-119
```

## affected.ts

```bash
bun scripts/affected.ts [--base <ref>] [--changed <files...>] [--json]
```

Wraps `soll affected` with a categorized text summary so agents don't burn tokens parsing raw envelopes. Defaults to `--base main`.

**Output (text):** `Changed: N`, `Affected: M (incl. transitive)` plus per-category breakdown (tests/sources/configs/docs/other), affected packages, and `Verify: cargo xtask verify --affected --json`.

```bash
bun scripts/affected.ts                          # vs main
bun scripts/affected.ts --base origin/main
bun scripts/affected.ts --changed crates/core/src/lib.rs
bun scripts/affected.ts --json | jq '.buckets.test'
```

## branch-summary.ts

```bash
bun scripts/branch-summary.ts [--base <ref>] [--no-affected] [--json]
```

Assembles a markdown PR-body draft from current branch state — branch + base, shortstat diff, commit list, categorized blast radius, suggested verify command. Pipe straight into `gh pr create --body-file -` then edit.

```bash
bun scripts/branch-summary.ts                    # full draft to stdout
bun scripts/branch-summary.ts --no-affected      # skip soll (faster)
bun scripts/branch-summary.ts > /tmp/body.md && gh pr create --body-file /tmp/body.md
```

## plan-status.ts

```bash
bun scripts/plan-status.ts [<plan-name>] [--next] [--json]
```

Reads `docs/plans/todo/*.json` and shows per-plan progress (done/in-progress/pending/blocked) plus the next *unblocked* task (status `pending` AND every `depends_on` already `done`).

```bash
bun scripts/plan-status.ts                       # all open plans
bun scripts/plan-status.ts code-audit-2026-04    # single plan
bun scripts/plan-status.ts --next                # only print next actionable task
bun scripts/plan-status.ts --json | jq '.[] | select(.pending > 0)'
```

Plans with older or invalid schemas are skipped with a stderr note rather than failing.

## Benchmark Scripts

### bench-core-vs-full.ts

```bash
deno run --allow-all scripts/bench-core-vs-full.ts [repo_path ...]
```

Compares `soll affected --core-only` vs full pipeline. Reports node/edge counts and wall-clock timing with speedup percentage. Runs 3 iterations per mode after 1 warmup.

### bench-git-cache.sh

```bash
./scripts/bench-git-cache.sh <repo-path> [binary-path]
```

Benchmarks git-aware cache across 5 scenarios: cold start, warm cache, ancestor manifest, no-cache baseline, dirty tree. Reports timing and cache stats per scenario.

Default binary: `./target/release/soll`.

## Subagent Instructions Block

When dispatching subagents, include this block in their prompt:

```
## Code Navigation

Use these scripts instead of find/grep/ls/head/tail:

| Task | Command |
|------|---------|
| Find files | `bun scripts/glob.ts "**/*.rs" [root]` |
| Search contents | `bun scripts/grep.ts "pattern" ["**/*.ts"] [root]` (-l files, -c counts, -C N context) |
| List directory | `bun scripts/ls.ts [path]` (-r recursive, -f files, --depth N) |
| Read file start | `bun scripts/head.ts <file> [n]` |
| Read file range | `bun scripts/tail.ts <file> [n]` (--offset N for mid-file) |

All scripts: --limit N (default 50, 0=unlimited). Summary on stderr.
```
