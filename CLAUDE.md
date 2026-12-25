# Soll — Project Context

Static import graph analyzer for TypeScript/TSX, Rust, Kotlin, and PHP projects. Scopes developer workflows (tests, lint, builds) to only the files affected by a change.

## Architecture

Rust workspace with crates under `crates/`. See `docs/tech-strategy.md` for full architecture.

```
crates/
  core/              # shared types, error types, string interner
  discovery/         # source file discovery & change detection (git, watcher)
  parser/            # tree-sitter parsing (TS/TSX, Rust, Kotlin, PHP)
  facts/             # file-level fact extraction and caching pipeline
  resolver/          # per-language module resolution
  graph/             # DAG construction, affected-set, hashing
  store/             # git-aware content-addressed cache
  git-index/         # zero-dependency git index parser for cache validation
  git-odb/           # minimal read-only git object database
  lockfile/          # lockfile parsing and dependency diffing
  watchman/          # watchman socket discovery and client
  cli/               # soll binary, JSON output contract
  napi/              # napi-rs Node.js bindings
  jni/               # JNI bindings (Kotlin/JVM)
  xtask/             # cargo xtask verify, cargo xtask task, cargo xtask plan
  integration-tests/ # cross-crate integration tests
```

## Key docs

- `docs/codebase-context.md` — **start here**: pipeline overview + index to deep-dive context docs (`docs/context/`)
- `docs/concept.md` — constraints, guarantees, design decisions
- `docs/tech-strategy.md` — component architecture, API surfaces, performance discipline
- `docs/test-strategy.md` — test layers, verification pipeline, component scenarios, task schema
- `docs/dev-workflow.md` — 4-phase workflow: design → plan → implement → complete

## Plans and tasks

Plans: `docs/plans/todo/<name>.json` (active), `docs/plans/done/<name>.json` (archived). Never edit plan files by hand — use `cargo xtask task` and `cargo xtask plan` commands. Schema: `docs/plans/tasks.schema.json`.

## Verification

```bash
cargo xtask verify [--filter <test-filter>]
cargo xtask verify --post-plan    # + OSS integration tests
cargo xtask verify --mutants      # + mutation testing (resets mutation counter)
```

Runs sequentially: `cargo fmt --check` → `cargo clippy --workspace --all-targets -- -D warnings` → `cargo nextest run`.
Runs in parallel: `bun run format:check` → `bun run --filter './packages/*' build` → `typecheck` → `test`.

**Never run `cargo nextest run` directly.** Always use `cargo xtask verify` (with `--affected` or `--filter`) or `cargo nextest-soll`.

## Code navigation with soll

Prefer `soll inspect` and `soll affected` over grepping for imports or tracing dependencies manually. See **[using-soll-for-navigation](.claude/skills/using-soll-for-navigation/SKILL.md)** skill for the full decision rule, output shapes, and idiomatic patterns.

| Goal | Command |
|------|---------|
| File's reachable graph (nodes + edges) | `cargo run --bin soll -- inspect <file>` → `data.nodes`, `data.edges` |
| Blast radius of changes | `cargo run --bin soll -- affected --changed <files...>` → `data.files` |
| Scoped verification | `cargo xtask verify --affected` |
| Categorized blast radius (text/JSON) | `bun scripts/affected.ts [--base <ref>] [--json]` |

In pi sessions, the same operations are also available as first-class tools the LLM calls directly (typed parameters, structured `details` in the result): `soll_inspect(path)`, `soll_affected(base|changed)`, `soll_verify(scope|filter)`. Registered by `.pi/extensions/soll-tools.ts` — prefer these over shelling out to `bash` when the agent is reasoning about the import graph.

## TDD and formatting

TDD is enforced by the `tdd-guard` binary, wired into both Claude Code and pi:
- **Claude Code:** via `PreToolUse` hooks in `.claude/hooks.json`.
- **pi:** via `.pi/extensions/hooks.ts`, which translates pi tool events into Claude-compatible payloads.

Formatting is automatic on Write/Edit (oxfmt for TS/JS/MDX, rustfmt for Rust) and at end of turn (`cargo fmt` + `bun run format`) in **both harnesses**. The pi extension also fires for child `pi` processes spawned as subagents, since they share the project's `.pi/` directory — so subagents inherit hooks in pi (unlike Claude Code's in-process Task tool).

If you commit outside an agent session, run `cargo fmt` and `bun run format` yourself. Verify with `bun run format:check`.

## Coding conventions

Marked **[enforced]** = wired into a tool that fails the build. **[guidance]** = preference, not enforced; reviewers may flag.

- **[enforced]** Write JSON with `soll_core::json` (`to_string`, `to_string_pretty`) and iterate a `serde_json::Map` with `soll_core::json::sorted_entries`, so that each JSON output has sorted keys. `clippy.toml` (`disallowed-methods`) and `crates/core/tests/json_map_loop_scan_tests.rs` reject the raw `serde_json` calls and map loops.
- **[enforced]** No `TODO`/`FIXME`/`HACK`/`XXX` comments. Blocked at the agent's tool layer (Claude hook + pi extension) and by `clippy::todo` / `clippy::unimplemented` denials in CI.
- **[enforced]** No clones on `Copy` types and no provably-redundant `.clone()` calls. `clippy::clone_on_copy` and `clippy::redundant_clone` denied workspace-wide.
- **[enforced]** Test code follows the same lints as production code: CI runs `cargo clippy --workspace --all-targets -- -D warnings`. Allow a lint only on the smallest item that needs it.
- **[enforced]** TDD via `tdd-guard` (see TDD and formatting section).
- **[guidance]** A loop that looks up prefixes of an input in a map stops at the length of the longest key, as `PackageNames::matches` in `crates/graph/src/reducer/builtins/read_inputs.rs` does.
- **[enforced]** `.config/nextest.toml` stops the long-literal test `read_inputs_package_names_match_a_long_literal_with_many_slashes` of `PackageNames::matches`. `scripts/check-nextest-overrides.ts` in check-crates fails when an override filter does not match exactly one test.
- **[enforced]** Keep barrel pruning out of `SelectionTask::Test`. Two test-selection entry points take no task: `SollJni::get_affected_tests` selects with `SelectionTask::Test`, and `nextest-soll` calls `AffectedSet::compute_for_tests`. `crates/graph/tests/barrel_test_selection_tests.rs` fails when the test task prunes through a barrel. **[guidance]** A new test-selection entry point calls `AffectedSet::compute_for_tests` and takes no task.
- **[enforced]** A reducer records a read of a directory as one directory dependency (`read_inputs.directory_dependencies`), never as one edge for each file of a directory above `DIRECTORY_EDGE_LIMIT`; each entry point builds one `DirectoryDependents` per run and calls `add_readers_of_changed` (CI: `warm_cache_size_tests`, `test_inputs_cli_tests`).
- **[enforced]** Task-dependent deopt rules live in one shared place, `AffectedSet::apply_deopts_with_packages`, that the CLI, napi and jni call; an entry point does not filter deopts itself. CI checks the CLI (`crates/cli/tests/bazel_changes_cli_tests.rs`) and jni (`crates/jni/tests/manifest_deopt_tests.rs`) entry points. CI does not check napi: check-crates passes `--exclude soll-napi`.
- **[guidance]** JS test runners (`packages/jest`, `packages/vitest`, `packages/bun`, `packages/playwright`) select tests through `Soll.getAffectedTestFiles`, which takes no task. `getAffectedFiles` is a file query. It takes no task, and its default selection prunes through barrels. No lint checks this, because CI does not run `bun run lint`.
- **[enforced]** `soll diagnose --write` writes the `[plugins.generated]` and `[plugins.generated-sources]` setup. The detection sits next to the plugin config, in the `suggest` modules of `crates/plugin/src/builtins/generated` and `generated_sources`. The cli crate only reads the graph and edits the TOML. `crates/cli/tests/diagnose_generated_setup_tests.rs` checks the result (CI: `check-crates`, affected tests).
- **[enforced]** Formatting via oxfmt / rustfmt on save (see TDD and formatting section).
- **[enforced]** A fact collector adds import edges. It never removes or redirects a static import edge, because a lost edge drops a test from the selection. `ImportAction` has only `Add`, and the exhaustive match in `crates/facts/tests/import_action_tests.rs` stops compiling when a variant is added.
- **[enforced]** A fact collector runs only through `collect_matching` in `crates/facts/src/extract.rs`, which applies the file filter of the pass. A direct `FactCollector::collect` call fails `clippy::disallowed_methods` (`clippy.toml`). A test that calls one collector uses `collect_for_test` in `crates/facts/tests/common/mod.rs`, which has the allow for tests.
- **[enforced]** Hook parity between `.claude/hooks.json` and `.pi/extensions/hooks.ts` (CI: `check-agent-parity`).
- **[enforced]** `crates/cli/build.rs` and `crates/napi/build.rs` compute `SOLL_SOURCE_HASH` with the same code and emit `rerun-if-changed` for the `crates/` directory, not for a list of files or directories, so that the first file of a new directory also re-runs them. After a change to either file, run `bun scripts/check-source-hash-rebuild.ts`. The check-crates job runs it when either file changes.
- **[enforced]** Large per-file fact data stays out of the graph cache and the default output: a reducer drops the annotation after it reads it (CI: `warm_cache_size_tests`).
- **[enforced]** A read-input literal without `/` resolves to an exact file only; only a literal with `/` or the path argument of an fs or bundler call may name a directory, and a module specifier is never a read-input literal (CI: `test_inputs_cli_tests`).
- **[enforced]** Reducers build their lookup tables once per run, never per literal or per file (CI: `perf-gate`, dirty run of a repository with 3,000 test files of 70 literals each).
- **[enforced]** A source module's own data files are inputs through `join`/`resolve`/`new URL` path literals; never through a directory that holds the module (CI: `test_inputs_cli_tests`).
- **[enforced]** Plan schema conformance (CI: `check-plans`; see `docs/plans/tasks.schema.json`).
- **[enforced]** In the Python parser (`crates/parser/src/python`), a walk that decides a site passes its depth on and returns the fail-closed value at a depth cut. Two tests check this: `crates/parser/tests/python_fail_closed_scan_tests.rs` and `crates/parser/tests/python_recursion_tests.rs`. **[guidance]** The write walks follow an assignment, a with target, a parameter default, an augmented assignment, a walrus target and a tuple unpack. They do not follow a loop target, a helper return, a class attribute or a lambda (limit L9 of issue 194). A class or function name, a constant and a whole temporary path are harmless. Write a test in `crates/parser/tests/python_round_*_tests.rs` first for each review finding of this class.
- **[enforced]** Bytes that soll writes (graph cache, snapshots, manifests, annotations, `diagnose --write`, `--output` files) do not depend on hash order. Iterate graph nodes with `ImportGraph::nodes_by_path` and sort a hash collection before you write it. `clippy.toml` (`disallowed-methods`) rejects `ImportGraph::nodes`. A `compile_fail` doctest on `Annotations::set` checks that its `OrderedPayload` bound rejects a hash collection payload, so store a map with `Annotations::set_map`.
- **[enforced]** A path under `crates/`, a type, a reason, an annotation key or a long option that `docs/briefs/python-support.md` quotes must exist in the code. When you rename one, change the text in the same PR (CI: `check-python-brief`, `bun scripts/check-python-brief.ts`).
- **[enforced]** npm packages publish to npmjs.com with trusted publishing (OIDC). Never add an npm token secret back. Each package needs a `repository` field with the repository URL and a Trusted Publisher setting on npmjs.com. The publish jobs run on GitHub-hosted runners: npm trusted publishing does not support self-hosted runners such as Blacksmith. A red publish job on main is a release blocker. The CI job `check-npm-publish` runs `scripts/__tests__/npm-trusted-publishing.test.ts` whenever `ci.yml`, a package or the publish action changes.
- **[enforced]** A plugin that adds a file to each test of its project at run time is a file ref of the config, so that the file and what it imports select the tests of the project. `storybookTest({ configDir })` adds `<configDir>/preview.*`: the extractor emits `ConfigOption::StorybookConfigDir`, and `VitestConfigReducer` links the config to the preview file and counts `**/*.stories.*` files as tests of the project (CI: `crates/integration-tests/tests/vitest_config_deps_test.rs`).
- **[guidance]** Docblocks on all public structs, methods, types, and functions — explain **why** and **how**. Reviewers (and the `soll-code-quality-reviewer` agent) check this.
- **[guidance]** Every crate and package must have a README.md.
- **[guidance]** A machine-readable output mode (for example `soll affected --format bazel-labels`) prints only its records on stdout; every message goes to stderr.
- **[guidance]** Rust: avoid `.clone()` more broadly than the lints catch — prefer borrowing, references, and lifetimes.
- **[guidance]** Avoid bare `unwrap()`/`expect()` outside test code unless an invariant comment justifies it.
- **[guidance]** Widen the overlay only with a case in `crates/cli/tests/overlay_affected_tests.rs`. The preconditions are in [docs/context/overlay.md](docs/context/overlay.md).
- **[guidance]** Use `bun scripts/{glob,grep,ls,head,tail}.ts` over raw `find`/`grep`/`ls`/`head`/`tail` in code-gen scripts.
- **[guidance]** Use `cargo xtask verify` (or `cargo nextest-soll`) over raw `cargo nextest run`.
- **[enforced]** When stored facts, graph cache data or annotation tags change, bump `CACHE_SCHEMA_VERSION` in `crates/store/src/types.rs`. In the same commit, update `PINNED_SCHEMA_VERSION` and the golden strings in `crates/store/tests/cache_schema_pin_tests.rs`. The pin test fails in CI until both change. The Python payload shapes of tags 26 to 31 are pinned in `crates/facts/tests/python_annotation_shape_tests.rs`.
- **[guidance]** A ground-truth driver pins every download (a commit sha and package versions) and runs the tests of a repository with `-m "not network"`. Unit tests reject a clone without a pin and an argument list without the marker.
- **[guidance]** Do not parse a `tsconfig.json` once for each directory. The inline type import check reads each config once through `InlineTypeImportCache`.
- **[guidance]** A taint rule that skips an edge needs one test per edge kind into the target file.

## Workflow

Four-phase workflow: design → plan → implement → complete. Full details in `docs/dev-workflow.md`.

| Phase | Trigger | Superpowers skill | Key output |
|-------|---------|-------------------|------------|
| 1. Design | "design a feature" | **brainstorming** | `docs/briefs/<name>.md` |
| 2. Plan | approved brief exists | **writing-plans** | `docs/plans/todo/<name>.json` + test files |
| 3. Implement | approved plan exists | **subagent-driven-development** + **using-git-worktrees** | Commits on feature branch |
| 4. Complete | all tasks done | **finishing-a-development-branch** | Merged to main |

Hard context boundaries: discard session after design, discard again after planning. When debugging, use **systematic-debugging** before attempting fixes. Post-plan: run `cargo xtask verify --post-plan` (never `--mutants`).

**Harness-specific notes:**
- The phase skills (**brainstorming**, **writing-plans**, **subagent-driven-development**, **using-git-worktrees**, **finishing-a-development-branch**, **systematic-debugging**) come from the superpowers plugin in Claude Code and from a vendored snapshot at `.pi/skills/superpowers/` in pi (loaded via `.pi/settings.json`). Bump the snapshot with `bun scripts/sync-superpowers.ts`.
- Local skills (`scripts`, `subagent-driven-development`, `using-soll-for-navigation`, `xtask`) live in `.claude/skills/` and are loaded by both harnesses.
- **Subagent execution.** In Claude Code, the SDD workflow runs via the in-process Task tool. In pi, it runs via the vendored subagent extension at `.pi/extensions/subagent/` which spawns child `pi` processes. Project-specific agents live at `.pi/agents/` (`soll-implementer`, `soll-spec-reviewer`, `soll-code-quality-reviewer`); generic agents (`worker`, `scout`, `planner`, `reviewer`) are vendored from upstream. Bump the extension and generics with `bun scripts/sync-pi-subagent.ts` — the sync script also patches the extension to default `confirmProjectAgents` to `false`, since this repo's `.pi/agents/` are vetted and version-controlled.

## General instructions

* **Prefer reusable helper scripts over inline scripts.** When a task calls for scripting (data transforms, file manipulation, code generation, etc.), create a reusable TS script in `scripts/` runnable via `bunx` or `bun run` instead of writing bespoke inline shell or Python scripts. Keep scripts general-purpose and parameterized so they can be reused across tasks. Only use commands allowlisted in `.claude/settings.json`: `bun`, `bunx`, `cargo`, `gh`, `git`.

* **Use `scripts/` helpers for code navigation.** All agents (including subagents) must use these instead of `find`, `grep`, `ls`, `head`, `tail`, or equivalent shell commands. Each script caps output by default (limit 50) and prints a summary footer so context stays small.

  | Task | Command |
  |------|---------|
  | Find files by glob | `bun scripts/glob.ts "**/*.rs" [root]` |
  | Search file contents | `bun scripts/grep.ts "pattern" "**/*.ts" [root]` — `-l` files only, `-c` counts, `-C N` context |
  | List directory | `bun scripts/ls.ts [path]` — `-r` recursive, `-f` files only, `--depth N` |
  | Read start of file | `bun scripts/head.ts <file> [n]` — line numbers + file size in footer |
  | Read end / range of file | `bun scripts/tail.ts <file> [n]` — `--offset N` for mid-file ranges |

  All scripts accept `--limit N` (0 = unlimited). Summary goes to stderr so it's always visible.

* **Create composite scripts when they save context or round-trips.** If you find yourself chaining the same 2-3 script calls repeatedly, or a multi-step operation would produce less output as a single script, create a new reusable script in `scripts/` that composes the primitives. The script must be general-purpose (parameterized, not hard-coded to one task) and documented with a usage header. Examples: a script that greps for a pattern and then shows surrounding context from each match file, or one that finds all files changed since a base commit and reports their import graph neighbors.