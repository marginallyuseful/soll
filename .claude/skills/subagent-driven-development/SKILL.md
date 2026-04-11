---
name: subagent-driven-development
description: Use when executing implementation plans with independent tasks in the current session
---

# Subagent-Driven Development

Execute plan by dispatching fresh subagent per task, with two-stage review after each: spec compliance review first, then code quality review.

**Why subagents:** You delegate tasks to specialized agents with isolated context. By precisely crafting their instructions and context, you ensure they stay focused and succeed at their task. They should never inherit your session's context or history — you construct exactly what they need. This also preserves your own context for coordination work.

**Core principle:** Fresh subagent per task + two-stage review (spec then quality) = high quality, fast iteration

**Advisor pattern:** Implementer subagents (cheap models) can escalate judgment calls to the orchestrator (you, a capable model) without losing progress. This mirrors the API-level advisor strategy — the orchestrator reasons about hard decisions while the implementer stays in the driver's seat.

## When to Use

```dot
digraph when_to_use {
    "Have implementation plan?" [shape=diamond];
    "Tasks mostly independent?" [shape=diamond];
    "Stay in this session?" [shape=diamond];
    "subagent-driven-development" [shape=box];
    "executing-plans" [shape=box];
    "Manual execution or brainstorm first" [shape=box];

    "Have implementation plan?" -> "Tasks mostly independent?" [label="yes"];
    "Have implementation plan?" -> "Manual execution or brainstorm first" [label="no"];
    "Tasks mostly independent?" -> "Stay in this session?" [label="yes"];
    "Tasks mostly independent?" -> "Manual execution or brainstorm first" [label="no - tightly coupled"];
    "Stay in this session?" -> "subagent-driven-development" [label="yes"];
    "Stay in this session?" -> "executing-plans" [label="no - parallel session"];
}
```

**vs. Executing Plans (parallel session):**
- Same session (no context switch)
- Fresh subagent per task (no context pollution)
- Two-stage review after each task: spec compliance first, then code quality
- Faster iteration (no human-in-loop between tasks)

## The Process

```dot
digraph process {
    rankdir=TB;

    subgraph cluster_per_task {
        label="Per Task";
        "Dispatch implementer subagent (./implementer-prompt.md)" [shape=box];
        "Implementer subagent asks questions?" [shape=diamond];
        "Answer questions, provide context" [shape=box];
        "Implementer subagent implements, tests, commits, self-reviews" [shape=box];
        "Implementer needs advice?" [shape=diamond];
        "Reason about decision, send guidance via SendMessage" [shape=box];
        "Dispatch spec reviewer subagent with affected set (./spec-reviewer-prompt.md)" [shape=box];
        "Spec reviewer subagent confirms code matches spec?" [shape=diamond];
        "Implementer subagent fixes spec gaps" [shape=box];
        "Dispatch code quality reviewer subagent with affected set (./code-quality-reviewer-prompt.md)" [shape=box];
        "Code quality reviewer subagent approves?" [shape=diamond];
        "Implementer subagent fixes quality issues" [shape=box];
        "Mark task complete in TodoWrite" [shape=box];
        "Note affected set for cross-task awareness" [shape=box];
    }

    "Read plan, extract all tasks with full text, note context, create TodoWrite" [shape=box];
    "More tasks remain?" [shape=diamond];
    "Dispatch final code reviewer subagent for entire implementation" [shape=box];
    "Use superpowers:finishing-a-development-branch" [shape=box style=filled fillcolor=lightgreen];

    "Read plan, extract all tasks with full text, note context, create TodoWrite" -> "Dispatch implementer subagent (./implementer-prompt.md)";
    "Dispatch implementer subagent (./implementer-prompt.md)" -> "Implementer subagent asks questions?";
    "Implementer subagent asks questions?" -> "Answer questions, provide context" [label="yes"];
    "Answer questions, provide context" -> "Dispatch implementer subagent (./implementer-prompt.md)";
    "Implementer subagent asks questions?" -> "Implementer subagent implements, tests, commits, self-reviews" [label="no"];
    "Implementer subagent implements, tests, commits, self-reviews" -> "Implementer needs advice?" ;
    "Implementer needs advice?" -> "Reason about decision, send guidance via SendMessage" [label="NEEDS_ADVICE"];
    "Reason about decision, send guidance via SendMessage" -> "Implementer subagent implements, tests, commits, self-reviews" [label="continues"];
    "Implementer needs advice?" -> "Dispatch spec reviewer subagent with affected set (./spec-reviewer-prompt.md)" [label="DONE"];
    "Dispatch spec reviewer subagent with affected set (./spec-reviewer-prompt.md)" -> "Spec reviewer subagent confirms code matches spec?";
    "Spec reviewer subagent confirms code matches spec?" -> "Implementer subagent fixes spec gaps" [label="no"];
    "Implementer subagent fixes spec gaps" -> "Dispatch spec reviewer subagent with affected set (./spec-reviewer-prompt.md)" [label="re-review"];
    "Spec reviewer subagent confirms code matches spec?" -> "Dispatch code quality reviewer subagent with affected set (./code-quality-reviewer-prompt.md)" [label="yes"];
    "Dispatch code quality reviewer subagent with affected set (./code-quality-reviewer-prompt.md)" -> "Code quality reviewer subagent approves?";
    "Code quality reviewer subagent approves?" -> "Implementer subagent fixes quality issues" [label="no"];
    "Implementer subagent fixes quality issues" -> "Dispatch code quality reviewer subagent with affected set (./code-quality-reviewer-prompt.md)" [label="re-review"];
    "Code quality reviewer subagent approves?" -> "Mark task complete in TodoWrite" [label="yes"];
    "Mark task complete in TodoWrite" -> "Note affected set for cross-task awareness";
    "Note affected set for cross-task awareness" -> "More tasks remain?";
    "More tasks remain?" -> "Dispatch implementer subagent (./implementer-prompt.md)" [label="yes"];
    "More tasks remain?" -> "Dispatch final code reviewer subagent for entire implementation" [label="no"];
    "Dispatch final code reviewer subagent for entire implementation" -> "Use superpowers:finishing-a-development-branch";
}
```

## Model Selection

Use the least powerful model that can handle each role to conserve cost and increase speed. The advisor pattern makes this safer — cheap models can escalate judgment calls instead of failing.

**Mechanical implementation tasks** (isolated functions, clear specs, 1-2 files): use a fast, cheap model. Most implementation tasks are mechanical when the plan is well-specified.

**Integration and judgment tasks** (multi-file coordination, pattern matching, debugging): use a standard model.

**Architecture, design, and review tasks**: use the most capable available model.

**Task complexity signals:**
- Touches 1-2 files with a complete spec → cheap model (will escalate if needed)
- Touches multiple files with integration concerns → standard model
- Requires design judgment or broad codebase understanding → most capable model

## Handling Implementer Status

Implementer subagents report one of five statuses. Handle each appropriately:

**DONE:** Proceed to spec compliance review.

**DONE_WITH_CONCERNS:** The implementer completed the work but flagged doubts. Read the concerns before proceeding. If the concerns are about correctness or scope, address them before review. If they're observations (e.g., "this file is getting large"), note them and proceed to review.

**NEEDS_ADVICE:** The implementer hit a judgment call and is asking for guidance. This is the advisor pattern — you (the orchestrator, with full project context) reason about the decision and send back a concrete recommendation via SendMessage.

1. Read the implementer's question, options, and lean
2. If needed, read files or grep the codebase to inform your advice — you have tools the implementer may not have context for
3. Pick an option (or propose a better one) with a clear rationale
4. Send back via SendMessage: the decision, the reasoning, and any implementation hints (function signatures, type names, patterns to follow)
5. The implementer continues from where it left off — no re-dispatch, no context loss

Keep advice **concrete and actionable**: "Use option B — return `Result<Option<T>>` instead of `Option<T>` so the caller can distinguish 'not found' from 'cycle detected'. Follow the pattern in `resolver/src/typescript.rs:resolve_specifier`." Not: "consider the trade-offs carefully."

**NEEDS_CONTEXT:** The implementer needs information that wasn't provided. Provide the missing context and re-dispatch.

**BLOCKED:** The implementer cannot complete the task. Assess the blocker:
1. If it's a context problem, provide more context and re-dispatch with the same model
2. If the task requires more reasoning, re-dispatch with a more capable model
3. If the task is too large, break it into smaller pieces
4. If the plan itself is wrong, escalate to the human

**Never** ignore an escalation or force the same model to retry without changes. If the implementer said it's stuck, something needs to change.

## Passing Affected Sets to Reviewers

When the implementer reports DONE or DONE_WITH_CONCERNS, their report includes a blast
radius section (affected file count, affected crate list). Pass this data to both reviewers:

- **Spec reviewer:** Include the blast radius as a context block so the reviewer can
  check whether the scope matches expectations.
- **Code quality reviewer:** Include the blast radius so the reviewer knows which crates
  are affected. The reviewer also runs `filescope inspect` independently on changed files.

## Cross-Task Awareness

After each task completes (reviews passed, task marked done), note the affected set from
the implementer's report.

Before dispatching the next task's implementer, check whether any of the next task's
context files or deliverable files appear in the previous task's affected set. If so,
include a note in the implementer's context:

> "Task N-1 changed files that affect your work area: [list]. Read these files fresh
> rather than relying on pre-provided content."

No additional filescope invocations needed — reuse the affected set from the implementer's report.

## Prompt Templates

- `./implementer-prompt.md` - Dispatch implementer subagent
- `./spec-reviewer-prompt.md` - Dispatch spec compliance reviewer subagent
- `./code-quality-reviewer-prompt.md` - Dispatch code quality reviewer subagent

## Example Workflow

```
You: I'm using Subagent-Driven Development to execute this plan.

[Read plan file once: docs/superpowers/plans/feature-plan.md]
[Extract all 5 tasks with full text and context]
[Create TodoWrite with all tasks]

Task 1: Hook installation script

[Get Task 1 text and context (already extracted)]
[Dispatch Sonnet implementation subagent with full task text + context]

Implementer: "Before I begin - should the hook be installed at user or system level?"

You: "User level (~/.config/superpowers/hooks/)"

Implementer: "Got it. Implementing now..."
[Later] Implementer:
  - Implemented install-hook command
  - Added tests, 5/5 passing
  - Self-review: Found I missed --force flag, added it
  - Committed

[Dispatch spec compliance reviewer]
Spec reviewer: Spec compliant - all requirements met, nothing extra

[Get git SHAs, dispatch code quality reviewer]
Code reviewer: Strengths: Good test coverage, clean. Issues: None. Approved.

[Mark Task 1 complete]

Task 2: Recovery modes

[Get Task 2 text and context (already extracted)]
[Dispatch Sonnet implementation subagent with full task text + context]

Implementer: [No questions, proceeds]
Implementer:
  - Added verify/repair modes
  - 8/8 tests passing
  - Self-review: All good
  - Committed

[Dispatch spec compliance reviewer]
Spec reviewer: Issues:
  - Missing: Progress reporting (spec says "report every 100 items")
  - Extra: Added --json flag (not requested)

[Implementer fixes issues]
Implementer: Removed --json flag, added progress reporting

[Spec reviewer reviews again]
Spec reviewer: Spec compliant now

[Dispatch code quality reviewer]
Code reviewer: Strengths: Solid. Issues (Important): Magic number (100)

[Implementer fixes]
Implementer: Extracted PROGRESS_INTERVAL constant

[Code reviewer reviews again]
Code reviewer: Approved

[Mark Task 2 complete]

Task 3: Circular reference detection

[Get Task 3 text and context (already extracted)]
[Dispatch Sonnet implementation subagent with full task text + context]

Implementer: NEEDS_ADVICE
  "resolve_import needs to handle circular references. I see two options:
   A) Return None when cycle detected (simple, but caller can't distinguish
      'not found' from 'cycle')
   B) Track visited set, change return type to Result<Option<T>> (correct
      semantics, but changes the interface contract in the plan)
   I lean toward B but the plan specifies Option<T> as the return type."

You: [reads resolver/src/typescript.rs to check existing patterns]
     "Go with B. The plan's Option<T> was a simplification — Result<Option<T>>
      is the right contract. Use FileScopeError::CycleDetected for the error
      variant, same pattern as graph/src/dag.rs:detect_cycles. The spec
      reviewer will accept this as a justified deviation."

Implementer: "Got it. Continuing with Result<Option<T>>..."
[Later] Implementer:
  - Implemented cycle detection with Result<Option<T>>
  - 12/12 tests passing
  - Self-review: Clean
  - Committed

[Dispatch spec compliance reviewer]
...

[After all tasks]
[Dispatch final code-reviewer]
Final reviewer: All requirements met, ready to merge

Done!
```

## Advantages

**vs. Manual execution:**
- Subagents follow TDD naturally
- Fresh context per task (no confusion)
- Parallel-safe (subagents don't interfere)
- Subagent can ask questions (before AND during work)

**vs. Executing Plans:**
- Same session (no handoff)
- Continuous progress (no waiting)
- Review checkpoints automatic

**Advisor pattern gains:**
- Cheap models handle routine work, escalate hard decisions — best cost/quality ratio
- No context loss from re-dispatch (implementer keeps all progress)
- Orchestrator advice is richer than API advisor (full project context, tool access)
- Eliminates the "re-dispatch with more capable model" failure path for judgment calls

**Efficiency gains:**
- No file reading overhead (controller provides full text)
- Controller curates exactly what context is needed
- Subagent gets complete information upfront
- Questions surfaced before work begins (not after)

**Quality gates:**
- Self-review catches issues before handoff
- Two-stage review: spec compliance, then code quality
- Review loops ensure fixes actually work
- Spec compliance prevents over/under-building
- Code quality ensures implementation is well-built

**Cost:**
- More subagent invocations (implementer + 2 reviewers per task)
- Controller does more prep work (extracting all tasks upfront)
- Review loops add iterations
- Advice round-trips add latency (but less than full re-dispatch)
- But catches issues early (cheaper than debugging later)

## Red Flags

**Never:**
- Start implementation on main/master branch without explicit user consent
- Skip reviews (spec compliance OR code quality)
- Proceed with unfixed issues
- Dispatch multiple implementation subagents in parallel (conflicts)
- Make subagent read plan file (provide full text instead)
- Skip scene-setting context (subagent needs to understand where task fits)
- Ignore subagent questions (answer before letting them proceed)
- Accept "close enough" on spec compliance (spec reviewer found issues = not done)
- Skip review loops (reviewer found issues = implementer fixes = review again)
- Let implementer self-review replace actual review (both are needed)
- **Start code quality review before spec compliance is ✅** (wrong order)
- Move to next task while either review has open issues
- **Give vague advice** — if the implementer escalated, they need a concrete answer, not "think about it"
- **Ignore NEEDS_ADVICE** — treating it as BLOCKED (re-dispatch) defeats the purpose

**If subagent asks questions:**
- Answer clearly and completely
- Provide additional context if needed
- Don't rush them into implementation

**If subagent needs advice:**
- Read the question and options carefully
- Use your tools (grep, read) to inform your answer if needed
- Give a concrete decision with rationale
- Include implementation hints (type names, patterns, file references)
- Send via SendMessage — the implementer continues, not restarts

**If reviewer finds issues:**
- Implementer (same subagent) fixes them
- Reviewer reviews again
- Repeat until approved
- Don't skip the re-review

**If subagent fails task:**
- Dispatch fix subagent with specific instructions
- Don't try to fix manually (context pollution)

## Integration

**Required workflow skills:**
- **superpowers:using-git-worktrees** - REQUIRED: Set up isolated workspace before starting
- **superpowers:writing-plans** - Creates the plan this skill executes
- **superpowers:requesting-code-review** - Code review template for reviewer subagents
- **superpowers:finishing-a-development-branch** - Complete development after all tasks

**Subagents should use:**
- **superpowers:test-driven-development** - Subagents follow TDD for each task

**Alternative workflow:**
- **superpowers:executing-plans** - Use for parallel session instead of same-session execution
