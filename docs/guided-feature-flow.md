# FileScope — Guided Feature Flow

How to start a new feature, from design through task planning to implementation handoff.

---

## Phase 1 — Design session (agent + human)

Start a Claude Code session. Provide your feature idea — it can be rough ("add PHP support") or detailed.

The agent uses the **brainstorming** superpowers skill to drive the design:

1. Explores project context (reads `concept.md`, `tech-strategy.md`, `test-strategy.md`, recent commits)
2. Asks clarifying questions one at a time
3. Proposes 2-3 approaches with trade-offs and a recommendation
4. Presents design section by section for approval
5. Writes validated brief to `docs/briefs/<name>.md`
6. Self-review: placeholder scan, internal consistency, scope check, ambiguity check

### Question bank

The agent draws from these topics when asking clarifying questions. Not all apply to every feature — skip irrelevant ones.

| # | Question | Purpose |
|---|----------|---------|
| 1 | What is the feature scope in 1-2 sentences? | Confirm understanding |
| 2 | Which components are affected? | Scope the task decomposition |
| 3 | What are the inputs and outputs of the new functionality? | Define interface contracts |
| 4 | Are there new error cases? What should happen when they occur? | Error handling design |
| 5 | What existing types need to change? | Identify breaking changes |
| 6 | What new types are needed? | Type-first decomposition starting point |
| 7 | Which test scenarios from `test-strategy.md` are relevant? | Connect to existing test plan |
| 8 | Are there additional edge cases not in the test strategy? | Completeness |
| 9 | Are there cross-component dependencies? | Ordering and dependency graph |
| 10 | Does this affect the CLI output contract or napi surface? | API stability |

### Human review gate — design brief

Review the brief in `docs/briefs/<name>.md`. Check that:

- The scope is clear and bounded
- The approach aligns with your understanding of the codebase
- Edge cases and constraints are captured
- The brief is self-contained

Revise as many times as needed. **Do not proceed until the brief is right.**

---

## Phase 2 — Planning session (agent + human review)

Start a new Claude Code session. Provide the approved brief and say:

> Plan the implementation for this feature.

### Task decomposition

The agent reads the design brief and proposes tasks following **type-first decomposition**:

1. **Types** — data structures, enums, error variants
2. **Errors** — error types for the component
3. **Traits** — interfaces the implementation must satisfy
4. **Implementation** — the actual logic
5. **Integration** — wiring components together

For each task, fill the full schema (see `docs/plans/tasks.schema.json`):

```json
{
  "id": "RESOLVER-010",
  "title": "Implement tsconfig paths resolution",
  "status": "pending",
  "depends_on": ["RESOLVER-005", "RESOLVER-006"],
  "objective": "Resolve import specifiers that match tsconfig paths patterns to their mapped filesystem locations",
  "context_files": [
    "crates/resolver/src/types.rs",
    "crates/resolver/src/tsconfig.rs",
    "docs/tech-strategy.md"
  ],
  "interface_contract": "pub fn resolve_paths(specifier: &str, paths: &TsconfigPaths, base_url: &Path) -> Option<ResolvedPath>",
  "test_file": "crates/resolver/tests/tsconfig_paths.rs",
  "test_filter": "resolver::tests::tsconfig_paths",
  "verify_command": "cargo xtask verify --filter resolver::tests::tsconfig_paths",
  "deliverables": ["crates/resolver/src/tsconfig_paths.rs"],
  "smart": {
    "specific": "Produces crates/resolver/src/tsconfig_paths.rs with resolve_paths function matching the interface contract",
    "measurable": "cargo xtask verify --filter resolver::tests::tsconfig_paths exits 0",
    "actionable": "context_files contain all type definitions and resolution semantics needed",
    "relevant": "Consumed by RESOLVER-011 (full resolution pipeline integration)",
    "timebound": "Single function implementation, completable in one session"
  },
  "notes": "Must handle wildcard patterns like @/* -> src/*. See TS docs on path mapping.",
  "assignee": null,
  "started_at": null,
  "completed_at": null
}
```

The agent also writes test files that serve as the spec for each task.

### Self-review before presenting

The agent checks its own work:

- **Spec coverage:** every requirement in the design brief maps to a task
- **Placeholder scan:** no TBD/TODO in task definitions or test files
- **Type consistency:** interface contracts across tasks use consistent names/signatures
- **Test isolation:** each test file compiles independently of unimplemented tasks

### Human review gate — task definitions and tests

**This is the most critical review in the entire workflow.** Task definitions and tests receive more scrutiny than implementation code, because:

- Tasks define scope — a badly scoped task leads to wasted agent work
- Tests define correctness — wrong tests mean a passing implementation is wrong
- Interface contracts lock in design — changing them means redoing work

Review checklist:

| # | Check | What to look for |
|---|-------|-----------------|
| 1 | **Completeness** | Are all edge cases from `docs/test-strategy.md` scenario tables covered? |
| 2 | **Correctness** | Do test expectations match the spec in `docs/tech-strategy.md`? |
| 3 | **Interface contracts** | Are the Rust signatures right? Do types exist or need to be created? Do they fit the zero-copy discipline? |
| 4 | **Dependency order** | Does `depends_on` accurately reflect what must exist before this task? |
| 5 | **Context sufficiency** | Can someone implement this task from `context_files` alone, without guessing? |
| 6 | **Atomicity** | Is each task exactly one testable artifact? Could it be split further? Should it be? |
| 7 | **Test isolation** | Does each test file compile independently of unimplemented tasks? |
| 8 | **SMART criteria** | Specific files, measurable via verify, actionable from context, relevant to downstream, single-session scope? |

Revise as many times as needed. **Do not proceed until task definitions and tests are right.**

---

## Context boundary

After review approval, **discard the planning session**. Start a new Claude Code session for implementation. The planning context is intentionally thrown away so the agent approaches implementation fresh, guided only by:

- `CLAUDE.md` — project-level context
- `docs/plans/todo/<plan-name>.json` — the reviewed task definitions
- Test files — the reviewed specs

This tests that the task definitions are truly self-contained.

---

## Phase 3 — Implementation (subagent-driven)

In the new session, say:

> Implement plan <plan-name>.

The agent uses the **subagent-driven-development** superpowers skill with **using-git-worktrees** for isolation. See `CLAUDE.md` and `dev-workflow.md` for the full per-task loop (implementer subagent → spec reviewer → code quality reviewer → task done).

---

## Phase 4 — Completion

After all tasks are done and `cargo xtask verify --post-plan` passes, the agent uses the **finishing-a-development-branch** superpowers skill to present options (merge, PR, keep, discard) and land changes on the main worktree.

Work isn't "done" until it's on the main branch in the main worktree and `cargo xtask verify` passes there.
