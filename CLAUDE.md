# Soll — Project Context

Static import graph analyzer for TypeScript/TSX, Rust, Kotlin, and PHP projects. Scopes developer workflows (tests, lint, builds) to only the files affected by a change.

## Architecture

Rust workspace with crates under `crates/`. See `docs/tech-strategy.md` for full architecture.

```
crates/
  core/              # shared types, error types, string interner
  discovery/         # source file discovery & change detection (git, watcher)
  parser/            # tree-sitter parsing (TS/TSX, Rust, Kotlin, PHP)
  facts/             # file-level fact extraction and caching pipeline
  resolver/          # per-language module resolution
  graph/             # DAG construction, affected-set, hashing
  store/             # git-aware content-addressed cache
  git-index/         # zero-dependency git index parser for cache validation
  git-odb/           # minimal read-only git object database
  lockfile/          # lockfile parsing and dependency diffing
  watchman/          # watchman socket discovery and client
  cli/               # soll binary, JSON output contract
  napi/              # napi-rs Node.js bindings
  jni/               # JNI bindings (Kotlin/JVM)
  xtask/             # cargo xtask verify, cargo xtask task, cargo xtask plan
  integration-tests/ # cross-crate integration tests
```

## Key docs

- `docs/concept.md` — constraints, guarantees, design decisions
- `docs/tech-strategy.md` — component architecture, API surfaces, performance discipline
- `docs/test-strategy.md` — test layers, verification pipeline, component scenarios, task schema
- `docs/dev-workflow.md` — 4-phase workflow: design → plan → implement → complete

## Plan system

Plans live in `docs/plans/todo/<name>.json` (active) and `docs/plans/done/<name>.json` (archived).
When all tasks in a plan are marked done, the plan is automatically archived to `docs/plans/done/`.

```bash
cargo xtask plan list                          # list all plans (todo + done)
cargo xtask plan create --name <name>          # create empty plan in docs/plans/todo/
cargo xtask plan migrate                       # migrate legacy tasks/*.json to docs/plans/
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

Task schema: `docs/plans/tasks.schema.json`

## Verification

```bash
cargo xtask verify [--filter <test-filter>]
cargo xtask verify --post-plan    # + OSS integration tests
cargo xtask verify --mutants      # + mutation testing (resets mutation counter)
```

Runs sequentially: `cargo fmt --check` → `cargo clippy -- -D warnings` → `cargo nextest run`.
Runs in parallel: `bun run format:check` → `bun run --filter './packages/*' build` → `typecheck` → `test`.

**Never run `cargo nextest run` directly.** Always use `cargo xtask verify` (with `--affected` or `--filter`) or `cargo nextest-soll` so that test selection benefits from soll's import graph. This applies to all agents, subagents, and manual invocations.

Mutation testing runs every 5th plan (not every post-plan). A watermark timestamp in `docs/plans/.mutants-watermark` records the last successful run. When `cargo xtask task done` archives a plan, the confirmation output lists untested plans (archived after the watermark) and signals whether `--mutants` is due.

## Code navigation with soll

Use `soll` as the primary tool for navigating this codebase. Prefer `soll inspect` and `soll affected` over grepping for imports or manually tracing dependencies.

### Finding related files (`soll inspect`)

Before reading or modifying a file, run `soll inspect` to understand its position in the graph:

```bash
cargo run --bin soll -- inspect <file>
```

Returns JSON with `data.imports` (files this file depends on) and `data.importedBy` (files that depend on this file). Use this instead of:
- Grepping for `use`/`import` statements to find dependencies
- Searching for a symbol name to find consumers
- Manually guessing which files are related

**When to use:**
- Starting work on a file — inspect it first to see its neighborhood
- Looking for where a type/function is used — check `importedBy`
- Understanding what a module depends on — check `imports`
- Deciding what to read for context — read the direct imports, not random files

### Understanding change impact (`soll affected`)

Before committing or to scope verification, compute the affected set:

```bash
cargo run --bin soll -- affected --changed <files...>
```

Returns JSON: `data.files` (transitively affected paths), `data.changedFiles`, `data.nodeCount`, `data.edgeCount`. Use this instead of:
- Guessing which crates might be affected
- Running full verification when only a subset is needed
- Manually tracing dependency chains

**When to use:**
- After modifying files — know the blast radius before verifying
- Scoping test runs — use `cargo xtask verify --affected` to automatically scope nextest to affected crates/files
- Assessing risk — a large affected set means a high-risk change; a small one means it's isolated
- Cross-task awareness — track which files were affected by prior tasks to inform subsequent ones

### Navigation patterns

| Goal | Command | What to look at |
|------|---------|-----------------|
| "What does this file depend on?" | `soll inspect <file>` | `data.imports[].path` |
| "What breaks if I change this?" | `soll affected --changed <file>` | `data.files[].path` |
| "Who uses this module?" | `soll inspect <file>` | `data.importedBy[].path` |
| "Is this change isolated?" | `soll affected --changed <files>` | `data.files` length and crate spread |
| "What's the entry point for this crate?" | `soll inspect crates/<name>/src/lib.rs` | `data.imports` for the module tree |

### Tip for subagents

Implementer and reviewer subagents should use `cargo xtask verify --affected` for scoped verification and `soll inspect` for coupling checks. See the subagent-driven-development skill for details.

## TDD Guard

`.claude/hooks.json` configures `tdd-guard` to enforce TDD on `Write|Edit|MultiEdit|TodoWrite` operations. `tdd-guard-rust` is available via mise for Rust test reporting.

## Formatting

Hooks in `.claude/hooks.json` auto-format files on Write/Edit, but **subagents don't inherit hooks**. All agents (including subagents) must format before committing:

- **Rust:** `cargo fmt` (already part of `cargo xtask verify`)
- **TS/JS/MDX:** `bunx oxfmt <file>` on each changed file, or `bun run format` for all

Never commit unformatted code. If in doubt, run `bun run format:check` before committing.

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

## Workflow: Design session (Phase 1)

When asked to design a feature, use the **brainstorming** superpowers skill:

1. Explore project context (read `concept.md`, `tech-strategy.md`, `test-strategy.md`, recent commits)
2. Ask clarifying questions one at a time — drawing from `docs/guided-feature-flow.md` question bank
3. Propose 2-3 approaches with trade-offs and a recommendation
4. Present design section by section for approval
5. Write validated brief to `docs/briefs/<name>.md`
6. Self-review: placeholder scan, internal consistency, scope check, ambiguity check
7. Human reviews written brief

## Workflow: Planning session (Phase 2)

When asked to plan a feature (with an approved design brief):

1. Read the design brief from `docs/briefs/<name>.md`
2. Read relevant docs (`concept.md`, `tech-strategy.md`, `test-strategy.md`)
3. Propose tasks following **type-first decomposition**: types → errors → traits → impl → integration
4. For each task, fill the full schema including the `smart` criteria object
5. Write test files as specs (pre-written tests that define correctness)
6. Self-review before presenting to human:
   - **Spec coverage:** every requirement in the design brief maps to a task
   - **Placeholder scan:** no TBD/TODO in task definitions or test files
   - **Type consistency:** interface contracts across tasks use consistent names/signatures
   - **Test isolation:** each test file compiles independently of unimplemented tasks
7. Present task definitions and tests for human review

## Workflow: Implementation session (Phase 3)

Context boundary: discard the planning session. Start fresh.

Use the **subagent-driven-development** superpowers skill with **using-git-worktrees** for isolation:

### Setup

1. Create an isolated workspace on a feature branch (using-git-worktrees skill)
2. Read the plan (`docs/plans/todo/<plan-name>.json`), extract all tasks

### Per-task loop

1. Dispatch an **implementer subagent** with: task JSON, test file content, context file content (plus cross-task notes if prior tasks affected this task's files)
2. Subagent runs:
   - `cargo xtask task start --plan <name> <TASK-ID>`
   - `cargo xtask verify --filter <test_filter>` — confirm RED (tests fail)
   - Implement the deliverables
   - `cargo xtask verify --filter <test_filter>` — confirm GREEN (tests pass)
   - Scoped verify: `cargo xtask verify --affected`
   - Check all created/modified files for `TODO`, `FIXME`, `HACK`, `XXX` — if any exist, the task is **not done**
   - Commit (report includes blast radius: affected file count, crate list)
3. **Orchestrator post-check** (runs in parent session, not subagent):
   - `cargo xtask verify --affected` — catches formatting, lint, and test issues that subagents miss because hooks don't propagate to subagents
   - If verify fails: send fixes back to implementer subagent, re-verify
4. Dispatch **spec reviewer subagent** with affected set — checks implementation against task objective, interface contract, deliverables, and blast radius scope
5. If issues: implementer fixes, re-review, re-run orchestrator post-check
6. Dispatch **code quality reviewer subagent** with affected set — checks Rust conventions (docblocks, borrowing over cloning, error handling) plus coupling via `soll inspect`
7. If issues: implementer fixes, re-review, re-run orchestrator post-check
8. Note affected set for cross-task awareness
9. `cargo xtask task done --plan <name> <TASK-ID>`

### Debugging

When tests fail unexpectedly or a subagent is stuck, use the **systematic-debugging** superpowers skill. Find root cause before attempting fixes.

### Post-plan verification

- When `cargo xtask task done` reports `"archived": true`, run `cargo xtask verify --post-plan` (never include `--mutants`, regardless of `mutants_due`)
- Only report "plan complete" after post-plan verification passes

### Completion

After post-plan verification passes, use the **finishing-a-development-branch** superpowers skill:

1. Present options: merge locally, create PR, keep branch, discard
2. After merge or PR merge: switch to main worktree, `git pull`, then verify with `soll affected --base <base-commit>` where base is the last commit before the branch's changes
3. Clean up worktree
4. Confirm to user: branch name, commit(s) landed, verify status

## General instructions

* **Prefer reusable helper scripts over inline scripts.** When a task calls for scripting (data transforms, file manipulation, code generation, etc.), create a reusable TS script in `scripts/` runnable via `bunx` or `bun run` instead of writing bespoke inline shell or Python scripts. Keep scripts general-purpose and parameterized so they can be reused across tasks. Only use commands allowlisted in `.claude/settings.json`: `bun`, `bunx`, `cargo`, `gh`, `git`.