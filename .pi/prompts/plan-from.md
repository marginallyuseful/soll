---
description: Turn a brief at docs/briefs/<name>.md into a plan at docs/plans/todo/<name>.json
argument-hint: "<brief-name>"
---

Load the writing-plans skill (`.pi/skills/superpowers/writing-plans/SKILL.md`) and the soll-specific plan/task workflow (`.claude/skills/xtask/SKILL.md` — see the `task` and `plan` sections).

Read the brief: `docs/briefs/$1.md` (or `docs/briefs/$1` if the path matches an existing file).

Then construct a plan at `docs/plans/todo/$1.json` following the soll plan schema (`docs/plans/tasks.schema.json`):

- Use `cargo xtask plan create --name $1` to scaffold the file (don't hand-write JSON).
- For each milestone in the brief, add tasks via `cargo xtask task --plan $1 add ...`.
- Wire `depends_on` so unblocked tasks at the start are minimal-prereq leaf work.
- Each task's `objective` is one paragraph: what + why + acceptance criterion. No implementation details (those are the implementer's job).
- `context_files` lists the 3-7 most relevant existing files the implementer should read before starting.

When the plan is drafted, run `bun scripts/plan-status.ts $1` to confirm:
- the dependency graph parses,
- the next-actionable task is what you expect,
- progress is `0/N` (no premature `done` markers).

Hard rule from the workflow: **discard your context after planning.** Do not implement. Hand off the plan to the implementer in a fresh session.
