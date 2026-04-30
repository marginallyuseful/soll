---
description: Triage a disputed review (reviewer NEEDS CHANGES but implementer believes the work is correct, or quality contradicts spec)
argument-hint: "<plan-name> <task-id>"
---

The implementer for task **$2** in plan **$1** disputes a review verdict. Triage who's right.

## Workflow

1. **Load the relevant skills:**
   - `.pi/skills/superpowers/subagent-driven-development/SKILL.md` (review protocol)
   - `.pi/skills/superpowers/systematic-debugging/SKILL.md` (the dispute is a bug; treat it as one)
   - `.pi/skills/superpowers/receiving-code-review/SKILL.md` (verify reviewer's claims before accepting or rejecting)

2. **Read the artifacts in this order:**
   - The task spec: `cargo xtask task --plan $1 show $2`
   - The implementer's output (in this session's history; ask me if not present)
   - The reviewer's verdict + findings (also in history)

3. **Identify the actual disagreement.** Common patterns:
   - **Spec was ambiguous.** Both interpretations are defensible. → Update the task's `objective` or `interface_contract` to disambiguate, then keep the implementation.
   - **Reviewer was wrong about a fact** (e.g. claimed a function exists that doesn't). → Verify with `bun scripts/grep.ts` / `soll_inspect`. If reviewer's claim is false, document and override.
   - **Implementer misread the spec.** → Reviewer is right; demote and re-implement.
   - **Spec contradicts a downstream task or a convention.** → Spec needs revision; this is brief-level work, not implementation work.

4. **Pick exactly one path forward** and execute:

   - **A) Spec was ambiguous → patch the task and accept the work.**
     ```
     # Edit the plan to clarify objective/contract
     # then mark done if not already
     cargo xtask task --plan $1 done $2
     ```

   - **B) Reviewer wrong → override review, mark done.**
     ```
     # Document the override in the task's notes via the demote→done path
     # (annoying but auditable: demote with a "reviewer-wrong" reason, then mark done)
     cargo xtask task --plan $1 done $2
     ```

   - **C) Implementer wrong → demote and re-implement.**
     ```
     /demote-task $1 $2 reviewer correctly identified <issue>
     # Then re-dispatch when ready:
     /dispatch-review $1 $2
     ```

   - **D) Spec is wrong → revisit brief, demote the task, edit the brief, re-plan.**
     ```
     /revisit-brief <brief-name>
     /demote-task $1 $2 spec was wrong; brief revisited
     ```

5. **Surface the resolution to me explicitly.** Print one paragraph:
   ```
   Resolution: <A|B|C|D>
   Why:        <one sentence>
   Action:     <command run>
   Next:       <what I should do or not do>
   ```

## Don't

- Don't auto-side with the reviewer. Reviewers are wrong sometimes; that's why dispute resolution exists.
- Don't auto-side with the implementer. Confirmation bias is a thing.
- Don't compromise (e.g. "do half of what the reviewer said"). Pick A/B/C/D and execute cleanly.
- Don't skip the systematic-debugging step. Disputes are bugs in the workflow; treat them as such.
