# Plan: xtask Unit Tests + tdd-guard Integration

## Context

The xtask crate (`crates/xtask/`) enforces the TDD workflow for every other crate (plan management, task state machine, verification pipeline) but has zero tests itself. Any regression in plan resolution, task state transitions, auto-archival, or verify pipeline composition would silently corrupt the development workflow. Additionally, `.claude/hooks.json` (tdd-guard-rust integration) does not exist yet.

**Feature brief:** `docs/briefs/02-xtask-tests.md`

---

## Approach

Add `#[cfg(test)] mod tests` blocks to each of the 4 source files. Use `tempfile` (dev-dependency) for filesystem tests. Extract a minimal `build_verify_steps()` function in verify.rs so command construction is testable without subprocess spawning. Create `.claude/hooks.json` for tdd-guard-rust. Update docs.

### Key design decisions

1. **Visibility:** `#[cfg(test)] mod tests` in the same file can access private `cmd_*` functions directly. No visibility changes needed.

2. **Shared test helpers:** Define `pub(crate)` helpers (`make_task`, `make_tasks_file`, `setup_workspace`) in `task_model::tests` so task.rs and plan.rs test modules can reuse them via `use crate::task_model::tests::*`.

3. **verify.rs testability:** Extract `build_verify_steps(filter: Option<&str>) -> Vec<VerifyStep>` as a pure function. Refactor `run()` to call it internally. Behavior is identical — this is a minimal extraction, not a refactoring.

4. **stdout in tests:** Mutating commands (start, done, create, migrate) are verified by reloading files and checking state. Read-only commands (list, show, next) are verified via Ok/Err return values. No stdout capture needed.

5. **tdd-guard-rust:** Exact CLI flags must be verified at implementation time via `tdd-guard-rust --help`. The plan documents the expected hook structure; implementor must confirm compatibility.

---

## Tasks

### Phase 0: Foundation

#### XTASK-001: Add tempfile dev-dependency and shared test helpers

**Files:**
- `crates/xtask/Cargo.toml` — add `[dev-dependencies] tempfile = "3"`
- `crates/xtask/src/task_model.rs` — add `#[cfg(test)] pub(crate) mod tests` with helpers

**Helpers to create:**
```rust
pub(crate) fn make_task(id: &str, status: TaskStatus) -> Task  // minimal valid Task
pub(crate) fn make_tasks_file(tasks: Vec<Task>) -> TasksFile    // wraps tasks in TasksFile
pub(crate) fn setup_workspace(file: &TasksFile, name: &str, loc: PlanLocation) -> TempDir
```

**Canary test:** `make_task_helper_produces_valid_struct`

**Test filter:** `task_model::tests::make_task_helper`

---

### Phase 1: Unit Tests

#### XTASK-002: task_model.rs pure-logic and filesystem tests

**Depends on:** XTASK-001
**File:** `crates/xtask/src/task_model.rs` (extend test module)

Pure logic tests (no I/O):
| Test | Verifies |
|------|----------|
| `all_tasks_done_empty_is_false` | Empty slice returns false |
| `all_tasks_done_mixed_is_false` | One Done + one Pending = false |
| `all_tasks_done_all_done_is_true` | All Done = true |
| `compute_blocked_by_inverts_depends_on` | T-002 depends_on T-001 => T-001.blocked_by has T-002 |
| `compute_blocked_by_clears_previous` | Pre-existing blocked_by is replaced |
| `find_task_index_case_insensitive` | "t-001" finds "T-001" |
| `find_task_index_missing_returns_none` | Unknown ID = None |
| `is_unblocked_no_deps` | Empty depends_on = unblocked |
| `is_unblocked_deps_all_done` | All deps Done = unblocked |
| `is_unblocked_deps_not_done` | Any dep Pending = blocked |

Filesystem tests (tempdir):
| Test | Verifies |
|------|----------|
| `load_valid_plan_parses_tasks` | Load fixture, verify task count/status |
| `load_missing_file_returns_error` | Err containing "failed to read" |
| `load_malformed_json_returns_error` | Err containing "failed to parse" |
| `save_and_load_round_trip` | save() then load() = identical data |
| `save_leaves_no_temp_file` | No `.tasks.tmp.json` after save |
| `resolve_plan_finds_todo_first` | Plan in both dirs => returns Todo |
| `resolve_plan_falls_back_to_done` | Plan only in done/ => returns Done |
| `resolve_plan_not_found_returns_error` | Neither dir => Err |
| `resolve_plan_mutable_rejects_done` | Plan in done/ => Err "archived" |
| `resolve_plan_mutable_finds_todo` | Plan in todo/ => Ok |
| `atomic_move_creates_dest_dir` | Moves file, creates dir if needed |
| `atomic_move_preserves_filename` | Filename unchanged after move |

**Test filter:** `task_model::tests`

---

#### XTASK-003: task.rs unit tests

**Depends on:** XTASK-001
**File:** `crates/xtask/src/task.rs` — add `#[cfg(test)] mod tests`

| Test | Verifies |
|------|----------|
| `cmd_list_returns_ok_for_valid_plan` | 3 tasks, no filter => Ok |
| `cmd_list_with_status_filter_returns_ok` | Filter "pending" => Ok |
| `cmd_list_with_invalid_status_returns_error` | Filter "bogus" => Err |
| `cmd_show_valid_id_returns_ok` | Existing ID => Ok |
| `cmd_show_unknown_id_returns_error` | "NONEXISTENT" => Err "task not found" |
| `cmd_start_pending_transitions_to_in_progress` | Reload file: status=InProgress, started_at=Some |
| `cmd_start_non_pending_returns_error` | InProgress task => Err "expected 'pending'" |
| `cmd_done_in_progress_transitions_to_done` | Reload file: status=Done, completed_at=Some |
| `cmd_done_non_in_progress_returns_error` | Pending task => Err "expected 'in-progress'" |
| `cmd_done_last_task_triggers_archive` | Single InProgress task => file moved to done/ |
| `cmd_next_returns_first_unblocked_pending` | T-001 Done, T-002 Pending (depends T-001) => Ok |
| `cmd_next_all_blocked_returns_ok` | Circular deps => Ok with null task message |

**Test filter:** `task::tests`

---

#### XTASK-004: plan.rs unit tests

**Depends on:** XTASK-001
**File:** `crates/xtask/src/plan.rs` — add `#[cfg(test)] mod tests`

| Test | Verifies |
|------|----------|
| `scan_plans_empty_dir_returns_empty` | Non-existent dir => Ok(vec![]) |
| `scan_plans_counts_tasks_correctly` | 2 plans with known counts => correct JSON values |
| `scan_plans_ignores_non_json_files` | .txt file => not in results |
| `cmd_list_groups_by_todo_and_done` | One plan each dir => Ok |
| `cmd_create_scaffolds_empty_plan` | File created, tasks=[], phases=[], $schema set |
| `cmd_create_rejects_duplicate` | Duplicate name => Err "already exists" |
| `cmd_migrate_moves_completed_to_done` | All Done => plans/done/ |
| `cmd_migrate_moves_incomplete_to_todo` | Mixed status => plans/todo/ |
| `cmd_migrate_no_tasks_dir_returns_error` | No tasks/ => Err "not found" |
| `cmd_migrate_copies_schema_file` | tasks.schema.json => plans/tasks.schema.json |

**Test filter:** `plan::tests`

---

#### XTASK-005: Extract build_verify_steps and add verify.rs tests

**Depends on:** none
**File:** `crates/xtask/src/verify.rs`

Add `VerifyStep` struct and `build_verify_steps()` function. Refactor `run()` to use it internally (behavior unchanged).

```rust
#[derive(Debug, PartialEq)]
struct VerifyStep { label: String, args: Vec<String> }

fn build_verify_steps(filter: Option<&str>) -> Vec<VerifyStep>
```

| Test | Verifies |
|------|----------|
| `verify_steps_without_filter_has_three_steps` | build(None) => 3 steps |
| `verify_steps_order_is_fmt_clippy_nextest` | Labels in correct order |
| `verify_steps_without_filter_runs_full_nextest` | Last step: cargo nextest run --no-tests=pass |
| `verify_steps_with_filter_produces_test_expression` | Filter "parser::tests" => -E "test(parser::tests)" |
| `verify_step_labels_are_human_readable` | Each label describes its command |

**Test filter:** `verify::tests`

---

### Phase 2: tdd-guard + Docs

#### XTASK-006: Create .claude/hooks.json and update .mise.toml

**Depends on:** none
**Files:**
- `.claude/hooks.json` — new file
- `.mise.toml` — add `"cargo:tdd-guard-rust" = "latest"`

**Implementation requirement:** Before writing hooks.json, run `tdd-guard-rust --help` (after installing via mise) to verify the exact CLI flags. The expected structure is:

```json
{
  "hooks": {
    "PreToolUse": [{ "matcher": "...", "hook": { "type": "command", "command": "tdd-guard-rust pre-tool ..." } }],
    "PostToolUse": [{ "matcher": "...", "hook": { "type": "command", "command": "tdd-guard-rust post-tool ..." } }]
  }
}
```

The exact matcher patterns and command flags must be confirmed against the tool's actual CLI at implementation time.

**Verification:** `tdd-guard-rust --version` succeeds; hooks.json is valid JSON matching the tool's expected format.

---

#### XTASK-007: Update documentation

**Depends on:** XTASK-002, XTASK-003, XTASK-004, XTASK-005, XTASK-006
**Files:**
- `docs/test-strategy.md` — add xtask to Component Test Scenarios (section 4) with ~15 scenarios
- `docs/dev-workflow.md` — document tdd-guard hook setup in Prerequisites section
- `CLAUDE.md` — note xtask is tested and tdd-guard is configured

---

## Dependency graph

```
XTASK-001 (helpers)
  ├── XTASK-002 (task_model tests)
  ├── XTASK-003 (task.rs tests)
  └── XTASK-004 (plan.rs tests)

XTASK-005 (verify.rs tests) — independent

XTASK-006 (tdd-guard hooks) — independent

XTASK-007 (docs) — depends on all above
```

## Test count

| File | Tests |
|------|-------|
| task_model.rs | 23 |
| task.rs | 12 |
| plan.rs | 10 |
| verify.rs | 5 |
| **Total** | **50** |

## Verification

After all tasks:
```bash
cargo xtask verify          # full pipeline passes (fmt + clippy + all 50 tests)
cargo nextest run -p xtask  # xtask tests specifically
tdd-guard-rust --version    # tdd-guard installed
cat .claude/hooks.json      # hooks file exists with valid config
```
