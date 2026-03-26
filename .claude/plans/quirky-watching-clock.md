# Plan: Plan Directory Lifecycle (`plans/todo` → `plans/done`)

## Context

Plan files currently live in a flat `tasks/` directory with no distinction between active and completed plans. As plans accumulate, it's unclear which are in-flight vs finished. The `task done` command has no effect on plan file location. This change introduces a `plans/todo/` and `plans/done/` directory structure with automatic archival when a plan completes.

**Brief:** `docs/briefs/01-plan-lifecycle.md`

## Critical Files

| File | Role |
|------|------|
| `crates/xtask/src/task_model.rs` | Types, plan resolution, I/O helpers |
| `crates/xtask/src/task.rs` | Task commands (list, show, start, done, next) |
| `crates/xtask/src/main.rs` | CLI entry point, command dispatch |
| `crates/xtask/src/plan.rs` | **New** — plan-level commands |
| `tasks/tasks.schema.json` | Schema file (to be moved to `plans/`) |

## Target Directory Structure

```
plans/
  tasks.schema.json
  todo/<name>.json     # active plans
  done/<name>.json     # completed plans
```

## Tasks

### Phase 1: Types & Helpers

#### PLAN-001: Add plan directory helpers and PlanLocation enum
**File:** `crates/xtask/src/task_model.rs`

- Add `PlanLocation` enum (`Todo`, `Done`) with serde support
- Add `PlanInfo` struct: `{ name, location, path }`
- Add path helpers: `plans_todo_dir(root)`, `plans_done_dir(root)`
- Add `all_tasks_done(tasks: &[Task]) -> bool`

#### PLAN-002: Implement plan resolution logic
**File:** `crates/xtask/src/task_model.rs`

- Add `resolve_plan(root, name) -> Result<PlanInfo>` — searches `plans/todo/` first, then `plans/done/`
- Add `resolve_plan_mutable(root, name) -> Result<PlanInfo>` — only `plans/todo/`, error if found in `plans/done/` ("plan is archived")
- Keep old `plan_file_path()` for migration use
- **Depends on:** PLAN-001

#### PLAN-003: Add `atomic_move` helper
**File:** `crates/xtask/src/task_model.rs`

- `atomic_move(src, dest_dir) -> Result<PathBuf>` — `fs::create_dir_all(dest_dir)`, then `fs::rename(src, dest_dir.join(filename))`
- Same-filesystem rename between sibling dirs is atomic

### Phase 2: Update Existing Commands

#### PLAN-004: Route task commands through plan resolution
**File:** `crates/xtask/src/task.rs`

- Read-only commands (`list`, `show`, `next`) → `resolve_plan()`
- Mutating commands (`start`, `done`) → `resolve_plan_mutable()`
- Replace `plan_file_path()` call in `run()`
- **Depends on:** PLAN-002

#### PLAN-005: Add automatic archival to `task done`
**File:** `crates/xtask/src/task.rs`

- After marking task done and saving, check `all_tasks_done()`
- If true, call `atomic_move()` from `plans/todo/` to `plans/done/`
- Add `"archived": true|false` to JSON output
- **Depends on:** PLAN-003, PLAN-004

### Phase 3: New Plan Commands

#### PLAN-006: Create `plan.rs` with `plan list` command
**File:** `crates/xtask/src/plan.rs` (new)

- Define `PlanCommand` enum (clap): `List`, `Create { name }`, `Migrate`
- Implement `plan list`: scan both dirs, load each file, output grouped JSON:
  ```json
  { "todo": [{ "name": "x", "total": 8, "done": 3, "in_progress": 1 }],
    "done": [{ "name": "y", "total": 5, "done": 5 }] }
  ```
- **Depends on:** PLAN-001

#### PLAN-007: Implement `plan create --name <name>`
**File:** `crates/xtask/src/plan.rs`

- Scaffold `plans/todo/<name>.json` with `$schema: "../tasks.schema.json"`, empty `tasks`/`phases`
- Error if plan already exists in todo or done (use `resolve_plan`)
- Atomic write
- **Depends on:** PLAN-002, PLAN-006

#### PLAN-008: Implement `plan migrate`
**File:** `crates/xtask/src/plan.rs`

- Scan `tasks/*.json` excluding `tasks.schema.json`
- For each: load, check `all_tasks_done()`, move to `plans/todo/` or `plans/done/`
- Update `$schema` ref in each file to `"../tasks.schema.json"`
- Copy `tasks/tasks.schema.json` → `plans/tasks.schema.json`
- Output JSON summary of moves
- **Depends on:** PLAN-001, PLAN-003

### Phase 4: Integration & Schema

#### PLAN-009: Wire `Command::Plan` into CLI
**File:** `crates/xtask/src/main.rs`

- Add `mod plan;`
- Add `Plan { #[command(subcommand)] command: plan::PlanCommand }` to `Command` enum
- Dispatch to `plan::run()`
- **Depends on:** PLAN-006

#### PLAN-010: Move schema file
- Move `tasks/tasks.schema.json` → `plans/tasks.schema.json`
- No content changes needed
- **Depends on:** PLAN-008

### Phase 5: Documentation

#### PLAN-011: Update all documentation
**Files:** `CLAUDE.md`, `docs/dev-workflow.md`, `docs/guided-feature-flow.md`, `docs/test-strategy.md`

- Replace `tasks/<plan-name>.json` → `plans/todo/<plan-name>.json`
- Replace `tasks/tasks.schema.json` → `plans/tasks.schema.json`
- Add `cargo xtask plan list|create|migrate` commands to CLAUDE.md
- Document archival behavior
- Update main.rs comment on line 19
- **Depends on:** PLAN-009, PLAN-010

## Dependency Graph

```
PLAN-001 ──┬──→ PLAN-002 ──→ PLAN-004 ──┐
           │         │                    ├──→ PLAN-005
           │         │    PLAN-003 ───────┘
           │         │        │
           │         └──→ PLAN-007 ──┐
           ├──→ PLAN-006 ──→ PLAN-009│
           │         │               │
           └──→ PLAN-003 ──→ PLAN-008│
                              │      │
                         PLAN-010 ←──┘
                              │
                         PLAN-011
```

## Verification

1. `cargo xtask verify` — full pipeline passes after each task
2. `cargo xtask plan create --name test-plan` — creates `plans/todo/test-plan.json`
3. `cargo xtask plan list` — shows the plan under `todo`
4. `cargo xtask task --plan test-plan list` — resolves from `plans/todo/`
5. Mark all tasks done → file moves to `plans/done/`, output has `"archived": true`
6. `cargo xtask plan list` — plan now under `done`
7. `cargo xtask task --plan test-plan list` — still resolves (from `plans/done/`)
8. `cargo xtask task --plan test-plan start X` — errors ("plan is archived")
9. Place a test `.json` in `tasks/`, run `cargo xtask plan migrate` — moves correctly
