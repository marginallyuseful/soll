  ---
  Feature Brief: Plan Directory Lifecycle (plans/todo → plans/done)

  Problem

  Plan files currently live in a flat tasks/ directory. There is no distinction between active and completed plans. As the project accumulates plans, it becomes unclear which plans are in-flight and which are
  finished. There is also no automated transition — completing the last task in a plan has no effect on the plan file's location.

  Desired behavior

  1. New directory structure:
    - plans/todo/<name>.json — active plans (have pending or in-progress tasks)
    - plans/done/<name>.json — completed plans (all tasks are done)
    - The tasks/ directory is retired for plan storage (keep tasks/tasks.schema.json where it is, or move the schema to plans/)
  2. Plan resolution change: --plan <name> should search plans/todo/ first, then plans/done/. Commands that mutate (start, done) should only operate on plans in plans/todo/.
  3. Automatic archival: When cargo xtask task done marks the last non-done task in a plan as done, the plan file is atomically moved from plans/todo/<name>.json to plans/done/<name>.json. The command output should
   include "archived": true to signal the move happened.
  4. New command — cargo xtask plan list: Lists plans grouped by status:
  {
    "todo": [{ "name": "feature-x", "total": 8, "done": 3, "in_progress": 1 }],
    "done": [{ "name": "bootstrap", "total": 5, "done": 5 }]
  }
  5. New command — cargo xtask plan create --name <name>: Scaffolds an empty plan file in plans/todo/<name>.json with the schema ref, empty tasks and phases arrays.
  6. Migration: If any .json files exist in tasks/ (old location), cargo xtask plan migrate moves them to plans/todo/ or plans/done/ based on whether all tasks are done.

  Constraints

  - Plan files must remain self-contained JSON — no external state.
  - Atomic file operations (write-to-temp-then-rename) must be preserved for all moves and writes.
  - All commands continue to output JSON to stdout, errors to stderr as { "error": "..." }.
  - The $schema ref in plan files should update to point to the new schema location if the schema moves.
  - cargo xtask verify is unaffected.

  Out of scope

  - Renaming plans.
  - Nested plan directories beyond todo/done.
  - Any UI beyond CLI JSON output.

  Doc updates required

  - CLAUDE.md — update task system section with new paths and commands.
  - docs/dev-workflow.md — update Phase 2/3 references from tasks/<name>.json to plans/todo/<name>.json.
  - docs/guided-feature-flow.md — update any path references.