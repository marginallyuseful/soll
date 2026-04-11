# Code Quality Reviewer Prompt Template

Use this template when dispatching a code quality reviewer subagent.

**Purpose:** Verify implementation is well-built (clean, tested, maintainable)

**Only dispatch after spec compliance review passes.**

```
Task tool (superpowers:code-reviewer):
  Use template at requesting-code-review/code-reviewer.md

  WHAT_WAS_IMPLEMENTED: [from implementer's report]
  PLAN_OR_REQUIREMENTS: Task N from [plan-file]
  BASE_SHA: [commit before task]
  HEAD_SHA: [current commit]
  DESCRIPTION: [task summary]
```

**In addition to standard code quality concerns, the reviewer should check:**
- Does each file have one clear responsibility with a well-defined interface?
- Are units decomposed so they can be understood and tested independently?
- Is the implementation following the file structure from the plan?
- Did this implementation create new files that are already large, or significantly grow existing files? (Don't flag pre-existing file sizes — focus on what this change contributed.)
- **Coupling analysis via `filescope inspect`:** Run `cargo run --bin filescope -- inspect <file>`
  on files that were created or significantly modified:
  - `imports`: Is the file pulling in dependencies from unexpected crates?
    Are there imports that suggest the file is doing too much?
  - `importedBy`: Is the file being imported by an unexpected number of consumers?
    High fan-in on a newly created file might indicate a misplaced responsibility.
  - Flag new cross-crate coupling that was not present before the task.

**Code reviewer returns:** Strengths, Issues (Critical/Important/Minor), Assessment
