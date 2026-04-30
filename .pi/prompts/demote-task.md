---
description: Move a task backward in the lifecycle (in-progress → pending, done → in-progress, blocked → pending). Records a reason in the task's notes.
argument-hint: "<plan-name> <task-id> [reason]"
---

Demote task **$2** in plan **$1** to its previous lifecycle state. Reason: ${@:3}

1. Run the demotion:
   ```bash
   cargo xtask task --plan $1 demote $2 --reason "${@:3}"
   ```

   The command:
   - in-progress → pending (clears `started_at`)
   - done → in-progress (clears `completed_at`, sets `started_at` to now)
   - blocked → pending
   - pending → error (already at the bottom)
   - If demoting a done task in an archived plan, the plan is moved back from `docs/plans/done/` to `docs/plans/todo/`.

2. Confirm the new state:
   ```bash
   cargo xtask task --plan $1 show $2
   ```

3. If the plan was unarchived (the JSON output shows `"unarchived": true`), warn me — that's a real workflow boundary crossing. Production code from a "done" plan now has work-in-progress.

4. Suggest the next move based on the new state:
   - **→ pending:** the orchestrator can re-dispatch `soll-implementer` (probably via `/dispatch-review $1 $2`).
   - **→ in-progress (from done):** the prior implementer's output is on disk; user should decide whether to revert via git or amend forward.

Don't auto-redispatch. The point of demotion is to surface that something went wrong; the orchestrator picks the next move.
