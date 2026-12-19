# Brief: Python Support

## Problem Statement

soll supports TypeScript and JavaScript, Kotlin, PHP and Rust. It cannot analyse Python projects. A Python team cannot use soll to select the pytest tests that a change affects.

Python is harder to analyse than the current languages. An import runs code in each package on the path. pytest loads files that no import names, such as `conftest.py` files and plugins. Test code often uses computed imports, string mock targets and file reads. soll must find these dependencies, or it must report the sites that it cannot analyse.

## Goal

- Build a file-level import graph for Python projects.
- Select the pytest test files that a change affects, with no false negatives.
- Report each site that soll cannot analyse, with file, line, column, kind and help text.
- Report Python import cycles as a soll check.
- Give a list of code constraints that let soll select fewer tests, with measured numbers.

## Background

- A new language touches the core `Language` enum, the parser, the facts dispatch, the cache enum, a resolver, a graph reducer and a plugin. PHP and Kotlin use this path.
- The safety work reports each unresolved import as `UnresolvedImport` in `errors`, with file, line and column. `--strict` fails on it. Python reports use the same channel.
- `crates/graph/src/cycles.rs` has `detect_cycles` and `cycles_to_diagnostics`. The pipeline does not call them today.
- `tree-sitter` 0.25 is already a parser dependency. `tree-sitter-python` is compatible with it.

## Scope

### In scope

- Static import forms, imports at any depth, literal dynamic imports and string module targets.
- Module resolution with packages, namespace packages, src layouts and several import roots.
- pytest configuration, test file discovery, the `conftest.py` chain and plugins.
- Diagnostics for code that soll cannot analyse, with taint rules.
- A Python import cycle check.
- A `soll affected pytest` projection for CI.

### Out of scope

- Symbol-level and fixture-level precision (see D4).
- TypeScript import cycles.
- Reads with an unresolved path in production code (documented gap, see section 4).
- Runtime tracing.

## Design

### 1. Import forms (parser)

**Location:** `crates/parser/src/python.rs`

The parser makes an import record for each of these forms:

| Form            | Example                                |
| --------------- | -------------------------------------- |
| Plain import    | `import a.b.c`                         |
| Aliased import  | `import a.b as x`                      |
| From import     | `from a.b import c`                    |
| Star import     | `from a import *`                      |
| Relative import | `from . import x`, `from ..p import y` |

Imports at any depth become records. This includes imports in functions, in `try`/`except ImportError` blocks and in `if TYPE_CHECKING` blocks.

These literal dynamic forms become edges:

- `importlib.import_module("a.b")`
- `import_module(".c", package=__package__)`
- `__import__("a")`
- `pytest.importorskip("a")`
- `python -m a.b` in a subprocess call

These string module targets become edges:

- `mock.patch("a.b.f")` and `mocker.patch(...)`
- `monkeypatch.setattr("a.b.f", v)`
- `pytest_plugins = [...]`

On Python 3.12, `mock.patch("a.pk.K.f")` also imports `a/pk/K.py` when that file exists. soll adds an edge to each prefix of the target that is an existing module.

A directory name with a dash is not valid in an `import` statement. String imports (`import_module`, `mock.patch`) can still import it. The resolver accepts these names for string targets.

The parser also records path references and each unanalysable site of section 4.

### 2. Module resolution

**Location:** `crates/resolver/src/python.rs`, `crates/resolver/src/python_index.rs`

#### Package chain

- `import a.b.c` runs `a/__init__.py`, `a/b/__init__.py` and `a/b/c.py`. The importer gets an edge to each file.
- Exception: the importer gets no edge to the `__init__.py` of a package that contains the importer. Python ran that file before the importer. Each test file and `conftest.py` gets edges to its own package chain. This rule prevents false cycles.
- `from a.b import c` gives an edge to `a/b/c.py`, or to `a/b/c/__init__.py` if it exists. Else `c` is an attribute of `a/b/__init__.py`.
- Namespace packages (no `__init__.py`) merge their portions over all roots.

#### TYPE_CHECKING imports

Imports in `if TYPE_CHECKING` blocks give no edge, because pytest does not run them. When `addopts` makes source files test items (`--mypy` and similar), these edges stay.

#### Import roots

Import roots come from these sources:

- the repository root;
- src layouts in `pyproject.toml` (setuptools, hatch, poetry, uv workspace members) and `package_dir` in `setup.cfg`;
- pytest `pythonpath`, the invocation directory of each run and the basedir rule of the `prepend` and `append` import modes;
- `sys.path` edits that soll can evaluate;
- `[plugins.python] roots` in `soll.toml`.

pytest `pythonpath` entries are relative to the directory of the config file, not to the rootdir.

#### Ambiguity and external names

- A name that soll finds in two roots gets an edge to each candidate. The superset is safe.
- A top-level name with no first-party match is external (standard library or third party). The resolver gives `External`.
- A miss below a first-party name is `UnresolvedImport` with a reason. The resolver gives `Unresolved` with the reason `MissingModule`.

soll cannot see each `sys.path` entry. So the resolver runs two more passes for an absolute import. A relative import skips them.

- **Ancestor pass.** It runs for each absolute import. It searches each ancestor directory of the importer that is not a root and that has a package, a namespace directory, a module file or a compiled module (`.so`, `.pyd`, `.pyx`) with the top-level name. Each such directory is a root for that import. Reason: the working directory of `python -m pytest` and the pytest basedir are ancestors of the test file.
- **Repository-wide pass.** It runs only when the first result is `External`, or `Unresolved` with the reason `MissingModule`. It searches each directory of the repository that is not a root and that has a module file, a compiled module or a subdirectory with the top-level name. Reason: a build setting that soll does not read can put such a directory on `sys.path`.

A pass keeps a candidate only when a module on the dotted path has code. The resolver merges the candidates into the first result:

| First result                               | Result after the passes                                                                                                                |
| ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------- |
| `External`                                 | `Unresolved` with the reason `PackageOutsideRoots`, with the candidate files and the compiled candidates. This is a reported superset. |
| `Unresolved` (for example `MissingModule`) | The same reason, with the files of the first result and of the candidates.                                                             |
| `Files` or `Compiled`                      | The files of the first result and of the candidates. A compiled candidate changes `Files` to `Compiled`. No diagnostic.                |

**Rule:** the resolver drops a candidate only when a Python or pytest run shows that the candidate cannot load. So the passes do not skip standard library names, hidden directories, `site-packages`, `node_modules` or directories with an `__init__.py`. Runs showed that a package in each of these places can load.

**Documented limit:** an environment `sys.path` entry, such as `PYTHONPATH`, can shadow an import that a root resolves. The repository-wide pass does not run for that import. So soll gives no edge to a shadowing package in a directory that is not an ancestor of the importer.

#### Stubs and compiled modules

- `.pyi` stubs get no pytest edges.
- A compiled extension with a matching suffix has priority over the `.py` file next to it. soll keeps the `.py` edge and reports the compiled candidate.
- An import that resolves to a `.pyx` or `.so` file in the repository is reported.

### 3. pytest semantics

**Location:** new crate `crates/pytest-config/`, as `jest-config` and `vitest-config`.

#### Config discovery

- Config files: `pytest.toml` and `.pytest.toml` (pytest 9), `pytest.ini`, `.pytest.ini`, `pyproject.toml` (`[tool.pytest.ini_options]` and `[tool.pytest]`), `tox.ini`, `setup.cfg`.
- The nearest directory wins first. The file-name order applies only inside one directory.
- Ini files use iniconfig rules. An inline comment stays in the value.
- soll then reads the ini keys `testpaths`, `python_files`, `norecursedirs`, `pythonpath`, `flake8-extensions` and `addopts`.
- In `addopts`, soll reads `-p` (also `-p no:<name>`), `--import-mode`, `--doctest-modules`, `--doctest-glob`, `-o` and `--override-ini`, `--pyargs`, `--collect-in-virtualenv`, the checker flags (such as `--mypy`, `--ruff` and `--flake8`) and path arguments.
- soll does not read an option file that `addopts` names with `@file`. The config is then not parsed, and its entry gets `runAll`.

#### Test files

- A test file matches `python_files`. A run collects it only below an initial path of the run.
- `testpaths` apply only to a run that starts in the config directory without path arguments. Path arguments in `addopts` replace `testpaths`.
- A run that starts in a lower directory with a config file name collects from that directory, also when the config above sets `testpaths`. Example: a root `pytest.ini` sets `testpaths = tests`. A run in `packages/a`, which has a `pyproject.toml` without a pytest table, uses the root config and collects `packages/a/tests/test_a.py`.
- `test*.txt` files are doctest items by default, also without `--doctest-modules`.
- With `--doctest-modules`, each module is a test file. `conftest.py` is also a doctest source.

#### Edges for each test file

- An edge to each `conftest.py` from its directory up to the repository root.
- An edge to each `conftest.py` that a session of the config loads (`session_conftests`). Its session hooks can act on any test. The CI run loads it through the directory chain of the test files in `args`, or through its own path in `args`. A path argument loads it at startup, and the full run can load it later, during collection (see Projection).
- An edge to each `pytest_plugins` module and each `-p` module.
- An edge to each module of a `pytest11` entry point of a project in the repository (`plugin_modules`). pytest loads these plugins automatically, also from an editable install. soll reads these entry points in `pyproject.toml` (`[project.entry-points]` and `[tool.poetry.plugins]`) and in `setup.cfg` (`[options.entry_points]`).
- Limit: soll does not parse `setup.py`. A `setup.py` that names `pytest11` gives the diagnostic "pytest11 entry points in setup.py are not read" and no edge. Planned, not done: S4.4 (taint and the diagnostic reports) sets `runAll` for each project that has this diagnostic.
- An edge to the config files.
- pytest imports a `pytest_plugins` module of a test module when it collects that test module. An autouse fixture of the plugin then acts on each test that pytest collects after that test module. It does not act on the tests that pytest collected before. Each test file in the session gets an edge to these modules. This is a superset. The CI run loads these modules through `testFiles`, in the collection order of the full run (see Projection).

#### Fixtures

A fixture can come from the test module, a `conftest.py` in the chain, a plugin, any imported module or a base class. File-level import edges already cover all of these sources. Fixture-level precision comes later, after measurement.

#### Projection

`soll affected pytest` gives one entry for each pytest run. A run uses at most one config. Its rootdir is the directory of that config. These runs exist:

- one run for each config that governs its directory;
- a default run at the repository root when no config governs the root. This run uses the default settings. It exists also when nested configs exist, and in a repository without a pytest config.

A test file is in the entry of each run that collects it:

- the run of its governing config (`config_for`): the config in the nearest directory with a config. A `pyproject.toml` without a pytest table counts only when no real config exists above it;
- the run of each config above it whose run collects it;
- the run of each config whose `testpaths` reach it;
- the default run at the repository root, when the root has no config and that run collects the file.

Examples:

- A root `pytest.ini`, a root `conftest.py`, `sub/pytest.ini` and `sub/tests/test_x.py`. A change in `conftest.py` puts `sub/tests/test_x.py` into the entry of `pytest.ini` and into the entry of `sub/pytest.ini`.
- A root `conftest.py`, `tests/test_root.py` and `sub/pytest.ini`, with no root config. A change in `tests/test_root.py` gives the entry `{rootdir: ".", config: null, testFiles: ["tests/test_root.py"]}`.

Each entry has these fields:

| Field       | Content                                                                                                                                                                                                                                                                      |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `rootdir`   | The directory of the config, relative to the repository root. For the default run, `.`.                                                                                                                                                                                      |
| `config`    | The config file, relative to the repository root. For the default run, `null`.                                                                                                                                                                                               |
| `cwd`       | The working directory of the run. It is the same as `rootdir`.                                                                                                                                                                                                               |
| `runAll`    | `true` when all tests of the run must run.                                                                                                                                                                                                                                   |
| `testFiles` | The selected test files, relative to `rootdir`. A file outside `rootdir` starts with `..`. When the entry has a selected file, `testFiles` also has each test file of the run that sets `pytest_plugins`. The files follow the collection order of the full run (see below). |
| `args`      | The pytest arguments of the run, relative to `cwd`.                                                                                                                                                                                                                          |
| `reasons`   | The reasons for `runAll`: `unparsedConfig`, `deletedFile`, `manifestChanged`, `pluginsInNestedConftest` or `hookInNestedConftest` (see "Reasons for `runAll`" below).                                                                                                        |

The output also has a top-level `runAll`. It is `true` when an entry has `runAll`.

`args` has these arguments, in this order:

1. `-c <config file name>`. An entry without a config has `-c /dev/null`.
2. `--rootdir .`
3. `--confcutdir .`, only in the entry without a config.
4. The test files of `testFiles`, in the order of `testFiles`. When `runAll` is `true`, `args` has no path, so the `testpaths` of the config apply.
5. The path of each session `conftest.py` of the run that is not on the directory chain of the test files, relative to `cwd`. `args` has these paths only when it has a test file.

CI runs `cd <cwd> && pytest <args>` for each entry. Reasons:

- pytest resolves path arguments against the working directory, and `testFiles` are relative to `rootdir`.
- Without `-c`, pytest takes the config that is nearest to the path arguments. A nested `pyproject.toml` without a pytest table then becomes the config file.
- An entry with a config has no `--confcutdir`. pytest then uses the confcutdir of the full run: the `--confcutdir` of `addopts`, else the directory of the config, which is `cwd`. pytest puts `addopts` before the CLI arguments, so a `--confcutdir` in `args` overrides the `addopts` value. Example: `pkg/pytest.ini` has `addopts = --confcutdir=..`. The full run in `pkg` loads the root `conftest.py`, and the CI run of the entry also loads it.
- The entry with `-c /dev/null` has `--confcutdir .`. The directory of `/dev/null` is not `cwd`, so pytest needs this argument to use `cwd` as the confcutdir.
- pytest loads only the `conftest.py` files on the directory chain of its path arguments, and the `test*` subdirectories of a directory argument. A session `conftest.py` outside that chain does not load without its path in `args`. Example: `tools/conftest.py` has a `pytest_collection_modifyitems` hook that adds `filterwarnings("error")` to each test, and `tools/` has no test file. A change in `tests/test_root.py` gives the `args` `-c pytest.ini --rootdir . tests/test_root.py tools/conftest.py`. pytest loads a `conftest.py` that is a file argument at startup, its hooks act on the selected tests, and it adds no test. A directory argument also collects the tests of that directory, so `args` has the file path. The full run can load the same `conftest.py` later, during collection. The reasons `pluginsInNestedConftest` and `hookInNestedConftest` cover the cases where this changes the result.
- pytest loads a `pytest_plugins` module only when it imports the test file that sets it. A plugin acts only on the tests that pytest collects after that test file, for example through an autouse fixture. So `testFiles` gets each test file of the run that sets `pytest_plugins` when the entry has a selected file. Example: `tests/test_a.py` sets `pytest_plugins = ["myplug"]`. A change in `tests/test_b.py` gives the `testFiles` `tests/test_a.py` and `tests/test_b.py`.
- `testFiles` and `args` follow the collection order of the full run. The order is the order of the path arguments in `addopts`, else the order of `testpaths`. Inside each of these paths, the order is pytest's name order in each directory, with files and directories in one name order. pytest 8.4.2 and 9.2.0 use this order. Reason: a plugin acts only on the tests that pytest collects after the test file that declares it. So a different order can change the result of a test. A sort by string can give a different order than the full run. Example: `pytest.ini` has `testpaths = tests2 tests1`, and `tests2/test_p.py` sets `pytest_plugins = ["myplug"]`. `myplug` has an autouse fixture that sets `MODE=strict`. A change in `tests1/test_b.py` gives the `args` `-c pytest.ini --rootdir . tests2/test_p.py tests1/test_b.py`. Example: with no `testpaths`, pytest collects `tests/a/test_p.py` before `tests/a-b/test_b.py`, and `args` has the same order. A sort by string puts `tests/a-b/` first, because `-` sorts before `/`.
- The plugin files stay in the collection order. They do not move to the front of `args`, because a plugin fixture can also make a test pass that fails in the full run.
- `-c /dev/null` gives the default run an empty config. So no nested config takes over.

When `testFiles` is empty and `runAll` is `false`, CI does not run pytest for the entry.

##### Reasons for `runAll`

- `unparsedConfig`: soll cannot read the config of the run.
- `deletedFile`: a changed file is not in the graph, for example a deleted file. Each entry gets each `deletedFile` reason, not only the entry of the deleted file. The graph has no node for that file, so soll cannot find the runs that load it.
- `manifestChanged`: a file of the D3 list changed (see D3). No import edge points to these files, and a dependency bump can break any test of the project.
- `pluginsInNestedConftest`: a session `conftest.py` that the full run loads during collection assigns `pytest_plugins`. The full run then fails at collection, because pytest does not support `pytest_plugins` in a non-top-level `conftest.py`. The CI run loads the file at startup and passes. This holds also for a `conftest.py` on the directory chain of a selected test file. The entry gets this reason for each change, also with no selected test file. Example: `tools/conftest.py` sets `pytest_plugins = ['myplug']`, and the root `pytest.ini` has no `testpaths`. A change in `tools/conftest.py` gives `runAll`.
- `hookInNestedConftest`: a session `conftest.py` that the full run loads during collection defines `pytest_addoption` or `pytest_configure`. The CI run calls the hook at startup, and the full run calls it later. Each such `conftest.py` outside the directory chain of the test files gives this reason. A `conftest.py` on the chain gives this reason for `pytest_addoption`, because the full run cannot read an `addopts` option of that hook and exits 4. So the entry gets the `pytest_addoption` reason for each change, also with no selected test file. It gives this reason for `pytest_configure` when a test file of the entry is outside the directory of the `conftest.py`. The full run can collect that test file before it calls the hook, so a strict marker or a value that the test reads at import time can differ. This is a superset: a test file that the full run collects after the hook also gives the reason.

The full run loads a `conftest.py` at startup when it is on the directory chain of an initial path, or in a `test*` directory directly below an initial directory. The initial paths are the path arguments of `addopts`, else `testpaths`, else the directory of the config. A glob in `testpaths` gives only the chain of its static prefix. So soll can mark more `conftest.py` files as loaded during collection. This gives more `runAll` and no missed test. The full run loads each other session `conftest.py` during collection.

### 4. Unanalysable code

soll reports one diagnostic per site in `errors`, with file, line, column, kind and help text. CI fails on a new site. A baseline of known sites keeps the old sites.

#### Site classes (decision D1)

Each site belongs to one of four classes. The class sets the taint rule. A tainted file makes each test that reaches it always selected.

| Class                              | Sites                                                                                                                                                      | Rule                                                                                                                                                                                                            |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1. Bounded computed import         | A literal dotted prefix (f-string or `+`). A package-relative name with a literal or `__package__` anchor. A name from a literal table in the same module. | soll adds edges to each module in the bounded set. No taint.                                                                                                                                                    |
| 2. Parameter-driven import or read | The name or path comes from a function parameter.                                                                                                          | The library file gets no taint. soll adds edges from string literals in test files and `conftest.py` that resolve to a first-party module or a repository file. The site goes into the baseline of known sites. |
| 3. In-memory execution             | `exec` or `eval` of an in-memory string. Writes to `sys.modules`.                                                                                          | Reported. No taint.                                                                                                                                                                                             |
| 4. All other sites                 | See the list below.                                                                                                                                        | The site taints its file.                                                                                                                                                                                       |

Class 4 sites:

- an unbounded computed import (environment, config, user input);
- `spec_from_file_location`, `runpy` or `exec` with a computed path;
- a `sys.path` edit that soll cannot evaluate;
- a `pkgutil` module scan;
- an unresolved read in a test file or `conftest.py`;
- a computed subprocess script path;
- a computed mock target (`patch`, `mock.patch`, `mocker.patch`).

Known gaps of this decision:

- Class 2: a caller that passes a computed value.
- Class 3: an import inside the executed string.

The ground-truth corpus has mutations for these gaps. The mutation check measures them.

#### File reads (decision D2)

- soll turns an evaluable path into a file or directory edge. Evaluable means a literal, a path built from `__file__`, or a name assigned once to one of these.
- Paths built from `tmp_path` or `tempfile` are not repository reads.
- soll reports a reader call with an unresolved path only in test files and `conftest.py`.
- Reads with an unresolved path in production code are a documented gap. The mutation check shows this gap.

#### Subprocess calls

A subprocess call of a repository script with a literal or `__file__` path becomes an edge. A computed path is a class 4 site.

#### File size

soll parses Python files up to 2 MiB, as for JS and TS. A larger file gets `OversizedFile`.

### 5. Python import cycles

**Rule:** an import cycle between Python files is a defect for soll.

- The check reports one diagnostic per cycle, with the member files and the import site of each edge.
- CI fails on a new cycle. CI also fails on a known cycle that gets a new member.
- Edges in the check: each runtime import edge. D8 decides if imports inside functions are part of it.
- Not in the check: `if TYPE_CHECKING` imports and the excluded `__init__.py` edges of section 2.
- D7 decides how to handle existing cycles.
- Cost of the check: one linear pass (Tarjan) over the Python part of the graph, with the existing `cycles.rs` code. S4 measures its time on the synthetic repositories and the public test repositories.
- Cost for the code: each existing cycle needs a baseline entry or a refactor.
- Scope: Python files only.

### 6. Constraints for higher selection

These rules let soll select fewer tests. Each rule has a gain, a cost, a check and a baseline.

#### C1. A shared conftest.py imports no application code

- **Rule:** a `conftest.py` imports only pytest, plugins and test-support modules. Tests import the application modules.
- **Gain:** each test has an edge to each `conftest.py` above it. A module that the root `conftest.py` imports reaches every test. With the rule, a change in that module selects only its importers.
- **Cost:** fixtures that build application objects move into the tests, or into a `conftest.py` next to the tests that use them.
- **Check:** a soll check on the number of application files in the closure of each `conftest.py`. No ruff rule exists.
- **Baseline:** the closure size of each `conftest.py` today. The check fails when a closure grows.

#### C2. Test-support code that soll can analyse

- **Rules:**
  - no `sys.path` edits (use pytest `pythonpath` or a package);
  - literal mock targets, or `patch.object`;
  - data paths built from `__file__` or literals;
  - no computed imports, no `exec` and no `eval`.
- **Gain:** a class 4 site taints its file. A tainted test runs on every change. A tainted shared module makes each test that reaches it run on every change.
- **Cost:** low. One local edit per site.
- **Check:** the diagnostics of section 4. ruff S102 (`exec`) and S307 (`eval`) cover part of it.
- **Baseline:** the baseline of known sites.

#### C3. Tool configuration outside pyproject.toml

- **Rule:** pytest config goes in `pytest.ini` (or `pytest.toml`), ruff config goes in `ruff.toml`, and the other `[tool.*]` tables go in their own files. `pyproject.toml` keeps the project metadata and the dependencies.
- **Gain:** with D3 A, each `pyproject.toml` change selects all tests of the project. With the rule, a tool setting change does not. D3 B gives the same gain without the rule.
- **Cost:** one move per project.
- **Check:** a soll check for `[tool.*]` tables in `pyproject.toml`. No ruff rule exists.
- **Baseline:** not necessary. The move is one change per project.

#### C4. `__init__.py` files have no imports and no code

- **Rule:** an `__init__.py` has only a docstring. No re-exports, no side effects.
- **Gain:** importing `pkg.sub.mod` runs `pkg/__init__.py`. A re-export there makes each importer of any module in `pkg` depend on each re-exported module. With the rule, an importer depends only on the modules it names.
- Symbol-level filtering through a re-exporting `__init__.py` is not safe. An import-time failure in any re-exported module breaks every importer. So this rule is the only safe way to remove that fan-out.
- **Cost:** call sites change from `from pkg import X` to `from pkg.mod import X`. A codemod does most of it. Public library packages need a deprecation step.
- **Check:** a soll check. ruff has no rule for it (F401 flags only unused imports).
- **Baseline:** the list of `__init__.py` files with imports today.

#### C5. No import cycles

- **Gain:** in a cycle of n files, a change in one member selects the dependents of all n members.
- **Cost:** one refactor per cycle (move the shared code into a new module).
- **Check:** the cycle check of section 5. ruff has no cycle rule.
- **Baseline:** see D7.

#### C6. Each first-party package directory has an `__init__.py`

- **Gain:** one resolution candidate instead of one per root, and an exact pytest basedir.
- **Cost:** empty files. Test module names can change.
- **Check:** ruff INP001.
- **Baseline:** ruff per-file ignores.

#### C7. No star imports, no module-level side effects, pytest_plugins and autouse fixtures only in the root conftest.py

- **Gain with file-level edges (D4 A):** none. A star import or a `pytest_plugins` entry gives the same edges as other imports. An autouse fixture is in a `conftest.py` that is already an edge.
- These rules are preconditions for later symbol-level or fixture-level precision. For fixture-level precision, an autouse fixture in the root `conftest.py` reaches every test. So the root-only rule lowers precision there.
- **Check:** ruff F403 and F405 for star imports. The other rules get soll checks only when the precision work starts.

#### Estimated rank

The estimated rank by gain per unit of cost is: C2, C1, C3, C4, C5, C6, C7. The measurements below replace parts of this estimate.

#### Measurements on public repositories

A measurement script built an approximate graph for five public repositories. It used the Python commits of the last 90 days. For each commit, it computed the share of test files that soll selects. The table gives the mean share per commit. The measurement used the rule that each site taints its file (before the D1 classes).

| Repository | Test files | Commits | Mean share | Best constraint | Without any taint |
| ---------- | ---------- | ------- | ---------- | --------------- | ----------------- |
| flask      | 27         | 5       | 1.00       | C4: 0.85        | not measured      |
| httpx      | 31         | 3       | 1.00       | C4: 0.68        | not measured      |
| poetry     | 130        | 49      | 1.00       | none below 1.00 | 0.64              |
| pydantic   | 261        | 175     | 1.00       | none below 1.00 | 0.43              |
| pytest     | 123        | 92      | 0.99       | C1: 0.79        | 0.68              |

Cause of the share of 1.00: one site in a module that every test reaches taints all tests. Examples:

- a lazy loader `__getattr__` with `import_module` over a literal table (`pydantic/__init__.py`);
- `import_module("poetry.console.commands." + name)`;
- `__import__(name)` on a function parameter;
- `exec` of an in-memory string;
- `sys.modules` writes in a shared `conftest.py`.

With the D1 classes, the tests that are always selected drop from 130 to 34 (poetry) and from 1 to 0 (httpx). pydantic, pytest and flask stay at 100%, because of class 4 sites in shared `conftest.py` files and core modules.

These repositories are libraries, and each test imports the package root. The numbers do not predict application code or CI scripts (see D6).

### 7. Crate changes

| Crate           | Change                                                                                                                            |
| --------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `core`          | `Language::Python`                                                                                                                |
| `store`         | `CachedLanguage::Python`, appended to the enum                                                                                    |
| `facts`         | `extract.rs` dispatch (lines 122-131, plus a block next to the Kotlin block at lines 242-262). `cache_convert.rs` (2 match arms). |
| `parser`        | `python.rs`                                                                                                                       |
| `resolver`      | `python.rs` and `python_index.rs`                                                                                                 |
| `graph`         | `reducer/builtins/python.rs`, one line in `builtins/mod.rs`, and the Python cycle check with `cycles.rs`                          |
| `plugin`        | `builtins/python.rs` and `builtins/pytest.rs`                                                                                     |
| `pytest-config` | New crate                                                                                                                         |
| `lockfile`      | `manifest.rs` classifies the Python manifests                                                                                     |
| `cli`           | `diagnose` detects a Python project                                                                                               |

The safety work also changes `facts` and `graph`. Coordinate the line ranges with it before a change in these crates.

### 8. Test strategy

#### Unit and CLI tests

- Each slice writes failing tests first, then the code.
- Unit tests use `MemoryFs` and synthetic sources.
- CLI tests use synthetic git repositories, as `unresolved_evidence_cli_tests.rs` does.

#### Ground-truth corpus and mutation check

- The corpus is a synthetic project with a real pytest suite.
- Each mutation breaks one file: function body, module top level, `__init__.py`, conftest fixture, plugin module, data file, mock target.
- The corpus also has mutations for the known gaps: class 2 callers with a computed value, class 3 imports in an executed string, and production reads with an unresolved path.
- The full pytest run gives the failed test files F. `soll affected` gives the selection S.
- Pass: F is a subset of S for each mutation, or `runAll` is set.
- Failure first: the check runs once without the conftest edges and the string-target edges. It must show misses.
- The check runs in the soll CI with uv.

#### Cycle check tests

- A fixture with a cycle through a function-level import fails (if D8 A).
- The same fixture with the cycle in the baseline passes (if D7 A).
- A new member in that cycle fails.

#### Public repositories

The mutation check runs on 2 or 3 public Python repositories at pinned commits.

### 9. Slices

Each slice is a draft PR to `main`. There are no stacked PRs.

Status: the pytest-config crate (S3) is merged. The parser (S1) and the resolver (S2) are draft PRs.

| Slice                  | Content                                                                                                                                                                | Dependencies                       |
| ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| S1 Language and parser | Import forms, literal dynamic forms, string targets, path references, diagnostic sites with their D1 class.                                                            | None                               |
| S2 Resolver            | Roots, packages, the `__init__.py` chain with the ancestor exception, namespace packages, src layout, relative imports, string names with dashes, compiled candidates. | None                               |
| S3 pytest-config crate | Config discovery, test files, doctest files, conftest chain, plugins, session-wide plugins, basedir.                                                                   | None                               |
| S4 Wiring              | Facts dispatch, graph reducer, pytest plugin, diagnostics with taint, cycle check, manifest deopt, CLI tests, mutation check.                                          | S1 to S3 merged. D3 to D8 decided. |
| S5 Proof               | The mutation check on public repositories.                                                                                                                             | S4                                 |

S4 has these parts:

| Part | Content                                                 |
| ---- | ------------------------------------------------------- |
| S4.1 | Facts dispatch and the Python import reducer.           |
| S4.2 | pytest edges and the `soll affected pytest` projection. |
| S4.3 | Manifest deopt (D3).                                    |
| S4.4 | Taint and the diagnostic reports.                       |
| S4.5 | The cycle check and the mutation check.                 |

S1, S2 and S3 run in parallel and share no files. They do not depend on D3 to D8. Work on S4 can start on a local branch with S1 to S3. The S4 PR opens after S1 to S3 merge.

## Decisions

| ID  | Topic                                            | Decision                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| --- | ------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D1  | Which unanalysable sites taint their file        | Classes 1 to 4 of section 4                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| D2  | Where soll reports reads with an unresolved path | Only in test files and `conftest.py`. Production reads are a documented gap.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| D3  | Changes to Python manifests and config files     | A. A change to `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt` (for example `test-requirements.txt` and `dev-requirements.txt`), each `.txt` and `.in` file at any depth below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions` or `mise.toml` selects all tests of that Python project. |
| D4  | Precision                                        | A. File-level edges only. No symbol filter through `__init__.py` re-exports.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| D5  | Consumer interface                               | A. The consumer interface is `soll affected pytest`. No PyPI plugin package.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| D6  | Measurement on application code                  | A. A read-only measurement ran on private application code. Its numbers stay private.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| D7  | Existing Python import cycles                    | A. Existing cycles go into a baseline. CI fails on a new cycle or a new member.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| D8  | Edges in the cycle check                         | A. The cycle check counts each runtime import, also imports inside functions.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

### D3. Changes to Python manifests and config files

- **Decision:** A. A change to `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt` (for example `test-requirements.txt` and `dev-requirements.txt`), each `.txt` and `.in` file at any depth below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions` or `mise.toml` selects all tests of that Python project.
- **Reason:** A is safe and simple. A precise diff waits until a replay shows how often A fires.

Files: `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt` (for example `test-requirements.txt` and `dev-requirements.txt`), each `.txt` and `.in` file at any depth below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions`, `mise.toml`.

Code: the projection sets `runAll` with the reason `manifestChanged`. The file list is `PYTHON_MANIFESTS` in `crates/plugin/src/builtins/pytest/manifest.rs`. A `.txt` or `.in` file at any depth below a directory named `requirements` matches. This is a superset of a direct child, because no Python run shows that `pip -r` cannot read a nested file.

Scope: a changed file of the list in directory D sets `runAll` for each entry whose rootdir is D or below D. It also sets `runAll` for the entry of the run that governs D, which is the entry with the nearest rootdir at or above D. When no entry matches these two rules, it sets `runAll` for each entry. A deleted file of the list has no node, so the `deletedFile` rule sets `runAll` for each entry.

- **A:** select all tests of that Python project. This is the deopt that `package.json` uses (see `f1-lockfile-deopt.md`).
- **B:** a precise diff (distribution names to import names, pytest section diff).

### D4. Precision

- **Decision:** A. File-level edges only. No symbol filter through `__init__.py` re-exports.
- **Reason:** An import-time failure in any re-exported module breaks every importer, so a symbol filter can miss tests.

- **A:** file-level edges only.
- **B:** symbol-level edges through `__init__.py` re-exports, as for TypeScript barrels.

Related facts: an import-time failure in any re-exported module breaks every importer (see C4). The TypeScript barrel filter dropped dependent tests in 7 synthetic cases.

### D5. Consumer interface

- **Decision:** A. The consumer interface is `soll affected pytest`. No PyPI plugin package.
- **Reason:** The projection needs no second package, no release and no version pin.

- **A:** the `soll affected pytest` projection.
- **B:** a pytest plugin package on PyPI that calls soll.

### D6. Measurement on application code

- **Decision:** A. A read-only measurement ran on private application code. Its numbers stay private.
- **Reason:** The public numbers come from libraries and do not predict application code.

The public measurements come from libraries. They do not predict application code or CI scripts.

- **A:** run the read-only measurement script on an application codebase before S4. Use the numbers to rank section 6 and to set the S4 priorities.
- **B:** start S4 with the public numbers only.

### D7. Existing Python import cycles

- **Decision:** A. Existing cycles go into a baseline. CI fails on a new cycle or a new member.
- **Reason:** The check can start now, and the baseline stops new cycles while teams fix the old cycles.

- **A:** a baseline with the member set of each cycle. CI fails on a new cycle or a new member. A cycle that loses members updates the baseline.
- **B:** fix first. The Python cycle check starts after each cycle is removed.

### D8. Edges in the cycle check

- **Decision:** A. The cycle check counts each runtime import, also imports inside functions.
- **Reason:** A function-level import also runs in the tests, so a cycle through it also widens the selection.

- **A:** each runtime import, also imports inside functions.
- **B:** module-level imports only, as pylint `cyclic-import` does.

Impact of A: a function-level import that works around a cycle today also fails the check.
