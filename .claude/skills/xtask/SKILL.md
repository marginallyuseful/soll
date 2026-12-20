---
name: xtask
description: Reference for cargo xtask commands — verification, task lifecycle, plan management, and repo integration testing. Use when running verification, managing plan tasks, or checking repos.
---

# cargo xtask Reference

Development task runner for verification, plan/task lifecycle, and integration testing.

**When dispatching subagents**, paste the relevant command section into their prompt so they have the exact syntax without needing to invoke this skill.

## Quick Reference

| Goal | Command |
|------|---------|
| Full verify | `cargo xtask verify` |
| Scoped verify (test filter) | `cargo xtask verify --filter "parser::tests"` |
| Scoped verify (changed files) | `cargo xtask verify --affected` |
| Structured output for agents/CI | `cargo xtask verify --json` |
| Post-plan verify | `cargo xtask verify --post-plan` |
| Post-plan + mutation testing | `cargo xtask verify --post-plan --mutants` |
| List plans | `cargo xtask plan list` |
| Create empty plan | `cargo xtask plan create --name <NAME>` |
| List tasks in plan | `cargo xtask task --plan <NAME> list [--status pending]` |
| Show task details | `cargo xtask task --plan <NAME> show <ID>` |
| Next unblocked task | `cargo xtask task --plan <NAME> next` |
| Start a task | `cargo xtask task --plan <NAME> start <ID>` |
| Complete a task | `cargo xtask task --plan <NAME> done <ID>` |
| Test against OSS repo | `cargo xtask check-repo --url <URL> --changed-file <FILE>` |

## verify

```bash
cargo xtask verify [--filter <EXPR>] [--affected] [--mutants] [--post-plan] [--json]
```

Runs the full verification pipeline. **Never run `cargo nextest run` directly** — always use this or `cargo nextest-soll`.

### --json (structured output)

Emits a single JSON envelope on stdout with per-step results. Designed for agents and CI consumers that want to parse failures programmatically.

```jsonc
{
  "ok": false,                           // true iff every step passed and none were skipped
  "duration_ms": 91659,
  "steps": [
    {
      "label": "cargo clippy --workspace --all-targets -- -D warnings",
      "args":  ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
      "ok": false,
      "exit_code": 101,                  // null if killed by signal
      "duration_ms": 3864,
      "stdout": "...",
      "stderr": "warning: ..."
    }
    // ...one entry per executed step, in lane execution order
  ],
  "skipped": [
    {
      "label": "cargo nextest run",
      "args":  ["cargo", "nextest", "run", "--no-tests=pass"],
      "reason": "previous step in lane failed"
    }
  ]
}
```

**Behavior in `--json` mode:**
- Per-step output is captured (not streamed). Brief progress notes (`--- label ---`) still go to stderr so long runs aren't silent.
- Within-lane fail-fast: if a cargo step fails, later cargo steps appear in `skipped`. Same for the bun lane. Lanes run in parallel.
- Process exits non-zero when any step fails or is skipped, so callers can branch on exit code or parse `ok`.

**Examples:**

```bash
# Quick pass/fail check
cargo xtask verify --json | jq -r '.ok'

# Failed step labels
cargo xtask verify --json | jq -r '.steps[] | select(.ok == false) | .label'

# Stderr of every failure (for the agent to read)
cargo xtask verify --json | jq -r '.steps[] | select(.ok == false) | .stderr'
```

**Pipeline stages (sequential):**

1. `cargo fmt --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo nextest run --no-tests=pass` (with optional scoping)

**Parallel bun stages** (run concurrently with cargo stages):

4. `bun run format:check`
5. `bun run --filter './packages/*' build`
6. `bun run --filter './packages/*' typecheck`
7. `bun run --filter './packages/*' test`

**Flags:**

| Flag | Effect | Notes |
|------|--------|-------|
| `--filter <EXPR>` | Nextest filter: `-E 'test(<EXPR>)'` | Incompatible with `--affected` |
| `--affected` | Scope to crates with uncommitted changes via soll | Incompatible with `--filter` |
| `--mutants` | Run `cargo mutants --test-tool=nextest` after pipeline | Stamps watermark on success |
| `--post-plan` | Add integration tests + generated check | Use after all plan tasks done |

**`--affected` behavior:**

1. Collects dirty files via `git diff --name-only HEAD` + `git ls-files --others --exclude-standard`
2. Runs `soll affected --changed <files>` to compute import graph closure
3. Derives Rust module paths → nextest filter expressions per affected file
4. Falls back to crate-level `-p` flags if no test files found
5. Falls back to full suite if soll unavailable

**`--post-plan` adds:**

- `cargo nextest run -p integration-tests --run-ignored=all`
- `cargo run --release --bin soll -- check generated --strict`

**Any stage failure halts the pipeline.**

## task

```bash
cargo xtask task --plan <PLAN_NAME> <SUBCOMMAND>
```

`--plan` resolves to `docs/plans/todo/<name>.json` or `docs/plans/done/<name>.json`.

### task list

```bash
cargo xtask task --plan <NAME> list [--status <STATUS>]
```

Lists tasks with summary (id, title, status, depends_on, blocked_by). Filter by status: `pending`, `in-progress`, `done`, `blocked`.

### task show

```bash
cargo xtask task --plan <NAME> show <ID>
```

Full task JSON. ID is case-insensitive.

### task start

```bash
cargo xtask task --plan <NAME> start <ID>
```

Transitions `pending` → `in-progress`. Sets `started_at`. Errors if not pending.

### task done

```bash
cargo xtask task --plan <NAME> done <ID>
```

Transitions `in-progress` → `done`. Sets `completed_at`. Errors if not in-progress.

**Auto-archive:** If all tasks in plan are done, moves plan to `docs/plans/done/`. Returns `post_plan_verification` with recommended command and whether mutants are due (threshold: 5 plans since last mutation test).

### task next

```bash
cargo xtask task --plan <NAME> next
```

Returns first pending task with all dependencies satisfied, or null.

## plan

```bash
cargo xtask plan <SUBCOMMAND>
```

### plan list

```bash
cargo xtask plan list
```

JSON with `todo` and `done` arrays. Each entry: name, total, done, in_progress.

### plan create

```bash
cargo xtask plan create --name <NAME>
```

Creates `docs/plans/todo/<name>.json` with empty task/phase arrays.

### plan migrate

```bash
cargo xtask plan migrate
```

Migrates legacy plans from `tasks/` to `docs/plans/`. Routes: all-done → `done/`, others → `todo/`.

## check-repo

```bash
cargo xtask check-repo --url <URL> --changed-file <FILE> [OPTIONS]
```

Integration test against real repos. Compares soll's graph against tsc-oracle ground truth.

| Option | Default | Description |
|--------|---------|-------------|
| `--url <URL>` | required | Git HTTPS URL |
| `--changed-file <FILE>` | required | Repo-root-relative path to seed affected-set |
| `--name <NAME>` | from URL | Short slug for cache directory |
| `--commit <SHA>` | `main` | Git ref to pin |
| `--min-packages <N>` | 0 | Min packages to discover |
| `--max-affected-fraction <F>` | 0.9 | Max fraction of files in affected set |
| `--max-build-secs <S>` | 60 | Max seconds for graph build |
| `--max-parse-errors <N>` | 0 | Max parse errors to tolerate |
| `--exclude-prefix <P>` | — | Path prefixes to exclude (repeatable) |

**Steps:** clone → build graph → assert constraints → extract edges → run tsc-oracle → compare (fail on missing, warn on extra).

## Task Data Model

```json
{
  "id": "T-001",
  "title": "...",
  "status": "pending | in-progress | done | blocked",
  "depends_on": ["T-000"],
  "objective": "...",
  "context_files": ["crates/core/src/ids.rs"],
  "interface_contract": "...",
  "test_file": "crates/core/src/ids_test.rs",
  "test_filter": "ids::tests",
  "verify_command": "cargo xtask verify --filter ids::tests",
  "deliverables": ["crates/core/src/ids.rs"],
  "smart": {
    "specific": "...",
    "measurable": "...",
    "actionable": "...",
    "relevant": "...",
    "timebound": "..."
  },
  "started_at": null,
  "completed_at": null,
  "notes": null,
  "assignee": null
}
```

**Status transitions:** `pending` → `in-progress` (start) → `done` (done). No reverse transitions via CLI. `blocked` status exists but has no CLI transition command.

**Dependency rules:** Tasks in `depends_on` must be done before `start` succeeds. Cross-plan deps (archived plans) are assumed satisfied.

## File Layout

```
docs/plans/
├── todo/<name>.json          # active plans
├── done/<name>.json          # archived plans
├── .mutants-watermark        # RFC 3339 timestamp of last mutation test
└── tasks.schema.json         # JSON schema for plan files
```

## Known Gaps

Commands that don't exist but are useful — agents must work around them manually.

| Missing command | Workaround | Impact |
|----------------|------------|--------|
| `task add` | Write JSON directly into plan file (violates "never edit by hand" rule) | Planning agents must generate the full plan JSON in one shot via `plan create` + file write |
| `task update` | Edit plan JSON by hand | Can't update objective, context_files, etc. from CLI |
| `task block <ID>` | No CLI transition to `blocked` status | Status exists in schema but unreachable from CLI |
| `task unblock <ID>` | No way to move `blocked` → `pending` | Must edit JSON |
| `task reset <ID>` | No way to move `in-progress` → `pending` | If `start` was premature, must edit JSON |
| `plan show <NAME>` | Use `task --plan <NAME> list` (summary only) | No single command for full plan details |
| `plan delete <NAME>` | Delete file manually | No safe CLI deletion |
| `plan validate` | Rely on serde deserialization errors | No schema validation command |
| `verify --post-plan --filter` | Incompatible flags | Can't scope post-plan integration tests |

The biggest gap is **`task add`** — currently the only way to populate a plan with tasks is to write the JSON file directly, which contradicts the "never edit plan files by hand" guidance in CLAUDE.md. The writing-plans workflow works around this by generating the complete plan JSON in one shot.

## Subagent Instructions Block

When dispatching implementation subagents, include this block:

```
## Verification Commands

- Task-specific: `cargo xtask verify --filter <test_filter>`
- Affected-only: `cargo xtask verify --affected`
- Full pipeline: `cargo xtask verify`
- **Never** run `cargo nextest run` directly

## Task Lifecycle

- Before implementing: `cargo xtask task --plan <NAME> start <ID>`
- After implementing: `cargo xtask task --plan <NAME> done <ID>`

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
