# Plan: JSON Task CLI + Guided Feature Flow

## Context

FileScope is a documentation-first Rust project with no source code yet. The dev workflow (docs/dev-workflow.md) specifies a task-based decomposition system where an AI agent (Claude Code) picks up tasks from `tasks/tasks.json` and implements them via TDD. Two things are needed to bootstrap this workflow:

1. **`cargo xtask task` CLI** — manages task lifecycle (list, show, start, done, next) with JSON output for agent consumption
2. **Guided feature flow** — CLAUDE.md + prompt template so the developer can kick off planning sessions consistently

---

## Part 1: Task CLI (`cargo xtask`)

### Workspace Setup (minimal)

Create only what's needed — workspace root + xtask + a minimal core crate (so `verify` has something to compile):

| File | Purpose |
|------|---------|
| `Cargo.toml` | Workspace root, `resolver = "2"`, members = `crates/*` |
| `.cargo/config.toml` | Alias: `xtask = "run --package xtask --"` |
| `crates/core/Cargo.toml` | Minimal crate (`filescope-core`), no deps |
| `crates/core/src/lib.rs` | Empty placeholder |
| `crates/xtask/Cargo.toml` | Deps: clap (derive), serde, serde_json, chrono |

### xtask Crate Structure

```
crates/xtask/src/
  main.rs          # Clap entry point, dispatches to task/verify
  task.rs          # Task subcommand handlers (list, show, start, done, next)
  task_model.rs    # Task/Phase structs, JSON I/O, dependency helpers
  verify.rs        # Runs fmt → clippy → nextest sequentially
```

### Data Model (`task_model.rs`)

- `TasksFile` — top-level struct with `tasks: Vec<Task>` and `phases: Vec<Phase>`
- `Task` — all fields from the spec; `status` is an enum (`pending`, `in-progress`, `done`, `blocked`); includes a `smart` struct with explicit SMART criteria strings
- `blocked_by` is **computed at read time** from the inverse of `depends_on` — not manually managed in the JSON file
- `load()` / `save()` helpers; save uses write-to-temp-then-rename for atomicity
- Workspace root discovery via walking up from CWD looking for `Cargo.toml` with `[workspace]`

### Commands

All `task` subcommands require `--plan <name>` to select the plan file (`tasks/<name>.json`).

| Command | Behavior | Output |
|---------|----------|--------|
| `task list --plan <p> [--status s]` | Load tasks, compute blocked_by, filter by status | JSON array of task summaries (id, title, status, depends_on, blocked_by) |
| `task show --plan <p> <id>` | Find task by ID | Full task JSON |
| `task start --plan <p> <id>` | Assert pending → set in-progress, record `started_at` | Confirmation JSON |
| `task done --plan <p> <id>` | Assert in-progress → set done, record `completed_at` | Confirmation JSON |
| `task next --plan <p>` | First pending task where all `depends_on` are done | Full task JSON, or `{ "task": null }` |
| `verify [--filter f]` | Run fmt → clippy → nextest, short-circuit on failure | Inherited stdout/stderr from subprocesses |

All task commands output JSON to stdout. Errors go to stderr as `{ "error": "message" }`.

### Task Files

One JSON file per plan in `tasks/`, named `tasks/<plan-name>.json`. The `--plan <name>` flag selects which file to operate on (resolves to `tasks/<name>.json`).

Example: `cargo xtask task list --plan foundation` reads `tasks/foundation.json`.

| File | Purpose |
|------|---------|
| `tasks/<plan-name>.json` | Per-plan task file, e.g. `tasks/foundation.json` |
| `tasks/tasks.schema.json` | JSON Schema referenced by each plan file via `$schema` |

### JSON Schema (`tasks/tasks.schema.json`)

Tasks follow SMART criteria. The schema encodes this via a required `smart` object and field-level descriptions that tie each property to its SMART dimension:

- **Specific** — `deliverables` (exact files), `interface_contract` (exact signatures), `context_files` (exact reading list)
- **Measurable** — `verify_command` + `test_filter` (machine-verifiable pass/fail)
- **Actionable** — `context_files` (everything needed to implement, no guessing), `objective` (clear goal)
- **Relevant** — `depends_on` (produces artifacts consumed downstream)
- **Timebound** — single agent session scope (one atomic testable unit)

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "FileScope Task Plan",
  "description": "A plan containing SMART tasks for AI agent implementation via TDD.",
  "type": "object",
  "required": ["tasks", "phases"],
  "properties": {
    "$schema": { "type": "string" },
    "tasks": {
      "type": "array",
      "items": {
        "type": "object",
        "required": [
          "id", "title", "status", "depends_on", "objective",
          "context_files", "interface_contract", "test_file",
          "test_filter", "verify_command", "deliverables", "smart"
        ],
        "properties": {
          "id": {
            "type": "string",
            "pattern": "^[A-Z]+-\\d+$",
            "description": "Unique task ID. Format: COMPONENT-NNN (e.g. PARSER-001)."
          },
          "title": {
            "type": "string",
            "description": "Brief imperative title (e.g. 'Define parser types')."
          },
          "status": {
            "type": "string",
            "enum": ["pending", "in-progress", "done", "blocked"]
          },
          "depends_on": {
            "type": "array",
            "items": { "type": "string" },
            "description": "Task IDs that must be done before this task can start. [SMART: Relevant — positions task in dependency chain]"
          },
          "objective": {
            "type": "string",
            "description": "1-2 sentence SMART objective. What this task produces and why. [SMART: Actionable]"
          },
          "context_files": {
            "type": "array",
            "items": { "type": "string" },
            "minItems": 1,
            "description": "Files the implementor must read. Must be sufficient to implement without guessing. [SMART: Specific + Actionable]"
          },
          "interface_contract": {
            "type": "string",
            "description": "Exact Rust type/trait/function signatures. Zero room for design decisions at implementation time. [SMART: Specific]"
          },
          "test_file": {
            "type": "string",
            "description": "Path to the pre-written test file that serves as the spec. [SMART: Measurable]"
          },
          "test_filter": {
            "type": "string",
            "description": "cargo nextest filter expression for this task's tests. [SMART: Measurable]"
          },
          "verify_command": {
            "type": "string",
            "description": "Full command to verify this task. Must exit 0 when done. [SMART: Measurable]"
          },
          "deliverables": {
            "type": "array",
            "items": { "type": "string" },
            "minItems": 1,
            "description": "Exact file paths this task produces or modifies. [SMART: Specific]"
          },
          "smart": {
            "type": "object",
            "required": ["specific", "measurable", "actionable", "relevant", "timebound"],
            "description": "Explicit SMART criteria checklist for this task.",
            "properties": {
              "specific": {
                "type": "string",
                "description": "What exact files, types, and signatures does this task produce?"
              },
              "measurable": {
                "type": "string",
                "description": "How is done verified? (e.g. 'cargo xtask verify --filter X exits 0')"
              },
              "actionable": {
                "type": "string",
                "description": "Can this be completed from context_files alone, with no guessing?"
              },
              "relevant": {
                "type": "string",
                "description": "What downstream task consumes this task's output?"
              },
              "timebound": {
                "type": "string",
                "description": "Is this completable in a single agent session? (should always be yes)"
              }
            },
            "additionalProperties": false
          },
          "notes": { "type": ["string", "null"] },
          "assignee": { "type": ["string", "null"] },
          "started_at": { "type": ["string", "null"], "format": "date-time" },
          "completed_at": { "type": ["string", "null"], "format": "date-time" }
        },
        "additionalProperties": false
      }
    },
    "phases": {
      "type": "array",
      "items": {
        "type": "object",
        "required": ["id", "name", "task_ids"],
        "properties": {
          "id": { "type": "integer" },
          "name": { "type": "string" },
          "task_ids": { "type": "array", "items": { "type": "string" } }
        },
        "additionalProperties": false
      }
    }
  },
  "additionalProperties": false
}
```

---

## Part 2: Guided Feature Flow

### CLAUDE.md (repo root)

Project context file for Claude Code containing:
- Project overview + architecture pointers
- Task system command reference
- **Planning session workflow** (Phase 2): read brief → read docs → ask questionnaire → propose tasks (type-first decomposition) → write test files → present for review
- **Implementation session workflow** (Phase 3): `task next` → read context → RED → implement → GREEN → full verify → `task done`

### docs/guided-feature-flow.md

Detailed prompt template for starting new features:
1. **Phase 1 prep checklist** — what to have ready before the planning session
2. **Planning questionnaire** — structured questions the agent asks (scope, components, inputs/outputs, error cases, types, test scenarios)
3. **Task template** — full JSON with field-by-field guidance
4. **Review checklist** — the gate from dev-workflow.md as a usable checklist
5. **Context boundary reminder** — discard planning context before implementation

---

## Implementation Order

1. `Cargo.toml` (workspace root)
2. `.cargo/config.toml` (xtask alias)
3. `crates/core/` (minimal placeholder crate)
4. `crates/xtask/Cargo.toml`
5. `crates/xtask/src/task_model.rs` (data model + JSON I/O)
6. `crates/xtask/src/verify.rs` (verification pipeline)
7. `crates/xtask/src/task.rs` (task subcommands)
8. `crates/xtask/src/main.rs` (entry point)
9. `tasks/tasks.json` + `tasks/tasks.schema.json`
10. `CLAUDE.md`
11. `docs/guided-feature-flow.md`

## Verification

1. `cargo build` — workspace compiles
2. `cargo xtask verify` — passes (fmt + clippy + nextest on empty core crate)
3. `cargo xtask task list --plan test` — returns `[]` (after creating an empty `tasks/test.json`)
4. `cargo xtask task next --plan test` — returns `{ "task": null }`
5. Manually add a test task to `tasks/test.json`, test `show`, `start`, `done`, `next` flow
