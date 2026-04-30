---
description: Triage a failing test using the systematic-debugging skill
argument-hint: "<test-name-or-path>"
---

Triage the failure: $@

1. Load the systematic-debugging skill: read `.pi/skills/superpowers/systematic-debugging/SKILL.md`. Follow its protocol — do not propose a fix until the root cause is identified.

2. Run the failing test in isolation to confirm it actually fails:

```bash
cargo nextest-soll -E 'test($@)' --no-capture 2>&1 | tail -50
```

(or for JS tests, the equivalent `bun test` filter for the affected package.)

3. Read the test source and the production code it exercises. Use `bun scripts/grep.ts` for navigation, never raw `find`/`grep`.

4. If the failure is in soll itself, also run `bun scripts/affected.ts --changed <suspected-source-files>` to see whether other tests would be affected by a fix.

5. Apply the systematic-debugging "minimal reproduction" → "hypothesis" → "verify hypothesis" → "fix" loop. **Don't skip to the fix.**

6. After the fix lands, run `cargo xtask verify --affected --json` and confirm `ok: true`.

Report back with:
- the root cause in one paragraph,
- the smallest fix that addresses it,
- the test scope that confirms the fix doesn't regress neighbors.
