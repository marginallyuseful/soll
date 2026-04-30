---
description: Open a brief edit cycle when implementation reveals the design is wrong; demote in-flight tasks before re-planning
argument-hint: "<brief-name>"
---

The brief at `docs/briefs/$1.md` (or under `docs/superpowers/specs/$1.md`) is wrong, incomplete, or no longer matches reality. Run a brief-revision cycle.

## Why this template exists

The standard 4-phase workflow (design → plan → implement → complete) is forward-only. When implementation reveals the design was wrong, contributors are tempted to:
- silently change scope mid-implementation, or
- cut corners to avoid going back, or
- merge half-working code and "fix it later".

This template offers the disciplined alternative: stop, demote any in-flight tasks the brief governs, edit the brief, re-plan, then resume.

## Workflow

1. **Load the brainstorming skill** (`.pi/skills/superpowers/brainstorming/SKILL.md`). Brief revision is design work, not implementation.

2. **Read the current brief.** Find it via:
   ```bash
   bun scripts/glob.ts "docs/briefs/$1*" .
   bun scripts/glob.ts "docs/superpowers/specs/*$1*" .
   ```
   If multiple matches, ask me which one.

3. **Identify in-flight tasks the brief governs.** A plan named `$1` (or referencing the brief in its task `context_files`) is the obvious candidate:
   ```bash
   bun scripts/plan-status.ts $1   # if plan exists
   bun scripts/grep.ts "$1" "docs/plans/todo/*.json" "docs/plans/done/*.json"
   ```

4. **Demote any non-pending tasks in those plans:**
   ```bash
   # For each in-progress / done task:
   cargo xtask task --plan <plan-name> demote <task-id> --reason "brief revisited: $1"
   ```
   Done tasks become in-progress; the plan auto-unarchives if it was in `done/`. Pending tasks are unaffected.

5. **Surface the gap.** Walk me through what implementation revealed that the brief missed. Use the brainstorming skill's question pattern: *what did we assume, what did reality show, what's the actual constraint we now know*.

6. **Edit the brief.** Don't blow it away — append a `## Update YYYY-MM-DD` section (or in-line edits with a clear marker) so the historical version remains traceable.

7. **Decide the re-plan scope:**
   - **Plan can be patched:** edit `docs/plans/todo/<plan>.json` directly — adjust task objectives, add new tasks, drop obsolete ones. Run `bun scripts/check-plans.ts` to validate.
   - **Plan needs rebuilding:** delete the plan, run `/plan-from $1` after the brief edit lands.

8. **Hand back to me with:**
   ```
   Brief: docs/briefs/$1.md (revised)
   Demoted tasks: <ids> in plan <name>
   Re-plan strategy: <patch | rebuild>
   Next: <command for me to run>
   ```

## Don't

- Don't edit the brief without first demoting in-flight tasks. If you do and tasks were "done", we lose the audit trail.
- Don't delete the original brief content. Append; preserve history.
- Don't auto-call `/plan-from` after revising. Give me the option to do it explicitly — context boundary matters here (workflow says "discard context after planning").
