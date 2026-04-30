# pi prompt templates

Pi auto-discovers `.pi/prompts/*.md` and registers each as a `/<filename>` slash command. Type `/` in the editor to autocomplete.

## Available templates

| Command | Purpose |
|---|---|
| `/pr-body [base-ref]` | Generate a polished PR body from `bun scripts/branch-summary.ts` and offer to run `gh pr create` |
| `/triage <test>` | Load the systematic-debugging skill, reproduce the failure, find root cause before fixing |
| `/plan-from <brief>` | Turn `docs/briefs/<brief>.md` into `docs/plans/todo/<brief>.json` via `cargo xtask plan/task` |
| `/affected-verify [base-ref]` | Show blast radius, run `cargo xtask verify --affected --json`, report failures structurally |
| `/dispatch-review <plan> <task>` | Run the full SDD pipeline (implementer → spec-reviewer → code-quality-reviewer) for a plan task |

## Format

Each `.md` file has YAML frontmatter (`description`, optional `argument-hint`) and a markdown body. The body becomes the user prompt when the command fires; `$1`/`$@` substitute positional args.

See pi's [prompt-templates docs](https://github.com/mariozechner/pi-coding-agent/blob/main/docs/prompt-templates.md) for the full reference.

## Adding a new template

```markdown
---
description: One-line "when to use this"
argument-hint: "<required-arg>"
---

Body referencing $1 / $@ as needed. Reference skills, scripts, and conventions
inline so the agent has all context in the expanded prompt.
```

Save as `.pi/prompts/<name>.md`, `/reload`, and `/<name>` is available.

## Why these eight

The forward five match the highest-friction multi-step workflows that produce new work:

- **PR creation** — was a 5-step manual process; `branch-summary.ts` (#101) plus this template collapses it to one slash command + one polish pass.
- **Test triage** — easy to skip `systematic-debugging`; this template makes the skill the default first move.
- **Brief → plan handoff** — the workflow has a hard "discard context after planning" boundary; this template embeds that rule in the prompt.
- **Scoped verify** — once `cargo xtask verify --json` (#95) shipped, the natural follow-up is "run that and explain failures structurally". This template wires the affected blast-radius preview onto the front.
- **SDD pipeline** — the implementer/spec-reviewer/code-quality-reviewer flow becomes one command instead of three orchestrated dispatches with their own context.

The backward three close the loop on the audit's Tier-1 finding *"the workflow assumes happy paths and never loops back"*:

- **Demote** — the audit-trailed way to undo a status transition. No manual JSON editing; reasons land in `notes`; archived plans auto-unarchive when their done tasks get demoted.
- **Escalate from review** — a disputed verdict gets a structured triage (4 paths: spec ambiguous, reviewer wrong, implementer wrong, spec wrong) instead of ad-hoc judgment.
- **Revisit brief** — makes "the design was wrong, go back" a *workflow*, not a panicked rewrite. Demotes governed tasks first, append-edits the brief (preserves history), decides re-plan scope (patch vs rebuild).
