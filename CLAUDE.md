# FileScope — Project Context

Static import graph analyzer for TypeScript/TSX and Rust projects. Scopes developer workflows (tests, lint, builds) to only the files affected by a change.

## Architecture

Rust workspace with crates under `crates/`. See `docs/tech-strategy.md` for full architecture.

```
crates/
  core/       # shared types, error types, string interner
  discovery/  # source file discovery & change detection (git, watcher)
  parser/     # tree-sitter parsing (TS/TSX + Rust)
  resolver/   # per-language module resolution
  graph/      # DAG construction, affected-set, hashing
  store/      # KV store trait + backend
  cli/        # filescope binary, JSON output contract
  napi/       # napi-rs Node.js bindings
  xtask/      # cargo xtask verify, cargo xtask task, cargo xtask plan (unit tested, 50 tests)
```

## Key docs

- `docs/concept.md` — constraints, guarantees, design decisions
- `docs/tech-strategy.md` — component architecture, API surfaces, performance discipline
- `docs/test-strategy.md` — test layers, verification pipeline, component scenarios, task schema
- `docs/dev-workflow.md` — 3-phase workflow: scope → plan → implement

## Plan system

Plans live in `plans/todo/<name>.json` (active) and `plans/done/<name>.json` (archived).
When all tasks in a plan are marked done, the plan is automatically archived to `plans/done/`.

```bash
cargo xtask plan list                          # list all plans (todo + done)
cargo xtask plan create --name <name>          # create empty plan in plans/todo/
cargo xtask plan migrate                       # migrate legacy tasks/*.json to plans/
```

## Task system

Use `cargo xtask task` commands — never edit plan files by hand.

```bash
cargo xtask task list --plan <name> [--status pending]
cargo xtask task show --plan <name> <TASK-ID>
cargo xtask task start --plan <name> <TASK-ID>
cargo xtask task done --plan <name> <TASK-ID>
cargo xtask task next --plan <name>
```

Task schema: `plans/tasks.schema.json`

## Verification

```bash
cargo xtask verify [--filter <test-filter>]
cargo xtask verify --post-plan    # + OSS integration tests
cargo xtask verify --mutants      # + mutation testing (resets mutation counter)
```

Runs sequentially: `cargo fmt --check` → `cargo clippy -- -D warnings` → `cargo nextest run`.

Mutation testing runs every 5th plan (not every post-plan). A watermark timestamp in `plans/.mutants-watermark` records the last successful run. When `cargo xtask task done` archives a plan, the confirmation output lists untested plans (archived after the watermark) and signals whether `--mutants` is due.

## TDD Guard

`.claude/hooks.json` configures `tdd-guard` to enforce TDD on `Write|Edit|MultiEdit|TodoWrite` operations. `tdd-guard-rust` is available via mise for Rust test reporting.

## Coding conventions

### Rust crates (`crates/`)

- **Inline docblocks on all structs and methods** — no exceptions.
- Each docblock must explain **why** something exists and **how** to use it.
- **Avoid cloning as much as possible.** Prefer borrowing, references, and lifetimes over `.clone()`.
- **Every crate must have a README.md** covering: why the crate exists, where it sits in the architecture, how to use it, and how to develop it.

### Packages (`packages/`)

- **Inline docs on all exported types and functions** — no exceptions.
- Each docblock must explain **why** something exists and **how** to use it.
- **Every package must have a README.md** covering: why the package exists, where it sits in the architecture, how to use it, and how to develop it.

## Workflow: Planning session (Phase 2)

When asked to plan a feature:

1. Read the feature brief provided by the developer
2. Read relevant docs (`concept.md`, `tech-strategy.md`, `test-strategy.md`)
3. Ask clarifying questions — see `docs/guided-feature-flow.md` for the questionnaire
4. Propose tasks following **type-first decomposition**: types → errors → traits → impl → integration
5. For each task, fill the full schema including the `smart` criteria object
6. Write test files as specs (pre-written tests that define correctness)
7. Present task definitions and tests for human review

## Workflow: Implementation session (Phase 3)

Context boundary: discard the planning session. Start fresh. Read only:
- This file (`CLAUDE.md`)
- The plan file (`plans/todo/<plan-name>.json`)
- Test files referenced by each task

Agent loop:

1. `cargo xtask task next --plan <name>` — pick the first unblocked pending task
2. Read `context_files` and `test_file` from the task
3. `cargo xtask verify --filter <test_filter>` — confirm RED (tests fail)
4. Implement the deliverables
5. `cargo xtask verify --filter <test_filter>` — confirm GREEN (tests pass)
6. `cargo xtask verify` — full pipeline passes
7. **Before marking done**: search all files you created or modified for `TODO`, `FIXME`, `HACK`, or `XXX` comments. If any exist, the task is **not done** — either implement the missing functionality or escalate to the user. Never mark a task as done with open TODO/FIXME comments in deliverable code.
8. `cargo xtask task done --plan <name> <TASK-ID>`

### Post-plan verification

- When `cargo xtask task done` reports `"archived": true`, run the command from `post_plan_verification.command`
- If `mutants_due` is true, the command includes `--mutants` — for surviving mutants: add killing tests or document equivalence, re-run until clean
- Only report "plan complete" after post-plan verification passes

## General instructions

* Use deno for one-off and inline scripting 