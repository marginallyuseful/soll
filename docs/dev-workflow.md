# Soll — Developer Workflow

How a human developer approaches feature work in this repo, leveraging the AI agent (Claude Code) with superpowers skills.

---

## Prerequisites

All tools are managed via [mise](https://mise.jdx.dev/) (asdf-compatible). A single command installs everything:

```bash
mise install
```

This reads `.mise.toml` at the repo root, which declares:

```toml
[tools]
rust = "1.XX.0"                     # Rust toolchain
"cargo:cargo-nextest" = "latest"    # Test runner
"cargo:cargo-mutants" = "latest"    # Mutation testing
"cargo:tdd-guard-rust" = "latest"   # TDD cycle enforcement (Claude Code hook)
```

Additionally required (installed separately):
- [Claude Code CLI](https://claude.ai/claude-code) — configured and authenticated
- `tdd-guard` npm/bun package (for Claude Code TDD enforcement hooks)
- Superpowers plugin from the Claude marketplace

### tdd-guard hook setup

The `.claude/hooks.json` file is checked into the repo and configures Claude Code to enforce TDD via `tdd-guard`. It intercepts `Write|Edit|MultiEdit|TodoWrite` operations and validates TDD adherence. No manual setup needed — the hooks file is project-level and activates automatically.

After setup: `cargo build` must succeed.

---

## Workflow overview

```
Human                              AI Agent (Claude Code)
─────                              ─────────────────────

1. Provide feature idea
   (can be rough)

2. Design session ───────────►  3. Brainstorming skill drives
   (collaborative Q&A)              design exploration + brief

◄──────────────────────────────  4. Agent presents design brief

5. REVIEW design brief
   (gate)

6. Approve / revise ──────────►  7. Agent proposes xtask tasks + tests
                                     (self-review before presenting)

◄──────────────────────────────  8. Agent presents plan

9. REVIEW task definitions
   and tests (gate)

10. Approve / revise ─────────►  11. Agent creates worktree, dispatches
    (context discarded)               subagents per task with review gates

◄──────────────────────────────  12. Post-plan verify + finish branch
                                  13. Land on main worktree

14. Final review
```

Four distinct phases. Two hard boundaries where context is discarded (after design, after planning).

---

## Phase 1 — Design session (agent + human)

Start a Claude Code session. Provide your feature idea — can be as rough as "add PHP support" or as detailed as a full brief. The agent uses the **brainstorming** superpowers skill to drive the rest:

1. Explores project context (reads `concept.md`, `tech-strategy.md`, `test-strategy.md`, recent commits)
2. Asks clarifying questions one at a time, drawing from the question bank in `guided-feature-flow.md`:
   - Feature scope, affected components
   - Inputs/outputs of new functionality
   - New error cases and handling
   - Existing types that change, new types needed
   - Relevant test scenarios from `test-strategy.md`
   - Cross-component dependencies
   - CLI output contract / NAPI surface impact
3. Proposes 2-3 approaches with trade-offs and a recommendation
4. Presents design section by section for approval
5. Writes validated brief to `docs/briefs/<name>.md`
6. Self-review: placeholder scan, internal consistency, scope check, ambiguity check

### Human review gate — design brief

Review the brief. Check that:

- The scope is clear and bounded
- The approach aligns with your understanding of the codebase
- Edge cases and constraints are captured
- The brief is self-contained (someone could plan from it without extra context)

Revise as many times as needed. **Do not proceed until the brief is right.**

---

## Phase 2 — Planning session (agent + human review)

Start a new Claude Code session (or continue after design approval). Provide the approved brief and say:

> Plan the implementation for this feature.

The agent reads the design brief and decomposes into xtask tasks following **type-first decomposition**:

1. **Types** — data structures, enums, error variants
2. **Errors** — error types for the component
3. **Traits** — interfaces the implementation must satisfy
4. **Implementation** — the actual logic
5. **Integration** — wiring components together

For each task, the agent fills the full schema (see `docs/plans/tasks.schema.json`) including the `smart` criteria object.

The agent also writes test files that serve as the spec for each task.

### Self-review before presenting

The agent checks its own work before presenting to the human:

- **Spec coverage:** every requirement in the design brief maps to a task
- **Placeholder scan:** no TBD/TODO in task definitions or test files
- **Type consistency:** interface contracts across tasks use consistent names/signatures
- **Test isolation:** each test file compiles independently of unimplemented tasks

### Human review gate — task definitions and tests

**This is the most critical review in the entire workflow.** Task definitions and tests receive more scrutiny than implementation code reviews, because:

- **Tasks define scope** — a badly scoped task leads to wasted agent work or wrong abstractions
- **Tests define correctness** — if the tests are wrong, a passing implementation is wrong
- **Interface contracts lock in design** — once the agent implements to a contract, changing it means redoing work
- **Everything downstream depends on this** — implementation and integration are mechanical given good tasks and tests

Review checklist:

| Check | What to look for |
|-------|-----------------|
| **Completeness** | Are all edge cases from `docs/test-strategy.md` scenario tables covered? |
| **Correctness** | Do test expectations match the spec in `docs/tech-strategy.md`? |
| **Interface contracts** | Are the Rust signatures right? Do types exist or need to be created? Do they fit the zero-copy discipline (borrowed refs, interned IDs, arena allocation)? |
| **Dependency order** | Does `depends_on` accurately reflect what must exist before this task? |
| **Context sufficiency** | Can someone implement this task from `context_files` alone, without guessing? |
| **Atomicity** | Is each task exactly one testable artifact? Could it be split further? Should it be? |
| **Test isolation** | Does each test file compile independently of unimplemented tasks? |
| **SMART criteria** | Specific files, measurable via verify, actionable from context, relevant to downstream, single-session scope? |

Revise as many times as needed. **Do not proceed until task definitions and tests are right.** It is cheaper to iterate here than to fix bad implementations later.

---

## Phase 3 — Implementation (agent, subagent-driven)

**Context boundary: discard the planning session.** Start a new Claude Code session. The planning context is intentionally thrown away so the agent approaches implementation fresh, guided only by:

- `CLAUDE.md` — project-level agent context
- `docs/plans/todo/<plan-name>.json` — the reviewed task definitions
- Test files — the reviewed specs

This separation matters because:
- The planning session may have explored dead ends, alternatives, and design rationale that would distract from implementation
- The agent should implement to the contract, not to half-remembered planning discussions
- A fresh session tests that the task definitions are truly self-contained

### Worktree isolation

The agent uses the **using-git-worktrees** superpowers skill to create an isolated workspace on a feature branch. This keeps the main worktree clean and allows parallel work.

### Subagent-driven execution

The agent uses the **subagent-driven-development** superpowers skill. The orchestrator reads the plan and dispatches fresh subagents per task:

**Per-task loop:**

1. Orchestrator dispatches an **implementer subagent** with: task JSON, test file content, context file content (plus cross-task notes if prior tasks affected this task's files)
2. Subagent runs:
   - `cargo xtask task start --plan <name> <TASK-ID>`
   - `cargo xtask verify --filter <test_filter>` — confirm RED
   - Implement deliverables
   - `cargo xtask verify --filter <test_filter>` — confirm GREEN
   - Blast radius analysis: `cargo run --bin soll -- affected --changed <files>`
   - Scoped verification: `cargo fmt --check` + `cargo clippy --workspace --all-targets -- -D warnings` (full) + `cargo nextest run -p <affected-crates>` (scoped)
   - Check for TODO/FIXME/HACK/XXX in created/modified files
   - Commit (report includes blast radius: affected file count, crate list)
3. Orchestrator passes affected set to **spec reviewer subagent** — checks implementation against task objective, interface contract, deliverables, and blast radius scope
4. If issues: implementer fixes, re-review
5. Orchestrator passes affected set to **code quality reviewer subagent** — checks Rust conventions (docblocks, borrowing over cloning, error handling) plus coupling analysis via `soll inspect`
6. If issues: implementer fixes, re-review
7. Orchestrator notes affected set for cross-task awareness
8. Orchestrator runs `cargo xtask task done --plan <name> <TASK-ID>`

The `tdd-guard` hooks enforce the red-green-refactor cycle inside subagents.

### Debugging

When tests fail unexpectedly or a subagent reports BLOCKED, the orchestrator uses the **systematic-debugging** superpowers skill: root cause investigation before attempting any fix.

---

## Phase 4 — Completion

### Post-plan verification

When the last task is marked done, `cargo xtask task done` reports `"archived": true`. Run:

```bash
cargo xtask verify --post-plan
```

Never include `--mutants`, regardless of `mutants_due` output.

**Post-plan** adds OSS integration tests (`cargo nextest run -p integration-tests --run-ignored=all`).

Only report "plan complete" after post-plan verification passes.

### Structured finish

The agent uses the **finishing-a-development-branch** superpowers skill, which presents 4 options:

1. Merge back to base branch locally
2. Push and create a Pull Request
3. Keep the branch as-is (handle later)
4. Discard this work

### Landing changes on main worktree

After Option 1 (merge) or Option 2 (PR merged):

1. Switch back to the main worktree (original working directory)
2. `git pull` to pick up merged changes
3. `cargo xtask verify` — full pipeline on main worktree to confirm clean merge
4. Clean up worktree (`git worktree remove`)
5. Confirm to the user: branch name, commit(s) landed, verify status

**Option 3 (keep branch):** Skip landing. Remind user the worktree location and that work is pending.

**Option 4 (discard):** Skip verify. Confirm worktree removal only.

Work isn't "done" until it's on the main branch in the main worktree and passing.

---

## Implementation review

After the agent completes a plan, review:

```bash
git diff
```

What to look for:

- **Correctness beyond tests** — obvious gaps the tests missed
- **Code quality** — zero-copy discipline, arenas, interned strings
- **No unnecessary additions** — exactly what's needed, nothing more
- **Error handling** — errors carry file path + span per `docs/tech-strategy.md`

This review is lighter than the task/test review because:
1. The tests already define correctness
2. The two-stage subagent review (spec + quality) catches most quality issues automatically

If something is wrong:

1. Write additional failing tests that expose the issue
2. Hand back to the agent — the failing tests tell it exactly what to fix

---

## Iteration

Once a plan passes review:

1. Commit the changes (if not already committed by subagents)
2. Continue to the next feature

If new tasks are needed:

1. Start a new design session (Phase 1) for the additional scope
2. Review new brief, then plan, then tasks and tests
3. Discard context, resume implementation (Phase 3)

---

## Batching

For independent tasks (no dependencies between them):

- Plan and review all their tasks/tests in one planning session
- Hand off to the agent: "Implement all pending tasks in plan N"
- The subagent-driven orchestrator works through them in dependency order

For dependent chains, one-at-a-time gives review checkpoints between steps.

---

## When to intervene

Return to design (Phase 1) or planning (Phase 2) when:

- **Design decisions surface** — the task requires choices not in the interface contract
- **Tests are insufficient** — an important case was missed
- **Agent is stuck** — after systematic debugging fails, usually means the contract or test expectations need adjustment
- **Integration mismatches** — wiring components reveals interface problems

---

## Anti-patterns

| Anti-pattern | Why it's bad | Do this instead |
|---|---|---|
| Skipping task/test review | Wrong spec → wrong implementation | Review tasks and tests more carefully than code |
| Reusing planning session for implementation | Stale context, agent takes shortcuts | Always start a fresh session |
| Vague `interface_contract` | Agent makes design decisions you didn't intend | Exact signatures with concrete types |
| Fixing agent code by hand | Next session won't know your constraints | Write a failing test, let the agent fix it |
| Giant tasks | Agent loses context, hard to verify | One task = one testable artifact |
| Editing plan JSON status by hand | Timestamps and tracking become unreliable | Use `cargo xtask task start/done` |
| Rubber-stamping tests | Tests ARE the spec — wrong tests = wrong code | Treat test review as the primary quality gate |
| Skipping subagent review | Quality issues compound across tasks | Always run spec + quality review per task |
| Proceeding with unfixed review issues | Technical debt from the start | Review loop until approved |
| Guessing at fixes when stuck | Random fixes waste time, create new bugs | Use systematic-debugging skill |

---

## Summary

```
Phase 1 (brainstorming):      Idea → structured design brief → HUMAN REVIEW
Phase 2 (xtask planning):     Brief → xtask plan + test files → HUMAN REVIEW
                               ── context discarded ──
Phase 3 (subagent-driven):    Worktree → per-task subagent → two-stage review → xtask task done
Phase 4 (completion):         Post-plan verify → finish branch → land on main worktree
```

The human's leverage is in **defining what correct looks like** — reviewing and approving design briefs, task definitions, interface contracts, and tests. The agent's leverage is in **producing correct implementations fast** under the constraint of those reviewed specs, with subagent isolation and automated review gates. The hard context boundaries between phases ensure the specs are truly self-contained.

Superpowers skills drive the process. Xtask tracks the state. TDD-guard enforces discipline. Human reviews remain the quality gate.
