---
description: Run the SDD pipeline (implementer → spec-reviewer → code-quality-reviewer) for a plan task
argument-hint: "<plan-name> <task-id>"
---

Execute the canonical subagent-driven-development pipeline for task **$2** in plan **$1**:

```
soll-implementer  →  soll-spec-reviewer  →  soll-code-quality-reviewer
                            │                        │
                            └── needs changes? ──────┘  → back to implementer
```

## Workflow

1. **Load the SDD skill** (`.pi/skills/superpowers/subagent-driven-development/SKILL.md`) and read it end-to-end. Follow the dispatch protocol — fresh subagent per stage, no shared context, structured handoff.

2. **Verify the task is unblocked.** Run `bun scripts/plan-status.ts $1` and confirm `$2` is the next-actionable task (or at least pending with all `depends_on` already done). If blocked, abort and report which dependency needs to land first.

3. **Stage 1 — Implementation.** Dispatch `soll-implementer`:

   ```
   subagent({
     agent: "soll-implementer",
     task: "Implement task $2 from docs/plans/todo/$1.json"
   })
   ```

   Wait for the structured `## Done` / `## Files changed` / `## Verification` report.

4. **Stage 2 — Spec compliance review.** Dispatch `soll-spec-reviewer` with the implementer's output as context:

   ```
   subagent({
     agent: "soll-spec-reviewer",
     task: "Review the implementation of task $2 against docs/plans/todo/$1.json. Implementer report: <paste verbatim>"
   })
   ```

   Three possible verdicts:
   - **PASS** → continue to stage 3.
   - **NEEDS CHANGES** → return implementer's report + reviewer's findings to me. Do **not** dispatch quality review yet. Wait for me to confirm a re-implementer pass or accept-as-is.
   - **BLOCKED** → escalate to me with the blocker. Stop the pipeline.

5. **Stage 3 — Code quality review.** Only after spec PASS. Dispatch `soll-code-quality-reviewer`:

   ```
   subagent({
     agent: "soll-code-quality-reviewer",
     task: "Quality review of task $2 (spec passed). Implementer report: <paste>. Files changed: <list from implementer>"
   })
   ```

   Three verdicts:
   - **APPROVE** → mark task done in the plan: `cargo xtask task --plan $1 done $2`.
   - **REQUEST CHANGES** → surface findings to me. Don't auto-loop back to implementer; quality fixes often warrant a discussion.
   - **BLOCK** → escalate.

## Output to me

After the pipeline completes (or stops), give me a single summary:

```
Task $2 (plan $1)
  Implementer:    <one-line outcome>
  Spec review:    <verdict + key finding>
  Quality review: <verdict + key finding>
  Final state:    DONE | NEEDS CHANGES | BLOCKED
  Files changed:  <list>
```

## Don't

- Don't run the implementer twice in one invocation. If spec asks for changes, hand back to me; don't auto-respawn.
- Don't skip spec review even on small tasks. The two-stage protocol is the protocol.
- Don't merge findings across stages. Each subagent's report is independent context for the next.
- Don't commit. The orchestrator (me, in the parent session) decides commit boundaries.
