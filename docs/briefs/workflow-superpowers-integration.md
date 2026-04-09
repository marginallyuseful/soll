# Workflow + Superpowers Integration Design

> Adapt the FileScope 3-phase developer workflow to use superpowers skills as a process layer, with `cargo xtask plan/task` remaining the source of truth for plan and task management.

## Approach

**Pipeline wrapper:** Superpowers skills drive phase transitions and add process discipline (structured brainstorming, subagent isolation, two-stage review, structured completion). The xtask plan/task system remains the authoritative state tracker. No competing plan artifacts are created.

## Phase 1: Design (brainstorming skill)

**Replaces:** Human manually writing a feature brief.

**Process:** The developer provides an idea (can be rough — "add PHP support" is sufficient). The **brainstorming** skill drives the rest:

1. Agent explores project context (reads `concept.md`, `tech-strategy.md`, `test-strategy.md`, recent commits)
2. Asks clarifying questions one at a time — drawing from the existing questionnaire topics in `guided-feature-flow.md`:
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
7. Human reviews written brief

**Output:** Design brief. This is the input to Phase 2.

**What stays:** The developer still needs domain knowledge. The questionnaire topics from `guided-feature-flow.md` remain the question bank.

## Phase 2: Planning (xtask plans, informed by spec)

**Same output format as today.** The agent reads the design brief and decomposes into xtask tasks.

**Improvements over current workflow:**

1. **Spec as structured input.** The design brief from Phase 1 replaces the ad-hoc brief. Decomposition follows the existing type-first order: types, errors, traits, implementation, integration.

2. **Self-review before human review.** After proposing tasks + test files, the agent checks:
   - **Spec coverage:** Every requirement in the design brief maps to a task
   - **Placeholder scan:** No TBD/TODO in task definitions or test files
   - **Type consistency:** Interface contracts across tasks use consistent names and signatures
   - **Test isolation:** Each test file compiles independently of unimplemented tasks

**Unchanged:**
- `cargo xtask plan create --name <name>` creates the plan
- Task JSON schema with SMART criteria, `plans/todo/<name>.json`
- Test files written as specs
- Type-first decomposition order
- Full human review gate with existing checklist (completeness, correctness, interface contracts, dependency order, context sufficiency, atomicity, test isolation, SMART)

**Transition:** After human approves, context is discarded (existing boundary preserved). Implementation starts in a new session.

## Phase 3: Implementation (subagent-driven with xtask backbone)

The orchestrator session uses **subagent-driven-development** with **worktree isolation**.

### Setup

1. **using-git-worktrees** creates an isolated workspace on a feature branch
2. Orchestrator reads the plan (`plans/todo/<name>.json`), extracts all tasks

### Per-task loop

1. Orchestrator dispatches an **implementer subagent** with: task JSON, test file content, context file content
2. Subagent runs:
   - `cargo xtask task start --plan <name> <TASK-ID>`
   - `cargo xtask verify --filter <test_filter>` — confirm RED
   - Implements deliverables
   - `cargo xtask verify --filter <test_filter>` — confirm GREEN
   - `cargo xtask verify` — full pipeline
   - Checks for TODO/FIXME/HACK/XXX in created/modified files
   - Commits
3. Orchestrator dispatches **spec reviewer subagent** — checks implementation against task objective, interface contract, and deliverables
4. If issues: implementer fixes, re-review
5. Orchestrator dispatches **code quality reviewer subagent** — checks Rust conventions (inline docblocks, borrowing over cloning, error handling)
6. If issues: implementer fixes, re-review
7. Orchestrator runs `cargo xtask task done --plan <name> <TASK-ID>`

### What stays

- `cargo xtask task next/start/done` drives task progression
- `cargo xtask verify` is the verification command
- `tdd-guard` hooks enforce TDD inside subagents
- TODO/FIXME check before marking done
- Type-first dependency ordering

### What changes

- Worktree isolation instead of just "fresh session"
- Subagent-per-task: fresh context, no pollution between tasks
- Two-stage review (spec + quality) after each task, automated
- Orchestrator preserves context for coordination

### Human review

The subagent reviews are additive. The human can still review between tasks — the automated gates catch issues before the human sees the code, not instead of human review.

## Phase 4: Completion

### Post-plan verification

When `cargo xtask task done` reports `"archived": true`, run:

```bash
cargo xtask verify --post-plan
```

Never include `--mutants`, regardless of `mutants_due` output.

### Structured finish

After post-plan verification passes, **finishing-a-development-branch** presents 4 options:

1. Merge back to base branch locally
2. Push and create a Pull Request
3. Keep the branch as-is
4. Discard this work

### Landing changes on main worktree

After Option 1 (merge) or Option 2 (PR merged):

1. Switch back to the main worktree (original working directory)
2. `git pull` to pick up merged changes
3. `cargo xtask verify` — full pipeline on main worktree to confirm clean merge
4. Clean up worktree (`git worktree remove`) if one was used
5. Confirm to the user: branch name, commit(s) landed, verify status

**Option 3 (keep branch):** Skip landing. Remind user the worktree location and that work is pending.

**Option 4 (discard):** Skip verify. Confirm worktree removal only.

**Why this matters:** Work isn't done until it's on the main branch in the main worktree and passing. Without this step, it's possible to finish in a worktree, clean up, and miss merge conflicts or breakage.

## Cross-cutting: Debugging

**systematic-debugging** is the process to follow when tests fail unexpectedly or the agent gets stuck during implementation. Not a phase — a fallback.

Process: root cause investigation (read errors, reproduce, check recent changes, trace data flow) before attempting any fix. No "quick fix and see" — find the cause first.

Referenced in the implementation phase: when a subagent reports BLOCKED or repeated test failures, the orchestrator escalates to systematic debugging before retrying.

## Cross-cutting: Code Review

**requesting-code-review / receiving-code-review:** Available for the human review gate (Phase 2) and post-implementation review. Optional — the two-stage subagent review during Phase 3 handles most quality checks automatically.

**verification-before-completion:** Guard before any "done" claim. Aligns with the existing TODO/FIXME check and `cargo xtask verify` requirement. No success claims without evidence.

## Summary

```
Phase 1 (brainstorming):      Idea → structured design brief
Phase 2 (xtask planning):     Brief → xtask plan + test files → HUMAN REVIEW
                               ── context discarded ──
Phase 3 (subagent-driven):    Worktree → per-task subagent → two-stage review → xtask task done
Phase 4 (completion):         Post-plan verify → finish branch → land on main worktree
Cross-cutting:                 systematic-debugging (when stuck), code review (optional)
```

Superpowers skills drive the process. Xtask tracks the state. TDD-guard enforces discipline. Human reviews remain the quality gate.
