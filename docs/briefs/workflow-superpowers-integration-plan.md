# Workflow + Superpowers Integration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Update FileScope's workflow documentation to integrate superpowers skills as a process layer on top of the existing xtask plan/task system.

**Architecture:** Three files need updating: `CLAUDE.md` (agent instructions), `docs/dev-workflow.md` (human-facing workflow), and `docs/guided-feature-flow.md` (feature flow guide). All changes are documentation — no Rust code, no tests. The xtask plan/task system is unchanged.

**Tech Stack:** Markdown documentation

---

### Task 1: Update CLAUDE.md workflow sections

**Files:**
- Modify: `CLAUDE.md:27-28` (Key docs reference)
- Modify: `CLAUDE.md:85-118` (Workflow sections)

- [ ] **Step 1: Update Key docs reference**

Change line 28 from:
```markdown
- `docs/dev-workflow.md` — 3-phase workflow: scope → plan → implement
```
to:
```markdown
- `docs/dev-workflow.md` — 4-phase workflow: design → plan → implement → complete
```

- [ ] **Step 2: Replace "Workflow: Planning session (Phase 2)" section**

Replace lines 85-97 with:

```markdown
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
```

- [ ] **Step 3: Replace "Workflow: Implementation session (Phase 3)" section**

Replace lines 99-118 with:

```markdown
## Workflow: Implementation session (Phase 3)

Context boundary: discard the planning session. Start fresh.

Use the **subagent-driven-development** superpowers skill with **using-git-worktrees** for isolation:

### Setup

1. Create an isolated workspace on a feature branch (using-git-worktrees skill)
2. Read the plan (`plans/todo/<plan-name>.json`), extract all tasks

### Per-task loop

1. Dispatch an **implementer subagent** with: task JSON, test file content, context file content
2. Subagent runs:
   - `cargo xtask task start --plan <name> <TASK-ID>`
   - `cargo xtask verify --filter <test_filter>` — confirm RED (tests fail)
   - Implement the deliverables
   - `cargo xtask verify --filter <test_filter>` — confirm GREEN (tests pass)
   - `cargo xtask verify` — full pipeline passes
   - Check all created/modified files for `TODO`, `FIXME`, `HACK`, `XXX` — if any exist, the task is **not done**
   - Commit
3. Dispatch **spec reviewer subagent** — checks implementation against task objective, interface contract, and deliverables
4. If issues: implementer fixes, re-review
5. Dispatch **code quality reviewer subagent** — checks Rust conventions (docblocks, borrowing over cloning, error handling)
6. If issues: implementer fixes, re-review
7. `cargo xtask task done --plan <name> <TASK-ID>`

### Debugging

When tests fail unexpectedly or a subagent is stuck, use the **systematic-debugging** superpowers skill. Find root cause before attempting fixes.

### Post-plan verification

- When `cargo xtask task done` reports `"archived": true`, run `cargo xtask verify --post-plan` (never include `--mutants`, regardless of `mutants_due`)
- Only report "plan complete" after post-plan verification passes

### Completion

After post-plan verification passes, use the **finishing-a-development-branch** superpowers skill:

1. Present options: merge locally, create PR, keep branch, discard
2. After merge or PR merge: switch to main worktree, `git pull`, `cargo xtask verify` on main worktree
3. Clean up worktree
4. Confirm to user: branch name, commit(s) landed, verify status
```

- [ ] **Step 4: Verify CLAUDE.md reads correctly**

Read the full file and check for internal consistency — no dangling references, no contradictions between sections.

- [ ] **Step 5: Commit**

```bash
git add CLAUDE.md
git commit -m "docs: update CLAUDE.md workflow to integrate superpowers skills"
```

---

### Task 2: Update dev-workflow.md

**Files:**
- Modify: `docs/dev-workflow.md` (full rewrite of workflow phases)

- [ ] **Step 1: Rewrite the workflow overview and Phase 1**

Replace the "Workflow overview" section diagram and Phase 1 to reflect the new 4-phase pipeline where Phase 1 is now brainstorming-driven design instead of manual brief writing.

The overview diagram becomes:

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

Phase 1 becomes "Design session" driven by brainstorming skill. The old "Define feature scope" manual step is replaced.

- [ ] **Step 2: Update Phase 2 — Planning**

Update to reference the design brief as input (instead of ad-hoc brief). Add the self-review checklist (spec coverage, placeholder scan, type consistency, test isolation) that the agent performs before presenting to the human. Human review gate stays unchanged.

- [ ] **Step 3: Update Phase 3 — Implementation**

Replace the single-session TDD loop with the subagent-driven-development approach:
- Worktree setup via using-git-worktrees skill
- Per-task: implementer subagent → spec reviewer → code quality reviewer
- xtask commands remain the verification backbone
- tdd-guard hooks enforce TDD inside subagents
- systematic-debugging skill when stuck

- [ ] **Step 4: Add Phase 4 — Completion**

New section covering:
- Post-plan verification (`cargo xtask verify --post-plan`, never `--mutants`)
- finishing-a-development-branch skill (4 options)
- Landing changes on main worktree (switch back, pull, verify, cleanup)
- Why this matters (work isn't done until on main and passing)

- [ ] **Step 5: Update supporting sections**

Update "Implementation review", "Iteration", "Batching", "When to intervene", "Anti-patterns", and "Summary" sections to reference the new workflow shape:
- Implementation review is now lighter (two-stage subagent review catches most issues)
- Add systematic-debugging reference to "When to intervene"
- Update anti-patterns table (add: skipping subagent review, proceeding with unfixed review issues)
- Update summary to show 4 phases

- [ ] **Step 6: Verify dev-workflow.md reads correctly**

Read the full file and check for internal consistency.

- [ ] **Step 7: Commit**

```bash
git add docs/dev-workflow.md
git commit -m "docs: update dev-workflow.md with superpowers-integrated 4-phase workflow"
```

---

### Task 3: Update guided-feature-flow.md

**Files:**
- Modify: `docs/guided-feature-flow.md`

- [ ] **Step 1: Update Phase 1 to reference brainstorming skill**

Replace the manual "Prep checklist" and "Feature brief template" with:
- The developer provides an idea (can be rough)
- The brainstorming skill drives the structured exploration
- Keep the questionnaire table as the agent's question bank (it's still useful)
- Output is a design brief in `docs/briefs/<name>.md`

- [ ] **Step 2: Update Phase 2 to reference design brief as input**

Change "Provide your feature brief and say: Plan the implementation" to reference the design brief from Phase 1. Add the self-review checklist.

- [ ] **Step 3: Update context boundary and Phase 3**

Update to reference worktree isolation and subagent-driven implementation. Keep the core message (context is discarded, implementation starts fresh) but add the new execution model.

- [ ] **Step 4: Add Phase 4 section**

Add completion phase: post-plan verify → finish branch → land on main worktree.

- [ ] **Step 5: Verify guided-feature-flow.md reads correctly**

Read the full file and check for internal consistency.

- [ ] **Step 6: Commit**

```bash
git add docs/guided-feature-flow.md
git commit -m "docs: update guided-feature-flow.md with superpowers-integrated workflow"
```
