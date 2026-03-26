---
Feature Brief: xtask Unit Tests + tdd-guard Integration

Problem

The xtask crate (plan management, task management, verify pipeline) has zero tests. It is the tooling that enforces the TDD workflow for every other crate, yet it is itself untested. Any regression in plan resolution, task state transitions, auto-archival, or verify pipeline composition would silently corrupt the development workflow. Additionally, tdd-guard-rust is referenced in docs/test-strategy.md and docs/dev-workflow.md but is not yet configured — the .claude/hooks.json file that wires it into Claude Code pre-tool/post-tool events does not exist.

Desired behavior

1. Unit tests for task_model.rs (plan I/O and data model):
   - Load a valid plan file, verify task counts by status.
   - Resolve plan by name — finds plans/todo/ first, then plans/done/.
   - Write plan atomically (write-temp-then-rename round-trip).
   - Auto-archive: marking last task done moves file from todo/ to done/.
   - Error on mutating a plan in plans/done/.
   - Handle missing plan file gracefully (structured error).
   - Handle malformed JSON gracefully (structured error).

2. Unit tests for task.rs (task subcommands):
   - `list` filters by status correctly.
   - `next` returns first unblocked pending task (respects depends_on).
   - `next` returns nothing when all tasks are blocked or done.
   - `start` transitions pending → in-progress, rejects other states.
   - `done` transitions in-progress → done, rejects other states.
   - `done` on last task triggers archive and sets "archived": true in output.
   - `show` returns full task detail for valid ID, error for unknown ID.

3. Unit tests for plan.rs (plan subcommands):
   - `list` groups plans by todo/done with correct counts.
   - `create` scaffolds valid empty plan with $schema ref.
   - `create` rejects duplicate plan name.
   - `migrate` moves legacy tasks/*.json to correct directory based on completion.

4. Unit tests for verify.rs:
   - Verify command is composed correctly (fmt, clippy, nextest in order).
   - Filter flag produces correct nextest `-E` expression.
   - No filter runs full suite.
   (Note: these test command construction, not execution — no subprocess spawning in unit tests.)

5. tdd-guard integration:
   - Install tdd-guard-rust as a dev dependency or document the install step.
   - Create .claude/hooks.json wiring tdd-guard-rust into pre-tool and post-tool events.
   - Verify that `cargo xtask verify` output format is compatible with tdd-guard's expected input.

6. All xtask tests run under `cargo xtask verify` — no special flags needed.

Constraints

- Tests use in-memory or tempdir fixtures — never touch the real plans/ directory.
- No subprocess spawning in unit tests (verify.rs tests validate command construction only).
- All tests deterministic, <10ms each, no network.
- Follow existing test conventions: in-module `#[cfg(test)]` blocks.
- tdd-guard hooks must not break non-Claude workflows (hooks.json is Claude Code specific).
- cargo xtask verify continues to work unchanged — xtask tests are simply part of the nextest run.

Out of scope

- Integration tests that run cargo subprocesses end-to-end.
- Testing cargo-nextest or cargo-fmt themselves.
- CI pipeline changes (tdd-guard is a local Claude Code concern).
- Refactoring xtask internals — only add tests for existing behavior.

Doc updates required

- docs/test-strategy.md — add xtask to the list of tested components with scenario count.
- docs/dev-workflow.md — document tdd-guard hook setup as a prerequisite for Phase 3.
- CLAUDE.md — note that xtask is tested and tdd-guard is configured.
