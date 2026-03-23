# FileScope — User Research

## Research goal
Validate that file-level import graph scoping solves a real, frequent pain point for TypeScript teams — and understand what it takes to earn trust in a tool that decides which tests to skip.

## Method
1:1 interviews, 30-45 minutes each. Semi-structured: fixed core questions with room to follow threads.

---

## Interview targets

### Tier 1 — Direct users (feel the pain daily)

**Senior/Staff engineers at mid-size TS monorepos (50-500 files)**
- Outgrown "run everything" but not big enough for Bazel.
- Currently hacking `--changedSince`, custom scripts, or living with slow CI.
- Find via: Teams using Nx/Turbo who are frustrated with package-level granularity.

**Platform/DX engineers at larger orgs**
- Own CI pipelines, build tooling, developer experience.
- Directly accountable for CI minutes/costs and developer wait times.
- Find via: Companies with public eng blogs about CI optimization.

**Open source maintainers of large TS projects**
- Run CI on every PR with limited GitHub Actions minutes.
- Extremely cost-sensitive to CI waste.
- Find via: Maintainers of popular TS libs/frameworks with slow CI (tRPC, Effect, Remix, etc.).

### Tier 2 — Adjacent stakeholders

**Engineering managers / tech leads**
- Care about velocity metrics, CI costs, PR cycle time.
- Would approve the tool but not configure it.

**DevOps / CI pipeline owners**
- Concerned with reliability and trust — "will this skip a test it shouldn't?"

### Tier 3 — Edge cases that test assumptions

**Teams that tried and abandoned Nx/Turbo**
- Why did they leave? Is file-level granularity the gap, or something else?

**Solo/small-team developers**
- Do they feel the pain at all? Tests the lower bound of the target market.

---

## Recruitment

### Target: 8-12 interviews across tiers

| Tier | Target count | Priority |
|------|-------------|----------|
| Tier 1: Senior/Staff engineers (mid-size monorepos) | 3-4 | Highest |
| Tier 1: Platform/DX engineers (larger orgs) | 2-3 | Highest |
| Tier 1: OSS maintainers | 1-2 | High |
| Tier 2: Eng managers / tech leads | 1-2 | Medium |
| Tier 3: Nx/Turbo churners, small teams | 1-2 | Low |

### Where to find participants
- **Twitter/X:** Search for CI pain, Nx/Turbo frustration, "our CI takes X minutes."
- **Discord/Slack:** Vitest, Remix, Effect, tRPC community servers.
- **GitHub:** Repos with open issues about test performance or CI optimization.
- **Reddit:** r/typescript, r/node, r/devops.
- **Direct outreach:** DX engineers at companies with public eng blogs about build tooling.
- **Personal network:** Anyone who has complained about CI wait times.

### Outreach template
> Hey [name] — I'm building a tool that uses static import graph analysis to scope test/lint/build runs in TypeScript projects to only the files actually affected by a change. Think Nx/Turbo-style affected detection but at file granularity instead of package level.
>
> I'm trying to understand how teams deal with CI performance today. Would you be up for a 30-minute chat about your experience? No pitch — just trying to learn what actually hurts.

---

## Interview guide

### Opening (2 min)
- Thanks for the time. I'm researching how TS teams deal with CI and test performance. No pitch — just learning.
- Okay to record / take notes?

### Context (5 min)
1. What's your role? How big is your team?
2. Describe your codebase — rough size, monorepo or single-package, main framework(s)?
3. What's your test stack? (vitest/jest, unit/integration/e2e split)

### Pain discovery (15 min)
4. Walk me through what happens when you push a PR. What runs, how long does it take?
5. What's the most frustrating part of that workflow?
6. Have you ever tried to scope test runs to only affected code? How?
7. If you use Nx/Turbo/other — what works? What's frustrating about it?
8. How often do you wait for CI and think "most of these tests are irrelevant to my change"?
9. Have you ever been burned by a skipped test that should have run? What happened?

### Trust & adoption (10 min)
10. If a tool told you "these 12 out of 400 tests are the only ones affected by your change" — what would you need to believe it?
11. How would you feel about a tool that falls back to running more tests when it's uncertain, rather than risk skipping something?
12. Would you prefer a CLI you invoke yourself, or a plugin that's invisible inside vitest/jest?
13. How do you feel about a closed-source binary in your CI pipeline? What would make that okay or not okay?

### Wrap-up (5 min)
14. If you could wave a magic wand and fix one thing about your dev/CI workflow, what would it be?
15. Anyone else on your team (or in your network) I should talk to?

---

## Hypotheses to validate or invalidate

| # | Hypothesis | Validated if... | Invalidated if... |
|---|-----------|----------------|-------------------|
| H1 | CI wait time is a top-3 developer pain point for mid-size TS teams | 6+ of 8 interviewees cite it unprompted or rank it high | Fewer than half mention it, or it's overshadowed by other problems |
| H2 | Package-level granularity (Nx/Turbo) leaves significant waste | Interviewees report running many irrelevant tests even with Nx/Turbo | Teams on Nx/Turbo report CI times they're happy with |
| H3 | Conservative fallback (never skip when uncertain) is sufficient to earn trust | Interviewees say they'd adopt a tool with that guarantee | Interviewees want proof/verification beyond the guarantee (e.g., shadow mode, dual-run comparison) |
| H4 | A CLI + vitest/jest plugin is the right integration surface | Majority want plugin-level integration, CLI for debugging | Majority want IDE integration or different touchpoints first |
| H5 | Closed-source binary is acceptable if analysis is local-only | Interviewees are comfortable with this model | Closed-source is a dealbreaker for a meaningful segment |
| H6 | File-level (not symbol-level) scoping already captures most of the value | Interviewees don't ask for finer granularity than file-level | Interviewees say file-level is too coarse — they need function/symbol level to see meaningful savings |

---

## Synthesis template

After completing interviews, synthesize findings into:

1. **Pain severity score** (1-5) per interviewee: how much does CI/test scoping hurt?
2. **Current workarounds:** What are people doing today? How much effort do they spend on it?
3. **Trust requirements:** What does each interviewee need to adopt a test-skipping tool?
4. **Adoption blockers:** What would stop them from using FileScope specifically?
5. **Surprise findings:** Anything unexpected that changes our assumptions?
6. **Go/no-go recommendation:** Based on the evidence, should we proceed with v1 as specced?
