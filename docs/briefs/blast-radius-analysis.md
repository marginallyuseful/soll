# Blast Radius Analysis in Agent Workflows

Dog-food `filescope affected` and `filescope inspect` within the subagent-driven development workflow to understand the impact of changes, scope verification, and catch unintended coupling.

## Invocation

All subagents invoke filescope via `cargo run --bin filescope --` on the project's own Rust codebase. Two commands are used:

```bash
# Compute transitively affected files from a set of changed files
cargo run --bin filescope -- affected --changed <files...>

# Inspect a single file's forward and reverse import edges
cargo run --bin filescope -- inspect <file>
```

The `affected` command returns JSON with `data.files` (affected paths), `data.changedFiles`, `data.nodeCount`, and `data.edgeCount`. Affected crates are derived from file paths (e.g., `crates/resolver/src/foo.rs` maps to the `resolver` crate).

The `inspect` command returns JSON with `data.imports` (forward edges) and `data.importedBy` (reverse edges) for a single file, including edge kind and symbol names.

A reference section in CLAUDE.md documents these invocation patterns so all subagents have access.

## Implementer: blast radius and scoped verification

After implementation and before committing, the implementer adds a blast radius analysis step between self-review and reporting:

1. Get changed files via `git diff --name-only HEAD`.
2. Run `cargo run --bin filescope -- affected --changed <files...>`.
3. Extract affected crates from the file paths in `data.files`.
4. **Scoped verification:** Run `cargo fmt --check` and `cargo clippy -- -D warnings` on the full workspace (fast enough to always run full), then `cargo nextest run -p <crate1> -p <crate2> ...` scoped to affected crates only.
5. Include in the status report: affected file count, affected crate list, and whether the blast radius was wider than expected.

This replaces the current full `cargo xtask verify` step. The task-specific `cargo xtask verify --filter <test_filter>` for red/green TDD cycle remains unchanged.

## Spec reviewer: scope validation

The orchestrator passes the implementer's reported affected set (file count, crate list, affected file paths) to the spec reviewer as a context block.

The spec reviewer adds a scope check alongside the existing completeness/extras/misunderstanding checks:

- Does the blast radius stay within the crates the task was expected to touch?
- Are there affected files in unexpected crates? If so, is the transitive dependency justified or does it indicate accidental coupling?
- Is the affected file count proportionate to the change size? A small change affecting many files warrants scrutiny.

Scope violations are reported as issues in the same format as existing findings.

## Code quality reviewer: coupling analysis

The orchestrator passes the affected set to the code quality reviewer. The reviewer also runs `filescope inspect` on files that were created or significantly modified:

- `imports`: Is the file pulling in dependencies from unexpected crates? Are there imports that suggest the file is doing too much?
- `importedBy`: Is the file being imported by an unexpected number of consumers? High fan-in on a newly created file might indicate a misplaced responsibility.
- Flag new cross-crate coupling that was not present before the task.

This supplements the existing quality checks (docblocks, borrowing, error handling).

## Orchestrator: cross-task awareness

After each task completes (implementer done, reviews passed), the orchestrator notes the affected set from the implementer's report.

Before dispatching the next task, the orchestrator checks whether any of the next task's context files or deliverable files appear in the previous task's affected set. If so, the orchestrator includes a note in the next implementer's context:

> "Task N-1 changed files that affect your work area: [list]. Read these files fresh rather than relying on pre-provided content."

No additional filescope invocations by the orchestrator. It reuses the affected set data already reported by implementers.

## Post-plan verification

The full `cargo xtask verify --post-plan` at plan completion is unchanged. Scoped verification replaces the per-task full verify, but the post-plan gate remains the safety net.

- **Per-task:** scoped verification (affected crates only) — fast, replaces full verify.
- **Post-plan:** full verification including OSS integration tests — unchanged.

## Files changed

| File | Change |
|------|--------|
| `CLAUDE.md` | Add "Blast radius analysis" reference section with invocation patterns |
| `.claude/skills/subagent-driven-development/implementer-prompt.md` | Add blast radius analysis step; replace full verify with scoped verification |
| `.claude/skills/subagent-driven-development/spec-reviewer-prompt.md` | Add scope validation using affected set from orchestrator |
| `.claude/skills/subagent-driven-development/code-quality-reviewer-prompt.md` | Add coupling analysis using `filescope inspect` |
| `.claude/skills/subagent-driven-development/SKILL.md` | Update orchestrator process to pass affected sets; add cross-task awareness |
| `docs/dev-workflow.md` | Update per-task loop to reflect scoped verification and blast radius |

No new files. No changes to `cargo xtask verify` itself.
