---
description: Show the blast radius of current branch changes, then run scoped verify and report failures
argument-hint: "[base-ref]"
---

1. Print the categorized blast radius first:

```bash
bun scripts/affected.ts${1:+ --base $1}
```

2. Run scoped verify with structured output:

```bash
cargo xtask verify --affected --json
```

3. Parse the envelope (`.ok`, `.steps[].ok`, `.skipped[]`).

4. If `ok: false`:
   - List each failed step with its `label` and a one-paragraph summary of `stderr`.
   - For each failure, propose the smallest fix and which file(s) to touch.
   - Don't apply fixes yet. Wait for confirmation.

5. If `ok: true`:
   - Confirm with a one-line "All N steps passed in Xs" summary.
   - If there were skipped steps (e.g. nextest skipped because no affected crates), explain why and whether that's expected for the current diff.

Use the using-soll-for-navigation skill (`.claude/skills/using-soll-for-navigation/SKILL.md`) if you need to trace why a particular file is in the affected set.
