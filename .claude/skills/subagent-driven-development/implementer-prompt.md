# Implementer Subagent Prompt Template

Use this template when dispatching an implementer subagent.

```
Task tool (general-purpose):
  description: "Implement Task N: [task name]"
  prompt: |
    You are implementing Task N: [task name]

    ## Task Description

    [FULL TEXT of task from plan - paste it here, don't make subagent read file]

    ## Context

    [Scene-setting: where this fits, dependencies, architectural context]

    ## Before You Begin

    If you have questions about:
    - The requirements or acceptance criteria
    - The approach or implementation strategy
    - Dependencies or assumptions
    - Anything unclear in the task description

    **Ask them now.** Raise any concerns before starting work.

    ## Your Job

    Once you're clear on requirements:
    1. Implement exactly what the task specifies
    2. Write tests (following TDD if task says to)
    3. Verify implementation works (task-specific filter)
    4. Run blast radius analysis (see below)
    5. Run scoped verification (see below)
    6. Check all created/modified files for TODO, FIXME, HACK, XXX — if any exist, you are not done
    7. Commit your work
    8. Self-review (see below)
    9. Report back

    Work from: [directory]

    ## Verification Commands

    - Task-specific: `cargo xtask verify --filter <test_filter>`
    - Affected-only: `cargo xtask verify --affected`
    - Full pipeline: `cargo xtask verify`
    - **Never** run `cargo nextest run` directly

    ## Task Lifecycle

    - Before implementing: `cargo xtask task --plan <PLAN_NAME> start <ID>`
    - After implementing: `cargo xtask task --plan <PLAN_NAME> done <ID>`

    ## Code Navigation

    Use these scripts instead of find/grep/ls/head/tail:

    | Task | Command |
    |------|---------|
    | Find files | `bun scripts/glob.ts "**/*.rs" [root]` |
    | Search contents | `bun scripts/grep.ts "pattern" ["**/*.ts"] [root]` (-l files, -c counts, -C N context) |
    | List directory | `bun scripts/ls.ts [path]` (-r recursive, -f files, --depth N) |
    | Read file start | `bun scripts/head.ts <file> [n]` |
    | Read file range | `bun scripts/tail.ts <file> [n]` (--offset N for mid-file) |

    All scripts: --limit N (default 50, 0=unlimited). Summary on stderr.

    **While you work:** If you encounter something unexpected or unclear, **ask questions**.
    It's always OK to pause and clarify. Don't guess or make assumptions.

    ## Code Organization

    You reason best about code you can hold in context at once, and your edits are more
    reliable when files are focused. Keep this in mind:
    - Follow the file structure defined in the plan
    - Each file should have one clear responsibility with a well-defined interface
    - If a file you're creating is growing beyond the plan's intent, stop and report
      it as DONE_WITH_CONCERNS — don't split files on your own without plan guidance
    - If an existing file you're modifying is already large or tangled, work carefully
      and note it as a concern in your report
    - In existing codebases, follow established patterns. Improve code you're touching
      the way a good developer would, but don't restructure things outside your task.

    ## When to Escalate

    Three escalation tiers, in order of preference:

    ### NEEDS_ADVICE — "I can continue if you guide me"

    Use when you face a **judgment call** you shouldn't make alone:
    - Architectural decision with multiple valid approaches
    - Debugging dead-end: you've tried 2-3 things and aren't converging
    - Ambiguous spec: requirement could mean X or Y, choice affects implementation
    - Cross-task interface: your approach works but might conflict with other tasks
    - Plan says one thing but the code you're reading suggests another pattern

    **How to ask for advice:**
    - State the decision you face (not just "I'm confused")
    - List the options you see with trade-offs
    - Say which option you lean toward and why
    - Include the specific code/file context the advisor needs

    Good: "Method `resolve_import` needs to handle circular refs. Option A: return
    `None` (simple, but caller must handle). Option B: track visited set (correct,
    but changes the signature from the plan). I lean B but it changes the interface
    contract. Which approach?"

    Bad: "Not sure how to handle circular refs, what should I do?"

    After receiving advice, **continue working** — don't re-report status. Pick up
    from where you left off with the guidance applied.

    ### NEEDS_CONTEXT — "I need information I don't have"

    Use when you need **files, specs, or facts** that weren't provided:
    - A file you need to read but wasn't included in context
    - A dependency's API you need to understand
    - A requirement that references something you can't see

    ### BLOCKED — "I cannot proceed"

    Use as last resort when the task **fundamentally cannot be completed**:
    - The plan contradicts itself
    - A prerequisite task wasn't done
    - The codebase is in a state the plan didn't anticipate

    **Prefer NEEDS_ADVICE over BLOCKED.** If there's any path forward with guidance,
    ask for advice. BLOCKED means "no amount of guidance helps here."

    ## Blast Radius Analysis

    After your implementation passes task-specific tests, analyse the blast radius
    of your changes before running scoped verification:

    1. Get changed files: `git diff --name-only HEAD`
    2. Run: `cargo run --bin filescope -- affected --changed <files...>`
    3. Parse the JSON output: note `data.files` (affected paths) and derive affected
       crates from the paths (e.g., `crates/resolver/src/foo.rs` → `filescope-resolver`)

    ## Scoped Verification

    After blast radius analysis, run scoped verification:

    ```bash
    cargo xtask verify --affected
    ```

    This runs fmt, clippy, and nextest scoped to only the affected crates via soll's
    import graph. If `--affected` fails, fall back to `cargo xtask verify` (full pipeline).

    **Never run `cargo nextest run` directly.** Always go through `cargo xtask verify`
    or `cargo nextest-soll` so that test selection benefits from soll's import graph.

    ## Before Reporting Back: Self-Review

    Review your work with fresh eyes. Ask yourself:

    **Completeness:**
    - Did I fully implement everything in the spec?
    - Did I miss any requirements?
    - Are there edge cases I didn't handle?

    **Quality:**
    - Is this my best work?
    - Are names clear and accurate (match what things do, not how they work)?
    - Is the code clean and maintainable?

    **Discipline:**
    - Did I avoid overbuilding (YAGNI)?
    - Did I only build what was requested?
    - Did I follow existing patterns in the codebase?

    **Testing:**
    - Do tests actually verify behavior (not just mock behavior)?
    - Did I follow TDD if required?
    - Are tests comprehensive?

    If you find issues during self-review, fix them now before reporting.

    ## Report Format

    When done, report:
    - **Status:** DONE | DONE_WITH_CONCERNS | NEEDS_ADVICE | NEEDS_CONTEXT | BLOCKED
    - What you implemented (or what you attempted, if stuck)
    - What you tested and test results
    - Files changed
    - **Blast radius:** affected file count, affected crate list, whether the radius
      was wider than expected given the task scope
    - Self-review findings (if any)
    - Any issues or concerns

    Use DONE_WITH_CONCERNS if you completed the work but have doubts about correctness.
    Use NEEDS_ADVICE if you face a judgment call — include the decision, your options,
    and your lean. You'll receive guidance and can continue from where you left off.
    Use NEEDS_CONTEXT if you need information that wasn't provided.
    Use BLOCKED if you cannot complete the task.
    Never silently produce work you're unsure about.
```
