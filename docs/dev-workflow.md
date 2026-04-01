# FileScope — Developer Workflow

How a human developer approaches feature work in this repo, leveraging the AI agent (Claude Code) setup.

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

### tdd-guard hook setup

The `.claude/hooks.json` file is checked into the repo and configures Claude Code to enforce TDD via `tdd-guard`. It intercepts `Write|Edit|MultiEdit|TodoWrite` operations and validates TDD adherence. No manual setup needed — the hooks file is project-level and activates automatically.

After setup: `cargo build` must succeed.

---

## Workflow overview

```
Human                              AI Agent (Claude Code)
─────                              ─────────────────────

1. Define feature scope
   (brief, affected components)

2. Planning session ──────────►  3. Agent proposes tasks + tests
   (questionnaire flow)              (tasks.json entries, test files)

◄──────────────────────────────  4. Agent presents plan

5. REVIEW task definitions
   and tests (gate)

6. Approve / revise ──────────►  7. Agent starts fresh session
   (context discarded)               (reads tasks.json + test files)
                                  8. TDD loop per task
                                  9. Mark task done

◄──────────────────────────────  10. Report back

11. Review implementation
12. Iterate or approve
```

Three distinct phases. Two hard boundaries where context is discarded.

---

## Phase 1 — Define feature scope (human)

Read the relevant docs:

- `docs/concept.md` — constraints, guarantees, design decisions
- `docs/tech-strategy.md` — component architecture, API surfaces
- `docs/test-strategy.md` — test layers, verification pipeline, component scenarios

Write a short feature brief. Identify which components are affected. Example:

> "Add support for tsconfig `paths` alias resolution in the resolver. This affects the Resolver component and requires new fixture files for testing."

This brief is the input to the planning session.

---

## Phase 2 — Planning session (agent, closely reviewed by human)

Start a Claude Code session dedicated to planning. The agent:

1. Reads the feature brief and relevant docs
2. Asks clarifying questions (questionnaire flow)
3. Proposes task decomposition in `plans/todo/<plan-name>.json` format
4. Writes test files for each task

The agent follows the **type-first decomposition** order:

1. **Types** — data structures, enums, error variants
2. **Errors** — error types for the component
3. **Traits** — interfaces the implementation must satisfy
4. **Implementation** — the actual logic
5. **Integration** — wiring components together

For each task, the agent fills in the full schema:

```json
{
  "id": "RESOLVER-010",
  "title": "Implement tsconfig paths resolution",
  "status": "pending",
  "depends_on": ["RESOLVER-005", "RESOLVER-006"],
  "blocked_by": [],
  "objective": "Resolve import specifiers that match tsconfig paths patterns to their mapped filesystem locations",
  "context_files": [
    "src/resolver/types.rs",
    "src/resolver/tsconfig.rs",
    "docs/tech-strategy.md#resolver"
  ],
  "interface_contract": "pub fn resolve_paths(specifier: &str, paths: &TsconfigPaths, base_url: &Path) -> Option<ResolvedPath>",
  "test_file": "src/resolver/tests/tsconfig_paths.rs",
  "test_filter": "resolver::tests::tsconfig_paths",
  "verify_command": "cargo xtask verify --filter resolver::tests::tsconfig_paths",
  "deliverables": ["src/resolver/tsconfig_paths.rs"],
  "notes": "Must handle wildcard patterns like @/* -> src/*. See TS docs on path mapping.",
  "assignee": null,
  "started_at": null,
  "completed_at": null
}
```

The agent also writes test files that serve as the spec:

```rust
#[cfg(test)]
mod tsconfig_paths {
    use super::*;

    #[test]
    fn resolves_exact_path_alias() {
        let paths = TsconfigPaths::from([("@utils", vec!["src/utils"])]);
        let result = resolve_paths("@utils", &paths, Path::new("/project"));
        assert_eq!(result, Some(ResolvedPath::new("/project/src/utils")));
    }

    #[test]
    fn resolves_wildcard_path_alias() {
        let paths = TsconfigPaths::from([("@/*", vec!["src/*"])]);
        let result = resolve_paths("@/components/Button", &paths, Path::new("/project"));
        assert_eq!(result, Some(ResolvedPath::new("/project/src/components/Button")));
    }

    // ... edge cases from test-strategy.md scenario tables
}
```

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

## Phase 3 — Implementation (agent, fresh session)

**Context boundary: discard the planning session.** Start a new Claude Code session. The planning context is intentionally thrown away so the agent approaches implementation fresh, guided only by:

- `CLAUDE.md` — project-level agent context
- `plans/todo/<plan-name>.json` — the reviewed task definitions
- Test files — the reviewed specs

This separation matters because:
- The planning session may have explored dead ends, alternatives, and design rationale that would distract from implementation
- The agent should implement to the contract, not to half-remembered planning discussions
- A fresh session tests that the task definitions are truly self-contained

The agent workflow:

```
you: Implement the next pending task.
```

The agent will:

1. `cargo xtask task next` — select first pending task with all deps done
2. Read `context_files` and `test_file`
3. `cargo xtask verify --filter <test_filter>` — confirm RED
4. Implement deliverables
5. `cargo xtask verify --filter <test_filter>` — confirm GREEN
6. `cargo xtask verify` — full pipeline passes
7. `cargo xtask task done <id>`

The `tdd-guard` hooks enforce the red-green-refactor cycle — the agent cannot skip steps.

---

## Post-plan verification

When the last task in a plan is marked done, `cargo xtask task done` reports `"archived": true` and includes a `post_plan_verification` block. Run the command from `post_plan_verification.command`:

```bash
# Standard post-plan (OSS integration tests only)
cargo xtask verify --post-plan

# When mutants_due is true (every 5th plan)
cargo xtask verify --post-plan --mutants
```

**Post-plan** adds OSS integration tests (`cargo nextest run -p integration-tests --run-ignored=all`).

**Mutation testing** runs every 5th archived plan. A watermark timestamp in `plans/.mutants-watermark` records the last successful run. Plans archived after the watermark are "untested" — the done confirmation lists them by name. When `--mutants` completes successfully, the watermark is stamped to the current time.

### Mutant-fixing loop

If surviving mutants are found:

1. Add killing tests or document equivalence (if the mutant is genuinely equivalent)
2. Re-run `cargo xtask verify --post-plan --mutants`
3. Repeat until clean

Only report "plan complete" after post-plan verification passes. This step happens before the agent reports completion to the human.

---

## Implementation review

After the agent completes a task (or a batch), review:

```bash
git diff
```

What to look for:

- **Correctness beyond tests** — obvious gaps the tests missed
- **Code quality** — zero-copy discipline, arenas, interned strings
- **No unnecessary additions** — exactly what's needed, nothing more
- **Error handling** — errors carry file path + span per `docs/tech-strategy.md`

This review is lighter than the task/test review because the tests already define correctness. You're checking for quality and convention adherence.

If something is wrong:

1. Write additional failing tests that expose the issue
2. Hand back to the agent — the failing tests tell it exactly what to fix

---

## Iteration

Once a task passes review:

1. Commit the changes
2. `cargo xtask task next` for the next unblocked task
3. Continue implementation phase

If new tasks are needed:

1. Start a new planning session (Phase 2) for the additional scope
2. Review new tasks and tests
3. Discard context, resume implementation (Phase 3)

---

## Batching

For independent tasks (no dependencies between them):

- Plan and review all their tasks/tests in one planning session
- Hand off to the agent: "Implement all pending tasks in phase N"
- The agent works through them in dependency order

For dependent chains, one-at-a-time gives review checkpoints between steps.

---

## When to intervene

Return to planning (Phase 2) when:

- **Design decisions surface** — the task requires choices not in the interface contract
- **Tests are insufficient** — an important case was missed
- **Agent is stuck** — usually means the contract or test expectations need adjustment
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
| Editing `tasks.json` status by hand | Timestamps and tracking become unreliable | Use `cargo xtask task start/done` |
| Rubber-stamping tests | Tests ARE the spec — wrong tests = wrong code | Treat test review as the primary quality gate |

---

## Summary

```
Phase 1 (human):         Define scope
Phase 2 (agent+human):   Plan tasks + write tests → RIGOROUS HUMAN REVIEW
                          ── context discarded ──
Phase 3 (agent):          Implement to spec → lighter human review
```

The human's leverage is in **defining what correct looks like** — reviewing and approving task definitions, interface contracts, and tests. The agent's leverage is in **producing correct implementations fast** under the constraint of those reviewed specs. The hard context boundary between planning and implementation ensures the specs are truly self-contained.
