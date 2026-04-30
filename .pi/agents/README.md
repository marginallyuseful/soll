# pi project agents

Agents discovered by the `subagent` extension at `.pi/extensions/subagent/`. Each `.md` file describes one subagent with frontmatter (`name`, `description`, optional `tools` and `model`) and a body that becomes its system prompt.

## Soll-specific agents

| Name | Purpose |
|---|---|
| `soll-implementer` | Implements a single task from a soll plan (TDD-first, scoped verify, structured report). |
| `soll-spec-reviewer` | First-pass review: does the implementation match the spec? |
| `soll-code-quality-reviewer` | Second-pass review: idiomaticity, soll conventions (no `.clone()`, docblocks, `scripts/` helpers). |

These compose into the **subagent-driven-development** workflow described in [`.pi/skills/superpowers/subagent-driven-development/SKILL.md`](../skills/superpowers/subagent-driven-development/SKILL.md):

```
implementer  ─►  spec-reviewer  ─►  code-quality-reviewer
                       │                     │
                       └── needs changes? ───┘  → back to implementer
```

## Generic agents (vendored from pi-coding-agent examples)

| Name | Purpose |
|---|---|
| `worker` | General-purpose subagent with full tool access. |
| `scout` | Fast codebase recon; returns compressed context. |
| `planner` | Builds implementation plans from context. |
| `reviewer` | Generic code review (use the soll-specific reviewers when working on this repo). |

These are templates; treat them as starting points and prefer the `soll-*` agents for soll work.

## Updating

To bump the vendored generic agents from a new pi-coding-agent release:

```bash
bun scripts/sync-pi-subagent.ts
```

## Adding new agents

Create `<agent-name>.md` here with frontmatter:

```markdown
---
name: my-agent
description: When to use this agent. Be specific so the orchestrator picks the right one.
tools: read, bash, grep, glob
model: claude-sonnet-4-5
---

System prompt body...
```

The agent appears in the subagent extension's tool description on next pi `/reload`.
