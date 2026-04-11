# Blast Radius Analysis — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Integrate `filescope affected` and `filescope inspect` into the subagent-driven development workflow so agents understand the blast radius of their changes, scope verification to affected crates, and catch unintended coupling.

**Architecture:** Pure documentation changes across 6 files. The implementer prompt gains a blast radius step that replaces full `cargo xtask verify`. The orchestrator passes affected sets to reviewers. Reviewers use the affected set for scope validation and coupling analysis.

**Tech Stack:** Markdown (workflow docs, skill templates), `cargo run --bin filescope` CLI

---

### Task 1: CLAUDE.md — Add blast radius analysis reference section

**Files:**
- Modify: `CLAUDE.md:54-64` (insert after Verification section, before TDD Guard)

- [ ] **Step 1: Add the blast radius section to CLAUDE.md**

Insert the following section between `## Verification` and `## TDD Guard`:

```markdown
## Blast radius analysis

Dog-food `filescope` on this repo's own import graph to scope verification and understand change impact.

```bash
# Affected files (transitive dependents of changed files)
cargo run --bin filescope -- affected --changed <files...>

# Single file edges (forward imports + reverse importedBy)
cargo run --bin filescope -- inspect <file>
```

The `affected` command returns JSON: `data.files` (affected paths), `data.changedFiles`, `data.nodeCount`, `data.edgeCount`. Derive affected crates from paths (e.g., `crates/resolver/src/foo.rs` → `filescope-resolver` crate).

Used by implementer subagents for scoped verification and by reviewers for scope/coupling checks. See the subagent-driven-development skill for details.
```

- [ ] **Step 2: Verify the edit**

Read `CLAUDE.md` and confirm the new section appears between Verification and TDD Guard, with no broken formatting.

- [ ] **Step 3: Commit**

```bash
git add CLAUDE.md
git commit -m "docs(CLAUDE): add blast radius analysis reference section"
```

---

### Task 2: Implementer prompt — blast radius step and scoped verification

**Files:**
- Modify: `.claude/skills/subagent-driven-development/implementer-prompt.md`

- [ ] **Step 1: Replace the verification step in "Your Job" section**

Change the current step list:

```
    Once you're clear on requirements:
    1. Implement exactly what the task specifies
    2. Write tests (following TDD if task says to)
    3. Verify implementation works
    4. Commit your work
    5. Self-review (see below)
    6. Report back
```

To:

```
    Once you're clear on requirements:
    1. Implement exactly what the task specifies
    2. Write tests (following TDD if task says to)
    3. Verify implementation works (task-specific filter)
    4. Run blast radius analysis (see below)
    5. Run scoped verification (see below)
    6. Check all created/modified files for TODO, FIXME, HACK, XXX — if any exist, you are not done
    7. Commit your work
    8. Self-review (see below)
    9. Report back
```

- [ ] **Step 2: Add blast radius analysis section**

Insert the following section after the "When to Escalate" section and before "Before Reporting Back: Self-Review":

```markdown
    ## Blast Radius Analysis

    After your implementation passes task-specific tests, analyse the blast radius
    of your changes before running scoped verification:

    1. Get changed files: `git diff --name-only HEAD`
    2. Run: `cargo run --bin filescope -- affected --changed <files...>`
    3. Parse the JSON output: note `data.files` (affected paths) and derive affected
       crates from the paths (e.g., `crates/resolver/src/foo.rs` → `filescope-resolver`)

    ## Scoped Verification

    Use the blast radius to scope your verification run. This replaces the full
    `cargo xtask verify` pipeline:

    1. `cargo fmt --check` (full workspace — fast, always run full)
    2. `cargo clippy -- -D warnings` (full workspace)
    3. `cargo nextest run -p <crate1> -p <crate2> ...` (scoped to affected crates only)

    If the affected command fails or returns errors, fall back to `cargo xtask verify`
    (full pipeline).
```

- [ ] **Step 3: Update the report format**

Change the current report section:

```
    When done, report:
    - **Status:** DONE | DONE_WITH_CONCERNS | NEEDS_ADVICE | NEEDS_CONTEXT | BLOCKED
    - What you implemented (or what you attempted, if stuck)
    - What you tested and test results
    - Files changed
    - Self-review findings (if any)
    - Any issues or concerns
```

To:

```
    When done, report:
    - **Status:** DONE | DONE_WITH_CONCERNS | NEEDS_ADVICE | NEEDS_CONTEXT | BLOCKED
    - What you implemented (or what you attempted, if stuck)
    - What you tested and test results
    - Files changed
    - **Blast radius:** affected file count, affected crate list, whether the radius
      was wider than expected given the task scope
    - Self-review findings (if any)
    - Any issues or concerns
```

- [ ] **Step 4: Verify the edit**

Read `.claude/skills/subagent-driven-development/implementer-prompt.md` and confirm:
- The "Your Job" steps include blast radius and scoped verification
- The blast radius and scoped verification sections appear between escalation and self-review
- The report format includes the blast radius field
- No broken markdown formatting in the template fence

- [ ] **Step 5: Commit**

```bash
git add .claude/skills/subagent-driven-development/implementer-prompt.md
git commit -m "docs(skills): add blast radius and scoped verification to implementer prompt"
```

---

### Task 3: Spec reviewer prompt — scope validation

**Files:**
- Modify: `.claude/skills/subagent-driven-development/spec-reviewer-prompt.md`

- [ ] **Step 1: Add affected set context block to the template**

After the existing `## What Implementer Claims They Built` section, add:

```markdown
    ## Blast Radius (from implementer report)

    [Paste the implementer's blast radius data: affected file count, affected crate
    list, and any notes about whether the radius was wider than expected]
```

- [ ] **Step 2: Add scope validation to the reviewer's checks**

After the existing "Misunderstandings" check section, add:

```markdown
    **Scope violations:**
    - Does the blast radius stay within the crates the task was expected to touch?
    - Are there affected files in unexpected crates? Is the transitive dependency
      justified or does it indicate accidental coupling?
    - Is the affected file count proportionate to the change size? A small change
      affecting many downstream files warrants scrutiny.
```

- [ ] **Step 3: Verify the edit**

Read `.claude/skills/subagent-driven-development/spec-reviewer-prompt.md` and confirm:
- The blast radius context block appears after "What Implementer Claims They Built"
- The scope validation check appears after "Misunderstandings"
- No broken markdown formatting in the template fence

- [ ] **Step 4: Commit**

```bash
git add .claude/skills/subagent-driven-development/spec-reviewer-prompt.md
git commit -m "docs(skills): add scope validation to spec reviewer prompt"
```

---

### Task 4: Code quality reviewer prompt — coupling analysis

**Files:**
- Modify: `.claude/skills/subagent-driven-development/code-quality-reviewer-prompt.md`

- [ ] **Step 1: Add coupling analysis to the reviewer's checks**

After the existing bullet about file sizes ("Did this implementation create new files..."), add:

```markdown
- **Coupling analysis via `filescope inspect`:** Run `cargo run --bin filescope -- inspect <file>`
  on files that were created or significantly modified:
  - `imports`: Is the file pulling in dependencies from unexpected crates?
    Are there imports that suggest the file is doing too much?
  - `importedBy`: Is the file being imported by an unexpected number of consumers?
    High fan-in on a newly created file might indicate a misplaced responsibility.
  - Flag new cross-crate coupling that was not present before the task.
```

- [ ] **Step 2: Verify the edit**

Read `.claude/skills/subagent-driven-development/code-quality-reviewer-prompt.md` and confirm:
- The coupling analysis bullet appears after the file sizes bullet
- No broken markdown formatting

- [ ] **Step 3: Commit**

```bash
git add .claude/skills/subagent-driven-development/code-quality-reviewer-prompt.md
git commit -m "docs(skills): add coupling analysis to code quality reviewer prompt"
```

---

### Task 5: SKILL.md — orchestrator process updates

**Files:**
- Modify: `.claude/skills/subagent-driven-development/SKILL.md`

- [ ] **Step 1: Update the process diagram**

In the `digraph process` block, update the spec reviewer dispatch node label from:

```
"Dispatch spec reviewer subagent (./spec-reviewer-prompt.md)" [shape=box];
```

To:

```
"Dispatch spec reviewer subagent with affected set (./spec-reviewer-prompt.md)" [shape=box];
```

And update the code quality reviewer dispatch node label from:

```
"Dispatch code quality reviewer subagent (./code-quality-reviewer-prompt.md)" [shape=box];
```

To:

```
"Dispatch code quality reviewer subagent with affected set (./code-quality-reviewer-prompt.md)" [shape=box];
```

Add a new node and edge between "Mark task complete in TodoWrite" and "More tasks remain?":

```
"Note affected set for cross-task awareness" [shape=box];
```

Wire it: `"Mark task complete in TodoWrite" -> "Note affected set for cross-task awareness"` and `"Note affected set for cross-task awareness" -> "More tasks remain?"`.

- [ ] **Step 2: Add cross-task awareness section**

After the "Handling Implementer Status" section and before "Prompt Templates", add:

```markdown
## Passing Affected Sets to Reviewers

When the implementer reports DONE or DONE_WITH_CONCERNS, their report includes a blast
radius section (affected file count, affected crate list). Pass this data to both reviewers:

- **Spec reviewer:** Include the blast radius as a context block so the reviewer can
  check whether the scope matches expectations.
- **Code quality reviewer:** Include the blast radius so the reviewer knows which crates
  are affected. The reviewer also runs `filescope inspect` independently on changed files.

## Cross-Task Awareness

After each task completes (reviews passed, task marked done), note the affected set from
the implementer's report.

Before dispatching the next task's implementer, check whether any of the next task's
context files or deliverable files appear in the previous task's affected set. If so,
include a note in the implementer's context:

> "Task N-1 changed files that affect your work area: [list]. Read these files fresh
> rather than relying on pre-provided content."

No additional filescope invocations needed — reuse the affected set from the implementer's report.
```

- [ ] **Step 3: Verify the edit**

Read `.claude/skills/subagent-driven-development/SKILL.md` and confirm:
- The diagram nodes mention affected sets
- The cross-task awareness node is wired correctly in the diagram
- The two new sections appear before "Prompt Templates"
- No broken markdown formatting

- [ ] **Step 4: Commit**

```bash
git add .claude/skills/subagent-driven-development/SKILL.md
git commit -m "docs(skills): add affected set passing and cross-task awareness to orchestrator"
```

---

### Task 6: dev-workflow.md — update per-task loop and scoped verification

**Files:**
- Modify: `docs/dev-workflow.md`

- [ ] **Step 1: Update the per-task loop in Phase 3**

Replace the current per-task loop (under "Subagent-driven execution"):

```markdown
1. Orchestrator dispatches an **implementer subagent** with: task JSON, test file content, context file content
2. Subagent runs:
   - `cargo xtask task start --plan <name> <TASK-ID>`
   - `cargo xtask verify --filter <test_filter>` — confirm RED
   - Implement deliverables
   - `cargo xtask verify --filter <test_filter>` — confirm GREEN
   - `cargo xtask verify` — full pipeline passes
   - Check for TODO/FIXME/HACK/XXX in created/modified files
   - Commit
3. Orchestrator dispatches **spec reviewer subagent** — checks implementation against task objective, interface contract, and deliverables
4. If issues: implementer fixes, re-review
5. Orchestrator dispatches **code quality reviewer subagent** — checks Rust conventions (docblocks, borrowing over cloning, error handling)
6. If issues: implementer fixes, re-review
7. Orchestrator runs `cargo xtask task done --plan <name> <TASK-ID>`
```

With:

```markdown
1. Orchestrator dispatches an **implementer subagent** with: task JSON, test file content, context file content (plus cross-task notes if prior tasks affected this task's files)
2. Subagent runs:
   - `cargo xtask task start --plan <name> <TASK-ID>`
   - `cargo xtask verify --filter <test_filter>` — confirm RED
   - Implement deliverables
   - `cargo xtask verify --filter <test_filter>` — confirm GREEN
   - Blast radius analysis: `cargo run --bin filescope -- affected --changed <files>`
   - Scoped verification: `cargo fmt --check` + `cargo clippy -- -D warnings` (full) + `cargo nextest run -p <affected-crates>` (scoped)
   - Check for TODO/FIXME/HACK/XXX in created/modified files
   - Commit (report includes blast radius: affected file count, crate list)
3. Orchestrator passes affected set to **spec reviewer subagent** — checks implementation against task objective, interface contract, deliverables, and blast radius scope
4. If issues: implementer fixes, re-review
5. Orchestrator passes affected set to **code quality reviewer subagent** — checks Rust conventions plus coupling analysis via `filescope inspect`
6. If issues: implementer fixes, re-review
7. Orchestrator notes affected set for cross-task awareness
8. Orchestrator runs `cargo xtask task done --plan <name> <TASK-ID>`
```

- [ ] **Step 2: Update the corresponding section in CLAUDE.md**

Replace the per-task loop in CLAUDE.md (under "### Per-task loop"):

```markdown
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
```

With:

```markdown
1. Dispatch an **implementer subagent** with: task JSON, test file content, context file content (plus cross-task notes if prior tasks affected this task's files)
2. Subagent runs:
   - `cargo xtask task start --plan <name> <TASK-ID>`
   - `cargo xtask verify --filter <test_filter>` — confirm RED (tests fail)
   - Implement the deliverables
   - `cargo xtask verify --filter <test_filter>` — confirm GREEN (tests pass)
   - Blast radius: `cargo run --bin filescope -- affected --changed <files>`
   - Scoped verify: `cargo fmt --check` + `cargo clippy -- -D warnings` (full) + `cargo nextest run -p <affected-crates>` (scoped)
   - Check all created/modified files for `TODO`, `FIXME`, `HACK`, `XXX` — if any exist, the task is **not done**
   - Commit (report includes blast radius: affected file count, crate list)
3. Dispatch **spec reviewer subagent** with affected set — checks implementation against task objective, interface contract, deliverables, and blast radius scope
4. If issues: implementer fixes, re-review
5. Dispatch **code quality reviewer subagent** with affected set — checks Rust conventions (docblocks, borrowing over cloning, error handling) plus coupling via `filescope inspect`
6. If issues: implementer fixes, re-review
7. Note affected set for cross-task awareness
8. `cargo xtask task done --plan <name> <TASK-ID>`
```

- [ ] **Step 3: Verify the edits**

Read both `docs/dev-workflow.md` and `CLAUDE.md` and confirm:
- The per-task loops match each other (same steps, same order)
- Blast radius and scoped verification replace the full `cargo xtask verify` step
- Cross-task awareness is step 7 in both
- No broken markdown formatting

- [ ] **Step 4: Commit**

```bash
git add docs/dev-workflow.md CLAUDE.md
git commit -m "docs: update per-task loop with blast radius and scoped verification"
```
