# Brief: Python Support

This document is the design. The code and its tests are the authority: when the text and the code differ, the code is right.

## Problem Statement

soll supports TypeScript and JavaScript, Kotlin, PHP, Rust and GitHub Actions workflows. It cannot analyse Python projects. A Python team cannot use soll to select the pytest tests that a change affects.

Python is harder to analyse than the current languages. An import runs code in each package on the path. pytest loads files that no import names, such as `conftest.py` files and plugins. Test code often uses computed imports, string mock targets and file reads. soll must find these dependencies, or it must report the sites that it cannot analyse.

## Goal

- Build a file-level import graph for Python projects.
- Select the pytest test files that a change affects, with no false negatives.
- Report each site that soll cannot analyse, with the error code, file, line, column and message. In the output of `soll affected` and `soll affected pytest`, a class 4 report also has help text. In the output of `soll affected pytest`, an unknown long `addopts` option goes into `warnings`, not into `errors`. Plain `soll affected` does not print it. An unknown short option, for example `-n` of pytest-xdist, gives no warning. `soll check` and `soll inspect` put each diagnostic into `errors` with the code `DIAGNOSTIC` and no help.
- Report Python import cycles as a soll check.
- Give a list of code constraints that let soll select fewer tests, with measured numbers.

## Background

- A new language touches the core `Language` enum, the parser, the facts dispatch, the cache enum, a resolver, a graph reducer and a plugin. PHP and Kotlin use this path.
- The safety work reports each unresolved import as `UnresolvedImport` in `errors`, with file, line and column. `--strict` fails on it. Python reports use the same channel. In the output of `soll affected`, a report of an unresolved Python import also has help text.
- `crates/graph/src/cycles.rs` has `detect_cycles` and `cycles_to_diagnostics`. The Python cycle check calls `detect_cycles`. No step calls `cycles_to_diagnostics`.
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

**Location:** `crates/parser/src/python.rs` and the modules in `crates/parser/src/python/` (`extract.rs`, `analysis.rs` and `calls.rs` are the main ones)

The parser makes an import record for each of these forms:

| Form            | Example                                |
| --------------- | -------------------------------------- |
| Plain import    | `import a.b.c`                         |
| Aliased import  | `import a.b as x`                      |
| From import     | `from a.b import c`                    |
| Star import     | `from a import *`                      |
| Relative import | `from . import x`, `from ..p import y` |

Imports at any depth become records. This includes imports in functions, in `try`/`except ImportError` blocks and in `if TYPE_CHECKING` blocks.

These literal dynamic forms become edges. The list gives the main forms. The full list is in `Extractor::call` and `Extractor::assignment` (for `pytest_plugins = ...`), and in the functions that they call, in `crates/parser/src/python/calls.rs`. The resource readers are in `crates/parser/src/python/resources.rs`. The subprocess scan is in `crates/parser/src/python/commands.rs`.

- `importlib.import_module("a.b")`
- `import_module(".c", package=__package__)`
- `__import__("a")`. With a `fromlist`, each literal name of the list also gives an edge to `a.<name>`
- `pytest.importorskip("a")`
- `importlib.util.find_spec("a.b")`
- `pkgutil.resolve_name("a.b:f")`
- `runpy.run_module("a.b")`
- `python -m a.b` in a subprocess call
- `exec`, `eval` and `compile` of a literal string, for the imports in that string
- `pytest_plugins = [...]`, `pytest_plugins = "a,b"` (a comma string is split) and `pytest_plugins.append`, `.insert` and `.extend`
- the package argument of `importlib.resources.files` (also `importlib_resources`)
- the package argument of the legacy readers `read_text`, `read_binary`, `open_text`, `open_binary` and `path` of these two modules
- the package argument of `pkgutil.get_data` and of `pkg_resources.resource_filename`, `resource_string` and `resource_stream`

An edge of the resource forms has a raw specifier, as the other forms of this list. A resource form also gives the path references of section 4.

These string module targets become edges. The list gives the main forms. The full list is the function `target_call` in `crates/parser/src/python/calls.rs`.

- `mock.patch("a.b.f")` and `patch("a.b.f")` alone
- `mocker.patch(...)` and the same call on `class_mocker`, `module_mocker`, `package_mocker` and `session_mocker`
- `patch.dict("a.b.d", ...)` and `patch.multiple("a.b", ...)`
- `.setattr("a.b.f", v)` and `.delattr("a.b.f")` on any receiver, for example `monkeypatch.setattr`

On Python 3.12, `mock.patch("a.pk.K.f")` also imports `a/pk/K.py` when that file exists. soll adds an edge to each prefix of the target that is an existing module.

A directory name with a dash is not valid in an `import` statement. String imports (`import_module`, `mock.patch`) can still import it. The resolver accepts these names for string targets.

The parser also records path references and each unanalysable site of section 4.

#### Doctest examples

**Location:** `crates/facts/src/python.rs` and `crates/facts/src/extract.rs`

pytest runs the examples of a doctest. An example can load a module, read a file or run code that soll cannot analyse. So the facts read the imports, the path references and the sites of doctest examples:

- Sources: each Python file, `conftest.py` included, and each `.txt`, `.rst` and `.md` file. An example is a `>>>` line with its `...` lines.
- soll reads the examples of a Python file without a check of `--doctest-modules`. This is a superset.
- Each import of an example resolves like an import of its file. A change of the imported module selects the doctest file.
- In a Python file, the path references and the sites of the examples join those of the code. They get the same edge, taint and report rules as the code. A text file keeps the path references and the sites of its examples with the same rules.
- A site of unknown reach in an example (section 4, class 4) taints the file and gives a report. The report has the line and column of the site in the file.
- An unresolved reader call in a doctest text file counts as a site of unknown reach, as in a test-named `.py` file. pytest collects a text file as a test item. An unresolved reader call in an example of another `.py` file gives no report. It taints the file only when a pytest run collects the file (see D2). With `--doctest-modules`, the module is a test file, so a run collects it.
- A text file with at least one doctest import, path reference or site gets the Python category and a Python fact. A text file without these gets no fact.
- A text file above the parse limit with the text `>>>` anywhere in the file gets the fact `python.oversized`. The report follows the rule of an oversized `.py` file (see "File size"). The limit is 2 MiB, or 100 KiB when a fact collector claims the file. A text file above the limit without the text `>>>` has no example that pytest can run, so it gets no fact.
- A text file with a doctest fact counts as a Python file for the taint (see section 4). A repository with such a text file and no `.py` file has pytest projects.
- An example with a syntax error that the parser reports is skipped. It gives no import, no path reference, no site and no report.
- pytest collects `test*.txt` files and the `--doctest-glob` patterns as doctest files. A `.txt` or `.rst` file that is an initial path is also a doctest file. A text file that pytest does not collect gets edges that select nothing.

### 2. Module resolution

**Location:** `crates/resolver/src/python.rs`, `crates/resolver/src/python_index.rs`, `crates/resolver/src/python_startup.rs`

#### Package chain

- `import a.b.c` runs `a/__init__.py`, `a/b/__init__.py` and `a/b/c.py`. The importer gets an edge to each file.
- Exception: the importer gets no edge to the `__init__.py` of a package that contains the importer. Python ran that file before the importer. Each test file and `conftest.py` gets edges to its own package chain. This rule prevents false cycles.
- `from a.b import c` gives an edge to `a/b/c.py` and to `a/b/c/__init__.py`, for each one that exists. If neither exists, `c` is an attribute of `a/b/__init__.py`.
- Namespace packages (no `__init__.py`) merge their portions over all roots.

#### TYPE_CHECKING imports

Imports in `if TYPE_CHECKING` blocks give no edge, because pytest does not run them. These edges never stay, also when `addopts` makes source files test items. `--mypy` and `-p pytest_mypy` give `runAll` with `checkerPlugin` (see "Reasons for `runAll`"). Other checker flags check each file alone, so they need no import edge.

#### Import roots

`PythonRoots::discover` reads the project files `pyproject.toml`, `setup.cfg`, `setup.py` and `hatch.toml`. Import roots come from these sources:

- the repository root;
- each directory with a project file, and its `src` directory when it exists (`PROJECT_FILES`);
- each uv workspace member (`[tool.uv.workspace] members`), with its `src` directory;
- `package-dir` of `[tool.setuptools]` and `package_dir` of `setup.cfg`;
- `packages.find.where` of setuptools, in `pyproject.toml` and `setup.cfg`;
- the maturin `python-source`, the uv_build `module-root` and the pdm `package-dir`;
- the hatch `sources`, `dev-mode-dirs`, `force-include` and `packages` settings, and the poetry `packages` setting;
- the scikit-build `wheel.packages` setting, and the `python` directory when `scikit_build_core.build` is the backend and the setting is absent;
- pytest `pythonpath`, the invocation directory of each run and the basedir rule of the `prepend` and `append` import modes;
- `sys.path` edits that soll can evaluate;
- the directory of a file with an `if __name__ == "__main__"` guard. This directory is a root for each file in it and below it.

Discovery gives the error `WorkspaceDiscoveryFailed` in these cases:

- the build backend is not one that soll reads (`setuptools.build_meta`, `setuptools.build_meta:__legacy__`, `poetry.core.masonry.api`, `hatchling.build`, `maturin`, `uv_build`, `pdm.backend`, `scikit_build_core.build` and `flit_core.buildapi`);
- a `setup.py` has the text `package_dir`, because soll does not run `setup.py`;
- a package setting maps a package to a directory with another name;
- a `pyproject.toml` or a `hatch.toml` does not parse, or a workspace member pattern does not parse.

A relative root setting that goes above the repository root adds no root and gives no error. An absolute root setting is read as relative to the project directory.

A project file that soll cannot read gives the error `IoError`, not `WorkspaceDiscoveryFailed`.

The pytest config reader also gives `WorkspaceDiscoveryFailed`, with the message prefix `pytest configuration:`. Examples are an unknown long `addopts` option, an `addopts` option file (`@file`) and a `--pyargs` entry that soll cannot find. In the output of `soll affected pytest`, an unknown long `addopts` option goes into `warnings`.

The message of the first two cases asks the user to give the source directories as extra roots. soll reads no `[plugins.python]` table. `PythonRoots::discover` accepts extra roots, but no caller gives any.

pytest `pythonpath` entries are relative to the directory of the config file, not to the rootdir.

#### Ambiguity and external names

- A name that soll finds in two roots gets an edge to each candidate. The superset is safe.
- A name is first-party only when a level of its walk has a file with code. A namespace directory alone does not count. So `import tests.missing` gives `External` when `tests/` has no `__init__.py`. A relative import is always first-party.
- A top-level name with no first-party match is external (standard library or third party). The resolver gives `External`.
- A miss below a first-party name is `UnresolvedImport` with a reason. The resolver gives `Unresolved` with one of these reasons: `MissingModule`, `EmptyModuleName`, `BeyondTopLevelPackage` or `PackageOutsideRoots`.

soll cannot see each `sys.path` entry. So the resolver runs two more passes. The first pass is for an absolute import only. The second pass follows one rule for each import form.

- **Ancestor pass.** It runs for each absolute import. It searches each ancestor directory of the importer that is not a root and that has a package, a namespace directory, a module file or a compiled module (`.so`, `.pyd`, `.pyx`) with the top-level name. Each such directory is a root for that import. Reason: the working directory of `python -m pytest` and the pytest basedir are ancestors of the test file.
- **Repository-wide pass.** The walk of the dotted path in the roots records each module that the roots do not settle. A module is not settled when the roots give it no file with code: it is absent, or it is only a namespace directory. The pass searches each directory of the repository that is not a root. It keeps a directory only when the directory has one of the recorded modules. Reason: a build setting that soll does not read can put such a directory on `sys.path`.

The walk records these modules:

- Absent module: the first module of the path. For an absolute import, this is the top-level name.
- A level that the roots have only as a namespace directory: the dotted path to the first such level. A regular package at that level outside the roots loads first. A namespace directory there is one more portion.
- A from-import name that the roots lack, or that they have without code: that submodule. This applies to a package with code.
- A segment of an attribute target (`mock.patch` and similar), when the part before it has code: the dotted prefix up to the first segment that the roots lack.
- `<package>.__main__` of `python -m` and `runpy.run_module`, when the package is a directory and the roots have no `__main__` in it.
- A star import of a package with code: the package.

A relative import uses the same walk, from the package of the importer. Each ancestor directory of that package is an entry, a possible `sys.path` entry. The entry rule (an owner decision of 2026-12-19) is: each entry contributes what the written absolute import of its name contributes from the same importer. The exception is the files that ran before the importer: the importer itself and the `__init__.py` of each package that contains it.

The rule has three cases:

- **Root entry.** The roots walk already ran. The entry gets the ancestor pass for the absolute name. It also gets the repository-wide pass with the modules that the walk of the importer's package recorded.
- **Entry that is not a root, with a top-level name that a root has.** The resolver treats the import as an absolute import of the same form. It resolves the import in the roots. It runs the ancestor pass and the repository-wide pass with the modules that the absolute walk recorded.
- **Entry that is not a root, with a top-level name that no root has.** A directory takes part when it has a module that the walk of the importer's package recorded. Each other directory outside the roots with a target module also takes part when the package of the importer can extend its `__path__` (see the extension check). "Other" means other than the entry directory. The entry directory gives no candidate in this step, but the extension check reads its `__init__.py` files like those of any directory outside the roots. The target modules are the specifier, when it has a module part, and `<specifier>.<name>` for each from-import name.

Pytest runs gave the reason for the extension check. When the package of the importer is first on `sys.path`, the `__init__.py` of a sibling package with the same name does not run. When that sibling package is first and extends its `__path__`, a file below it can load for a relative import. The check is a property of the other directories. It does not depend on what the walk of the importer's own directory found.

**Extension check.** Take each directory outside the roots that has the top-level name. The package can extend its `__path__` when the package chain in one such directory can extend it. The check reads each `__init__.py` of the package chain in that directory. The chain runs from the top-level package in that directory down to the package of the importer. An `__init__.py` can extend the path in these cases:

- its text has `__path__`, `extend_path`, `declare_namespace` or `submodule_search_locations` (a case-sensitive substring match);
- a module that it imports, or a repository file that it runs, can extend the path. A file that it runs is a `runpy`, file read or `spec_from_file_location` reference. The check does not follow a type-only import. The `__init__.py` is depth 0, and the check follows these imports to a depth of 4;
- it imports a module of the repository index that has no source file or that has a compiled candidate;
- it is opaque (see the provider below).

The provider (`followed_file` in the Python reducer) gives the imports of a file. Each fact that the provider cannot evaluate counts as "can extend":

- a file without facts, a file that is not a `.py` file and a file above the parse limit;
- a file with any site. The match over the site kinds is exhaustive, and no site kind counts as complete;
- a file with a star import;
- a file that loads a repository file that is not anchored at its own directory.

Without `PythonResolver::reading_files(root, vfs)` or without the provider (`with_import_records`), each package outside the roots can extend the path. A package with a compiled candidate can always extend it. This is a superset. A namespace directory has no `__init__.py`, so it takes part only through a module that the walk recorded.

Limits of the extension check:

- a third-party helper module that extends the path. The check does not follow a module outside the repository index;
- a `__path__` name that the code builds at run time, for example with `getattr`;
- an extension at import depth 5 or deeper.

The walk of the importer's own directory still gives the recorded modules to each case. A module that the roots settle records nothing, so those recorded modules then add no directory. This is the only dependence on that walk. It adds no filter that removes a candidate of the written absolute import. Star imports and module targets (`from .ext import *`, `import_module(".ext")`) follow the same rule. Their only target module is the specifier. `from . import *` has no module part, so it has no target module.

Both passes skip a top-level name that Python loads at startup (for example `sys`, `time`, `builtins` and `__main__`). No directory of `sys.path` can replace them. Pytest runs and startup lists showed this.

A candidate must resolve to at least one file or compiled module. The resolver merges the candidates into the first result:

| First result                               | Result after the passes                                                                                                                                          |
| ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `External`                                 | With a candidate file or compiled candidate: `Unresolved` with the reason `PackageOutsideRoots`, with these paths. This is a reported superset. Else `External`. |
| `Unresolved` (for example `MissingModule`) | The same reason, with the files of the first result and of the candidates.                                                                                       |
| `Files` or `Compiled`                      | The files of the first result and of the candidates. A compiled candidate changes `Files` to `Compiled`. No diagnostic.                                          |

**Rule:** the resolver drops a candidate only when a Python or pytest run shows that the candidate cannot load. So the passes do not skip standard library names (except the startup names above), hidden directories, `site-packages`, `node_modules` or directories with an `__init__.py`. Runs showed that a package in each of these places can load.

**Documented limit:** an environment `sys.path` entry, such as `PYTHONPATH`, can shadow a regular package or a module file that a root resolves. The roots settle that import, so the repository-wide pass records no module and adds no directory. soll then gives no edge to a shadowing package in a directory that is not an ancestor of the importer. A namespace package of the roots is not in this limit, because the roots do not settle it.

#### Stubs and compiled modules

- A `.pyi` stub gets no import edge. With a checker flag in `addopts`, soll makes a `.pyi` file a test item. Some checkers collect only `.py` files, so this is a superset.
- A compiled extension with a matching suffix has priority over the `.py` file next to it. soll keeps the `.py` edge.
- An import with a compiled candidate (`.pyx`, `.so` or `.pyd`) gets edges to the compiled file and to the `.py` file. It gives no report.

### 3. pytest semantics

**Location:** new crate `crates/pytest-config/`, as `jest-config` and `vitest-config`.

#### Config discovery

- Config files: `pytest.toml` and `.pytest.toml` (pytest 9), `pytest.ini`, `.pytest.ini`, `pyproject.toml` (`[tool.pytest.ini_options]` and `[tool.pytest]`), `tox.ini`, `setup.cfg`.
- The nearest directory wins first. The file-name order applies only inside one directory.
- Ini files use iniconfig rules. An inline comment stays in the value.
- soll then reads the ini keys `testpaths`, `python_files`, `norecursedirs`, `pythonpath`, `flake8-extensions` and `addopts`.
- In `addopts`, soll reads `-p`, `--import-mode`, `--doctest-modules`, `--doctest-glob`, `-o` and `--override-ini`, `--pyargs`, `--collect-in-virtualenv`, the checker flags (such as `--mypy`, `--ruff` and `--flake8`) and path arguments. A `--mypy` option or `-p pytest_mypy` gives `runAll` with the reason `checkerPlugin` (see "Reasons for `runAll`"). The checker flags make source files test items. `-p pytest_mypy` does not make source files test items. It gives `runAll` with `checkerPlugin`. soll records `-p no:<name>`, but no step uses it, so it has no effect.
- soll reads `--doctest-glob` only from `addopts`. pytest 9.2.0 has no ini key `doctest_glob`. A tracked file that a `--doctest-glob` pattern matches and that has a suffix other than `.txt`, `.rst` and `.md` gives an error report on the config file. soll does not read the examples of such a file. Each entry that collects the file gets `runAll` with the reason `doctestFileUnread`, for each change. A `.py` file that the pattern matches also counts. Each pair of a config and a matching file gives one error, and each file gives one reason (limit L11).
- soll does not read an option file that `addopts` names with `@file`. soll still reads the other settings of the config. The entry gets `runAll` with the reason `unparsedConfig`.

#### Test files

- A test file matches `python_files`. A run collects it only below an initial path of the run.
- `testpaths` apply only to a run that starts in the config directory without path arguments. Path arguments in `addopts` replace `testpaths`.
- A run that starts in a lower directory with a config file name collects from that directory, also when the config above sets `testpaths`. Example: a root `pytest.ini` sets `testpaths = tests`. A run in `packages/a`, which has a `pyproject.toml` without a pytest table, uses the root config and collects `packages/a/tests/test_a.py`.
- `test*.txt` files are doctest items by default, also without `--doctest-modules`.
- With `--doctest-modules`, each module is a test file. `conftest.py` is also a doctest source. `__main__.py` is not a doctest source. A `setup.py` whose text has `setuptools` or `distutils` is not one either.
- A run does not walk a directory that `norecursedirs` matches surely. A pattern without `/` matches surely when it matches the directory name. A relative pattern with `/` matches surely when it matches the end of the path. This means the last whole components of the path relative to the repository root. The `*` can cross `/`. An absolute pattern never counts. A run does not walk a virtualenv directory either: a directory with `pyvenv.cfg` or `conda-meta/history`, unless `--collect-in-virtualenv` is set. A file below such a directory is not collected.
- A `norecursedirs` match does not stop the walk of an initial path that is a directory. It stops only the directories below it, as in pytest. A file that is itself an initial path is collected, also when its directory is not walked. A `.py` file that is an initial path is a test file whatever `python_files` says. pytest can collect a file that is an initial path inside a directory that is also an initial path only when `python_files` matches it. soll lists it anyway. This is a superset. A `.txt` or `.rst` file that is an initial path is a doctest file.
- soll takes the union of pytest 8 and pytest 9. pytest 8 reads only `pytest.ini`, `.pytest.ini`, `[tool.pytest.ini_options]`, `tox.ini` and `setup.cfg`. pytest 9 also reads `pytest.toml`, `.pytest.toml` and `[tool.pytest]`. A file is a test file when either version collects it.
- soll reads `-o` and `--override-ini` in `addopts` as a second settings set. A file is a test file when the settings with the override or the settings without it collect it.

#### Edges for each test file

- An edge to each `conftest.py` from its directory up to the repository root.
- An edge to each `conftest.py` that a session of the config loads (`session_conftests`). Its session hooks can act on any test. The CI run collects like the full run up to pytest's deselect step, so it loads each of these files at the same time as the full run (see Projection).
- An edge to each `pytest_plugins` module and each `-p` module. `pytest_plugins = []` gives no edge, because pytest loads no module. A list with only unbounded computed entries gives no edge. Each computed entry gives a site by its class (D1). A class 1 entry adds edges to each module of its bounded set.
- An edge to each module of a `pytest11` entry point of a project in the repository (`plugin_modules`). pytest loads these plugins automatically, also from an editable install, in each run of the environment. So each test file of each run gets an edge to these modules, also a test file of another project. One classifier (`crates/pytest-config/src/entry_points.rs`) serves the reader and the change detector. The reader resolves these tables: `[project.entry-points]`, `[tool.poetry.plugins]` and `[tool.flit.entrypoints]` in `pyproject.toml`, and `[options.entry_points]` in `setup.cfg`. A table with only other groups, such as `console_scripts`, declares no plugin.
- The classifier flags these forms and does not read them. Each flagged file gives a diagnostic and the reason `unreadEntryPoints` to each entry, not only to the entries of its project (rule B, see "Reasons for `runAll`"). Reason: soll does not model environments, and an installed plugin acts in each run of its environment. The forms are:
  - `entry_points` in `[options]` of `setup.cfg`, inline or as `file:`;
  - `dynamic = ["entry-points"]` in `pyproject.toml`;
  - each `pytest11` in the text that the reader does not turn into modules. The check counts each occurrence of the string, also in a longer name, a comment or another group, for example `pytest11tool` in `console_scripts`. The count ignores the case of the letters. A read table counts against the count only when its key is exactly `pytest11`. In `pyproject.toml` this is the decoded TOML key, so `"\u0070ytest11"` is read. In `setup.cfg` it is the key without the spaces around it. A key in another case, for example `PYTEST11`, flags the file, and soll does not read its modules. A read table does not turn off this check. Example: a `setup.cfg` has a read `[options.entry_points]` table and a `pytest11` in an `[entry_points]` section. The file is flagged. soll still keeps the modules of the read table;
  - a read table that is invalid;
  - a `setup.py` with the word `pytest11` or `entry_points`. soll does not parse `setup.py`;
  - a `pyproject.toml` or `setup.cfg` that soll cannot parse.
- A changed file that can declare `pytest11` entry points has the reach of an installed plugin (rule B). The change can add, retarget or remove an entry point, and no test file has an edge to the manifest. So the projection sets `runAll` with the reason `entryPointsChanged` for each entry, not only for the entries of its project. The classifier checks the old text and the new text, so a change that removes the group counts. It reads the old text from the base revision, as for D3. A `pyproject.toml` or `setup.cfg` with only other groups in a read table does not count. A flagged form with only other groups, such as an inline `entry_points` in `[options]` with only `console_scripts`, counts. A file that a flagged declaration names also counts as an entry-point manifest. Examples: `file: ep.cfg` in `setup.cfg`, and `[tool.setuptools.dynamic] entry-points = {file = [...]}` in `pyproject.toml`. Limits:
  - a `setup.py` without the words `pytest11` and `entry_points` is not detected, for example `setup(**cfg)`;
  - soll does not read a checked-in `entry_points.txt` of an `.egg-info` or `.dist-info` directory. pytest loads it when its directory is on `sys.path`, for example with `python -m pytest`.
- An edge to the config files. An edge also goes to the config files of the checkers that `addopts` enables, for example `.flake8` and `mypy.ini`. A file that `--mypy-config-file` names gets no edge. That entry has `runAll` with `checkerPlugin`. An edge also goes to each `@file` option file that `addopts` names.
- pytest imports a `pytest_plugins` module of a test module when it collects that test module. An autouse fixture of the plugin then acts on each test that pytest collects after that test module. It does not act on the tests that pytest collected before. Each test file of each run gets an edge to each test file that sets `pytest_plugins`, and through it to these modules. This declaration edge has the kind `EdgeKind::PluginDeclaration` and no raw specifier. An import statement or a path reference to the declaring file keeps its own edge. Taint that runs at test time does not cross the declaration edge (see "Site classes"). The edge selection is a superset. The CI run collects each test file of the run, also a deselected one, so pytest imports these modules in the same order as in the full run (see Projection).

#### Fixtures

A fixture can come from the test module, a `conftest.py` in the chain, a plugin, any imported module or a base class. File-level import edges already cover all of these sources. Fixture-level precision comes later, after measurement.

#### Projection

`soll affected pytest` gives one entry for each pytest run, in the array `data.projects`. A run uses at most one config. Its rootdir is the directory of that config. These runs exist:

- one run for each config that governs its directory;
- a default run at the repository root. It exists only when the repository root has no config. It uses the default settings. It exists also when nested configs exist, and in a repository without a config file. A repository with no config and no test file has no entry for the default run.

A root `tox.ini` without `[pytest]` and a root `setup.cfg` without `[tool:pytest]` are not configs. So the default run exists. A root `pyproject.toml` is a config also without a pytest table. It governs the root, so the root has no default run. The entry of that run has `config: "pyproject.toml"` and the default settings. A root `pyproject.toml` that does not parse and has no `[tool.pytest` text is not a config. So the default run exists.

A test file is in the entry of each run that collects it:

- the run of its governing config (`config_for`): the config in the nearest directory with a config. A `pyproject.toml` without a pytest table counts only when no real config exists above it. A file of the governing config that its run does not collect is listed, and the run deselects all items. An entry with the reason `unparsedConfig` lists no test file of its own config, and it has `runAll`;
- the run of each config above it whose run collects it;
- the run of each config whose `testpaths` reach it;
- the default run at the repository root, when the root has no config and that run collects the file.

Examples:

- A root `pytest.ini`, a root `conftest.py`, `sub/pytest.ini` and `sub/tests/test_x.py`. A change in `conftest.py` puts `sub/tests/test_x.py` into the entry of `pytest.ini` and into the entry of `sub/pytest.ini`.
- A root `conftest.py`, `tests/test_root.py` and `sub/pytest.ini`, with no root config. A change in `tests/test_root.py` gives the entry `{rootdir: ".", config: null, testFiles: ["tests/test_root.py"]}`.

Each entry has these fields:

| Field       | Content                                                                                                                                                                                                                                                                                                                            |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `rootdir`   | The directory of the config, relative to the repository root. For the default run, `.`.                                                                                                                                                                                                                                            |
| `config`    | The config file, relative to the repository root. For the default run, `null`.                                                                                                                                                                                                                                                     |
| `cwd`       | The working directory of the run. It is the same as `rootdir`.                                                                                                                                                                                                                                                                     |
| `runAll`    | `true` when all tests of the run must run.                                                                                                                                                                                                                                                                                         |
| `testFiles` | The selected test files, relative to `rootdir`. soll sorts them by the path from the repository root before it makes the paths relative. A file outside `rootdir` starts with `..`.                                                                                                                                                |
| `args`      | The pytest arguments of the run, relative to `cwd`. They have no path argument (see below).                                                                                                                                                                                                                                        |
| `reasons`   | The reasons for `runAll`. Each reason has a `kind` and a `path`: `unparsedConfig`, `deletedFile`, `manifestChanged`, `unreadEntryPoints`, `entryPointsChanged`, `afterDeselectHook`, `testFilesOutsideRootdir` or `doctestFileUnread`. The reason `checkerPlugin` has a `kind` and an `option` (see "Reasons for `runAll`" below). |

The entries are in the array `projects` under `data`. The output also has a top-level `runAll` next to `projects`. It is `true` when an entry has `runAll`.

The output also has a `warnings` array next to `errors`. An unknown long `addopts` option goes into `warnings`, not into `errors`, because it does not change the selection. An unknown short option gives no diagnostic. So `--strict` does not fail on it. The other diagnostics stay in `errors`.

`args` has these arguments, in this order:

1. `-c <config file name>`. An entry without a config has `-c /dev/null`.
2. `--rootdir .`
3. `--confcutdir .`, only in the entry without a config.
4. `--deselect <node id>::` for each node id of the run that has no file in `testFiles`, once per node id. The order is the byte order of the node ids, so `::` sorts first. The node id of a file inside the rootdir is its path relative to the rootdir. A file outside the rootdir has another node id (see Rule A). `args` has these arguments only when `runAll` is `false` and `testFiles` is not empty. So an entry with `runAll` has no `--deselect`.

`args` has no path argument. So pytest applies the `testpaths` or the path arguments of `addopts`, else the working directory, as in the full run.

CI runs `cd <cwd> && pytest <args>` for each entry. When an entry has `--deselect` and pytest exits with code 5, CI treats this as a pass. pytest exits with 5 when no item remains after the deselect step, for example when a selected file has only helper functions. The full run does not fail in this case.

Rule A: the selection equals the full run up to pytest's own deselect step. For each effect after that step, the projection sets `runAll` with a reason, or the brief states the limit (see below). Reasons:

- Decision B of the CI command: the CI run has the same collection as the full run, up to the deselect step. pytest collects each test file of the run and loads the same `conftest.py` files, plugins and test modules at the same time and in the same order. Then `--deselect` removes the items of the files that are not selected. So the time when a `conftest.py` loads, the order of the `pytest_plugins` modules and the order of the test modules are the same as in the full run.
- The prefix `<node id>::` deselects each item of the files with that node id, also their doctest items, and no item of another file.
- pytest gives a test file outside `rootdir` a node id relative to the initial path that holds it, not `../...`. An initial path is a `testpaths` entry, a match of a glob entry or a path argument of `addopts`. A file that is itself an initial path has an empty node id, so its prefix is `::`. Two files can have the same node id. The projection groups the test files by node id. It deselects a node id only when no file of its group is selected. So a shared node id can only add tests. `testFiles` still lists a file outside the rootdir with a path that starts with `..`. Example: `pkg/pytest.ini` has `testpaths = sub ../shared` and `addopts = --import-mode=importlib`, and `pkg/sub/test_x.py` and `shared/sub/test_x.py` exist. Both node ids are `sub/test_x.py`. A change in `shared/sub/test_x.py` gives the `testFiles` `../shared/sub/test_x.py` and no `--deselect`. `pkg/sub/test_x.py` also runs.
- Some test files outside the rootdir get `runAll` with the reason `testFilesOutsideRootdir` and no `--deselect`. Such a file is at or below two or more initial paths, or below no initial path that soll knows. A file that is itself an initial path counts as a match. pytest 8 and pytest 9 collect a file under nested initial paths in different ways. pytest 8 collects it only under the inner path, and the node ids differ. So soll does not know its node id. The reason has the path of the first such file, relative to the repository root.
- A test file that the run collects and soll does not list also runs.
- `-c` and `--rootdir` name the config and the rootdir of the entry. So pytest uses the config of the entry and does not search for another config.
- An entry with a config has no `--confcutdir`. pytest then uses the confcutdir of the full run: the `--confcutdir` of `addopts`, else the directory of the config, which is `cwd`. pytest puts `addopts` before the CLI arguments, so a `--confcutdir` in `args` overrides the `addopts` value. Example: `pkg/pytest.ini` has `addopts = --confcutdir=..`. The full run in `pkg` loads the root `conftest.py`, and the CI run of the entry also loads it.
- The entry with `-c /dev/null` has `--confcutdir .`. The directory of `/dev/null` is not `cwd`, so pytest needs this argument to use `cwd` as the confcutdir.
- `-c /dev/null` gives the default run an empty config. So no nested config takes over.
- Example: `tests/test_a.py` sets `pytest_plugins = ["myplug"]`, and `myplug` has an autouse fixture. A change in `tests/test_b.py` gives the `testFiles` `tests/test_b.py` and the `args` `-c pytest.ini --rootdir . --deselect tests/test_a.py::`. pytest imports `tests/test_a.py` and loads `myplug` as in the full run, and runs only the items of `tests/test_b.py`.
- Example: `tools/conftest.py` defines `pytest_sessionstart`, `tools/` has no test file, and the root `pytest.ini` has no `testpaths`. `tests/` has `test_root.py` and `test_other.py`. A change in `tests/test_root.py` gives the `args` `-c pytest.ini --rootdir . --deselect tests/test_other.py::`. The CI run loads `tools/conftest.py` during collection, as the full run does.

The `--deselect` form has four limits. Each one is an effect after the deselect step, and the projection does not set `runAll` for it. The third limit is one general limit for a class of effects:

- Collection time. The CI run imports each test module of the entry during collection, also the deselected ones. So its collection time is the collection time of the full run. Measurement on a build runner, not in a CI run, so a hint: pytest-dev/pytest at tag 8.4.2, CPython 3.12.3, Linux runner. `pytest --collect-only testing` took 4.30 s cold and 0.81 s warm for 3381 tests (5 collection errors from optional test dependencies). The full run took 173.9 s (3244 passed).
- Test order. A test in a deselected file does not run. So it no longer runs before a selected test. A selected test that passes or fails only because of the state that such a test leaves gives another result than in the full run.
- Readers of the items after the deselect step. Code that reads the item list, the deselected items or the counts after the deselect step can see another list than in the full run. Examples: a test or fixture that reads `session.items` or `session.testscollected`, a hook method of a registered plugin object, and a hook of a plugin installed from outside the repository. soll does not detect it. With pytest-xdist, for example, the scheduler gets the item list after the deselect step. So it can put a test on another worker than in the full run. The reason `afterDeselectHook` covers only the module-level hook functions in the list below.
- `--maxfail`. The deselected tests do not run, so the run stops after another count of failed tests than the full run.

The entry without a config also needs `/dev/null`, which exists only on POSIX systems.

When `testFiles` is empty and `runAll` is `false`, CI does not run pytest for the entry.

##### Reasons for `runAll`

- `unparsedConfig`: soll cannot read the config of the run.
- `deletedFile`: a changed file is not in the graph, for example a deleted file. Each entry gets each `deletedFile` reason, not only the entry of the deleted file. The graph has no node for that file, so soll cannot find the runs that load it.
- `manifestChanged`: a file of the D3 list changed (see D3). No import edge points to these files, and a dependency bump can break any test of the project.
- `unreadEntryPoints`: the classifier flags a file as an entry-point declaration that soll does not read (see "Edges for each test file"). soll does not know the plugins that each run loads. pytest loads an installed plugin in each run of the environment. So each entry gets `runAll`, also an entry outside the project of the file (rule B). Each flagged file adds one reason with its path. The entry gets this reason for each change, also when the change is not in the plugin.
- `entryPointsChanged`: the classifier flags the old or the new text of a changed `pyproject.toml`, `setup.cfg` or `setup.py` as able to declare `pytest11` entry points. A changed file that a flagged declaration names counts too (see "Edges for each test file"). It has the reach of an installed plugin, so each entry gets `runAll` (rule B). Each such file adds one reason with its path. The entry gets this reason for each such change, also when the plugin module did not change. A `pyproject.toml` or `setup.cfg` that soll cannot parse counts.
- `afterDeselectHook`: a Python file defines a module-level function named `pytest_collection`, `pytest_collection_finish`, `pytest_collection_modifyitems`, `pytest_deselected`, `pytest_report_collectionfinish` or `pytest_runtestloop`. These hooks see the item list, the deselected items or the counts after the deselect step, so they can act on a different list than in the full run. soll does not read the hook options, so each `pytest_collection_modifyitems` counts. Each `pytest_collection` counts as a wrapper, because a wrapper reads `session.items` after the call. A hook method of a plugin object is not detected (see the limit above). soll does not check that pytest loads the file. A `conftest.py` gives `runAll` to each entry whose rootdir is at, above or below its directory, and to each entry whose run loads it as a session `conftest.py`. Another file, for example a plugin module, gives `runAll` to each entry. The reason has the path of the file.
- `testFilesOutsideRootdir`: the run collects a test file outside its rootdir without exactly one initial path that holds it (see above). The reason has a `path`.
- `doctestFileUnread`: a `--doctest-glob` pattern of the config matches a tracked file with a suffix other than `.txt`, `.rst` and `.md` (see "Config discovery"). A `.py` file that the pattern matches also counts. soll does not read the imports of that file. Each entry that collects the file gets `runAll` with this reason, for each change. The reason has the path of the file.
- `checkerPlugin`: the `addopts` of the governing config of the entry have `--mypy`, one of the other known `--mypy-*` options, or `-p pytest_mypy` (also `-ppytest_mypy` and `-p=pytest_mypy`). The known options are in `SOURCE_CHECKER_FLAGS` and `SOURCE_CHECKER_VALUE_OPTIONS` in `crates/pytest-config/src/addopts.rs`. pytest 9.2.0 rejects `-p=pytest_mypy`. soll accepts it, as a superset. The `option` field of the reason is `--mypy` for each `--mypy*` option and `-p pytest_mypy` for the `-p` forms. Only the entry of that config gets `runAll`. pytest-mypy adds a mypy item for each collected `.py` file and a status item that fails on any mypy error in any checked file. So no selection below the full run is correct. A plugin without a cross-file item stays under decision B: an installed plugin gives no `runAll`. Limit: soll reads only the `addopts` of the config. It does not read a command-line `--mypy`, `PYTEST_ADDOPTS` or `-o addopts`.

Replaced rules:

- Earlier rounds gave `args` the selected test files and the path of each session `conftest.py` outside their directory chain. They added each test file that sets `pytest_plugins` to `testFiles`, and they ordered the files like the collection of the full run. They also had the reasons `pluginsInNestedConftest` and `hookInNestedConftest`. The `--deselect` form replaces all of these rules. The CI run collects like the full run, so a `conftest.py`, a `pytest_plugins` module and a test module load at the same time and in the same order as in the full run. This also covers a glob in `testpaths`, a hook that runs before collection, such as `pytest_sessionstart`, and module-level code in a `conftest.py`.
- The claim that the CI run equals the full run is replaced by rule A. The equality holds up to the deselect step. The reasons `afterDeselectHook` and `testFilesOutsideRootdir` and the four limits cover the effects after it.
- The earlier claim that the three hook names and the limits of xdist and `--maxfail` cover each effect after the deselect step is replaced. Code can read the item list without a hook of these names. The general limit for the readers of the items replaces the list of cases.
- The scope of `unreadEntryPoints` (the entries of its project) is replaced by each entry.
- The rule that a run with a test file outside its rootdir gets `runAll` with `testFilesOutsideRootdir` is replaced. The reason now applies only to a file outside the rootdir without exactly one initial path that holds it. Other files outside the rootdir get a node id relative to their initial path.
- The rule that `unreadEntryPoints` and `entryPointsChanged` cover a `setup.py` with `pytest11` and a `pyproject.toml` with `pytest11` is replaced by the classifier. It adds `[tool.flit.entrypoints]` as a read table. It flags the forms of "Edges for each test file". A `setup.py` with the word `entry_points` also counts.

### 4. Unanalysable code

soll reports each class 3 and class 4 site as one `UnresolvedImport` diagnostic. In the output of `soll affected`, each entry of `errors` has `code` (`UNRESOLVED_IMPORT`), `message`, `file`, `line` and `column`. The message has the site text. A class 4 report also has `help`, the help text. A class 3 report has no `help`. Only a report of a Python file, a doctest text file (`.txt`, `.rst` or `.md`) or a pytest config file gets the name of its diagnostic as `code`. A report of another language, for example a TypeScript error, keeps the code `DIAGNOSTIC` and has no `help`. `--strict` fails on these reports. Class 1 and class 2 sites give no report. Planned, not done: a baseline of known sites, so that CI fails only on a new site.

#### Site classes (decision D1)

Each site belongs to one of four classes. The class sets the taint rule. A tainted file makes each test that reaches it always selected: for each non-empty change, the CLI adds each file that reaches a tainted Python file to the affected set. A text file with a doctest fact counts as a Python file here. A file above the parse limit is also tainted (see "File size").

The taint of a file has one of two places. The place sets which edges the reach follows:

- Import time. A taint site runs when pytest imports the file, or the taint has no site, as for a file above the parse limit. The reach follows each edge into the file.
- Test time. Every taint site of the file lies in the body of a test function or of a test-time helper. pytest calls these bodies after it collected the session. The reach skips the declaration edge into the file and follows each other edge. The declaration edge has the kind `EdgeKind::PluginDeclaration`. It goes from each test file of a run to each test file that sets `pytest_plugins` (section 3). A plugin declaration cannot run a body that pytest calls after collection.

The parser finds the test-time bodies in `crates/parser/src/python/helper_bodies.rs`. It stores them under the keys `PYTHON_TEST_BODIES` and `PYTHON_HELPER_BODIES`. The rules fail closed. A body counts as import time in each of these cases:

- Import-time code references the body or the class that owns it, directly or through other helpers. Module-level statements, class bodies and default arguments are import-time code.
- A decorator outside the allow-list decorates the owner. The allow-list has `pytest.mark.*`, `pytest.fixture`, `unittest.mock.patch` and `mock.patch`. The two patch names also count with `.object` and `.dict`.
- The file uses dynamic access, including frame access, or imports itself. Examples: `globals`, `getattr`, `import_module`, `_getframe`.
- A class has a metaclass, an `__init_subclass__` method or a foreign base. Only `unittest.TestCase` and `object` are not foreign.
- Another Python file imports the file. A JavaScript test that scans the package does not count.
- The file has a syntax error or no test function.

Limits. The rules see one file only. They do not cover these cases, so a body can count as test time although import-time code reaches it:

- A local name shadows an import that the allow-list names, for example a reassigned `pytest`.
- Inherited test methods of a same-file `Test*` base count as test time when the subclass has a foreign base or a class decorator.
- A class body calls a foreign name.
- Module-level code iterates over the `__dict__` of a `Test*` class or calls `inspect.getmembers` on it.

These decorators are not in the allow-list: `staticmethod`, `classmethod`, `property` and `contextmanager`. A body with one of them counts as import time. This gives over-selection only.

| Class                              | Sites                                                                                                                                                      | Rule                                                                                                                                                                                                                         |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1. Bounded computed import         | A literal dotted prefix (f-string or `+`). A package-relative name with a literal or `__package__` anchor. A name from a literal table in the same module. | soll adds edges to each module in the bounded set. No taint.                                                                                                                                                                 |
| 2. Parameter-driven import or read | The name or path comes from a function parameter.                                                                                                          | The library file gets no taint. soll adds edges from string literals in files named `test_*.py`, `*_test.py` or `conftest.py` that resolve to a first-party module or a repository file. No report (see the baseline above). |
| 3. In-memory execution             | `exec`, `eval` or `compile` of an in-memory string. Writes to `sys.modules`.                                                                               | Reported in `errors`. No taint.                                                                                                                                                                                              |
| 4. All other sites                 | See the list below.                                                                                                                                        | The site taints its file.                                                                                                                                                                                                    |

Class 4 sites. The list gives the main forms. The parser files `calls.rs`, `commands.rs`, `resources.rs` and `extract.rs` in `crates/parser/src/python/` create the sites. The enum `PythonSiteKind` in `crates/parser/src/python.rs` names their kinds. The function `has_unknown_reach` in `crates/facts/src/python.rs` and the function `tainted_python_files_by_scope` in `crates/cli/src/python_taint.rs` decide which sites taint.

- an unbounded computed import (environment, config, user input);
- `spec_from_file_location`, `runpy` or `exec` with a computed path;
- a `sys.path` edit that soll cannot evaluate;
- each edit of `sys.meta_path` or `sys.path_hooks`, because soll does not evaluate these lists. These forms give a site:
  - an assignment, an augmented assignment or `del`, also on an item;
  - the methods `insert`, `append`, `extend`, `remove`, `pop` and `clear`.

  Limit: other forms give no site and no taint. Examples are `sort`, `reverse`, an alias (`mp = sys.meta_path`), `setattr(sys, "meta_path", ...)`, `monkeypatch.setattr(sys, "meta_path", ...)` and `mock.patch.object(sys, "meta_path", ...)`.

- a computed module name of `runpy.run_module` or `python -m` that no bounded rule covers. A module name that comes from one parameter gets class 2, not class 4, also inside a longer argv word. In a shell string, this applies only when the parameter is the whole word. In a longer shell word, for example `f"python -m {pkg}.cli"` with `shell=True`, the shell word rule also gives a class 4 site;
- an `entry_points` or `iter_entry_points` call;
- a `pkgutil` module scan;
- an unresolved read in a file named `test_*.py`, `*_test.py` or `conftest.py`, in a doctest text file, or in a file that a pytest run collects (see D2);
- a computed subprocess script path;
- a computed mock target. The calls are:
  - `patch`, `mock.patch` and `mocker.patch`, also on `class_mocker`, `module_mocker`, `package_mocker` and `session_mocker`;
  - `patch.dict` and `patch.multiple` with a computed string target;
  - `monkeypatch.setattr` and `monkeypatch.delattr` with a computed string target.

Known gaps of this decision:

- Class 2: a caller that passes a computed value (issue #181, see "Known limits").
- Class 3: an import inside the executed string.
- Class 2 literal: a test file with the literal `"data"` is also selected for a change of another file that matches the literal, for example `--changed tests/data/e.bin`. This is over-selection. It follows the class 2 literal rule.

The ground-truth corpus has mutations for these gaps. The mutation check measures them.

#### File reads (decision D2)

- The reader calls are these main forms:
  - `open` and `io.open`;
  - `os.open`;
  - `read_text` and `read_bytes` on any receiver;
  - `open`, `glob`, `rglob`, `iterdir` and `walk` on a path;
  - `glob.glob`, `glob.iglob`, `os.listdir`, `os.scandir` and `os.walk`;
  - `shutil.copy`, `shutil.copy2`, `shutil.copyfile`, `shutil.copytree` and `shutil.unpack_archive`;
  - `gzip.open`, `bz2.open`, `lzma.open`, `codecs.open`, `tarfile.open`, `zipfile.ZipFile` and `Image.open`;
  - `numpy.load` and `pandas.read_csv`;
  - `importlib.resources.as_file`.

  The full list is `reader_call`, `directory_scan_call` and `OPENER_FUNCTIONS` in `crates/parser/src/python/calls.rs`. The methods `open`, `glob`, `rglob`, `iterdir` and `walk` give a record or a site only when soll can show that the receiver is a path (limit L17). `read_text` and `read_bytes` need no path-like receiver: they give a record or a site by the rules below. A temporary receiver or an absolute path outside the repository gives no record and no site.

- soll turns an evaluable path into a file or directory edge. Evaluable means a string literal (soll decodes the Python escapes), or a path built from a literal or from `__file__` with `os.path.join`, `os.path.dirname`, `Path`, `PurePath`, `PosixPath`, `PurePosixPath`, `/`, `.parent`, `.resolve()` or `.joinpath()`. A name assigned once to one of these is evaluable. So is a tuple target of such a value, and the return value of a helper function of the same file (two calls deep).
- A concatenation of string literals in a part of a path join evaluates as a literal. An f-string with no brace also evaluates as a literal. An f-string with a replacement field does not evaluate, also when the field holds a literal, for example `f"{'a'}.txt"`.
- A directory edge to a directory with more than 16 files (`DIRECTORY_EDGE_LIMIT`) becomes the annotation `python.directory_dependencies` (tag 31) of the reading file. It replaces one edge for each file. The read-inputs reducer records the directories that a TypeScript test or module reads in `read_inputs.directory_dependencies` (tag 32). The selection reads both annotations. For each non-empty change, the selection adds each file that reads a directory above an affected file or above a changed path that has no node, including a deleted path. A deleted path also still gets the `deletedFile` reason. It also adds the files that reach such a reader. It repeats this step until it finds no new reader.
- A Param site of a reader call or of a program word can have a prefix: the constant directory that the path of the helper starts with. soll reads the prefix from a join, an f-string, a concatenation and a `+` chain (`crates/parser/src/python/paths.rs`). Examples: `os.path.join(FIXTURES, name)`, `f"{FIXTURES}/{name}"`, `"tests/fixtures/" + name` and `DATA + "/" + name`. The rules are:
  - a first expression that evaluates to a repository path is the base;
  - constant text extends the base;
  - the prefix is the part in front of the last `/` before the first piece that does not evaluate;
  - with no evaluable part in front of the first parameter, the site has no prefix;
  - a text part with an escape stops the read.

  For each prefix that is a repository directory, the graph adds a directory dependency of the helper. The prefix of a Param site adds the directory dependency for a reader site and for a program word. So a change below the prefix directory selects the files that reach the helper. One prefix form gives a wrong directory (limit L12).

- A typed parameter (`x: T`, `*args: T`, `**kwargs: T` and a typed default) is a parameter like the untyped form. An annotation does not change a class or a record.
- A path value has an absolute flag. `os.path.abspath`, `os.path.realpath`, `resolve()`, `absolute()`, `Path.cwd()` and `os.getcwd()` set the flag. `Path.cwd()` and `os.getcwd()` give the working directory anchor. `os.path.normpath` keeps the value as it is.
- The path evaluator stops at a nesting depth of 24 (`MAX_DEPTH` in `paths.rs` and `writes.rs`). The name and value evaluators stop at a depth of 64 (`values.rs` and `derivation.rs`). Above the limit, a path is Unknown, a derivation is Opaque and a name has no value. So the expression keeps its site. In `writes.rs`, a write target at the cut counts as temporary, so soll checks the written text. A text at the cut counts as path text and gives a site. The path-like check, the `files()` check and the string-shape check answer yes at the cut.
- soll re-anchors a value only when the value is proven relative. This applies to a join base, the `cwd=` keyword and a shell `cd`. A proven relative value has the working directory anchor and no absolute flag.
- A path below `tmp_path`, `tmp_path_factory`, `tmpdir`, `tmpdir_factory` or a `tempfile` function is not a repository read. It gives no record and no site. This holds also when the path passes through a tuple target, a helper return value or a `with` target. A copy from a repository file into such a path keeps the record of the source. `symlink_to` and `hardlink_to` give a read record of their argument. An absolute path outside the repository also gives no record and no site (`PathEval::External` in `crates/parser/src/python/calls.rs`).
- The built-in temporary names apply only to a parameter of a fixture in any file, or of a test function in a file named `test_*.py` or `*_test.py`. The name of the test function starts with `test`. The test function is at module level or in a class named `Test*`. soll does not read `python_files`, `python_functions` or `python_classes` here. A test function in another collected file gives the Param class for such a parameter. A helper parameter named `tmp_path` gives the Param class of the helper. A parameter with a default in a collected test or a fixture has the value of its default, because pytest does not fill it.
- A free name `tmp_path`, `tmpdir`, `tmp_path_factory` or `tmpdir_factory` with no binding in the file is Unknown. Example: `tmp_path` from `from helpers import *`. So a path below it gives a site.
- A function or method on a temporary value keeps the value temporary only when it is on a fixed list:
  - `str`, `os.fspath`, `os.path.dirname`, `os.path.abspath`, `os.path.realpath` and `os.path.normpath`;
  - the methods `with_name`, `with_suffix`, `resolve`, `absolute`, `as_posix` and `joinpath`, and the `/` operator;
  - the attributes `parent` and `parents`;
  - `mktemp` and `getbasetemp` of any temporary receiver, and `join` of a temporary `py.path` value.

  Each other method or attribute gives Unknown. `relative_to`, `name`, `stem` and `suffix` are not on the list, because Python resolves a relative string against the working directory. For the same reason, the `name`, `stem` and `suffix` of a temporary path are path-derived in the text of a temporary write (see below).

- A join (`os.path.join`, `Path`, `joinpath` and the `/` operator) with a temporary path follows these rules:
  - The temporary path absorbs only a relative operand.
  - An absolute operand keeps its value, whatever its anchor.
  - An unknown operand gives Unknown, so the join gives a site. The site has the class of the unknown operand: Param of its parameter, else Unbounded. An unknown operand can be absolute, and then Python drops the left base.
  - An operand with a relative literal prefix is relative. Its prefix is not empty and does not start with `/` or `\`. The prefix is not a single letter and does not start with a letter and a colon (for example `C:foo`). The prefix is the leading literal text of an f-string, of a `"literal" + value` concatenation or of a name with one such assignment.
- An attribute read of a record can be a temporary path (`crates/parser/src/python/objects.rs`). A helper of the same file, or the scope of the read itself, must build the record from temporary paths or literals. These conditions apply:
  - the record is one of these: a `types.SimpleNamespace` with keyword arguments, a dataclass with at most `frozen=`, a `typing.NamedTuple`, or a plain class. The `__init__` of a plain class stores only parameters or literals with a plain assignment. An annotated assignment such as `self.x: T = x` makes the class not a record;
  - each read is a declared field. A dunder attribute is never a field read;
  - the class body has only field declarations, `__init__`, `pass` and docstrings;
  - the class name occurs only as a callee;
  - the record name occurs only as the object of field reads.

  The check indexes the identifiers of a scope once and caches the field check, so its cost is linear in the scope size. A record from an imported helper keeps the site.

- Each way to write text or bytes into a temporary file is a temporary write: `write_text`, `write_bytes`, `file.write`, `writelines`, `print(file=)`, `open(p, "w").write`, an alias of one of these and `functools.partial` of one of these. The callee name does not matter: a call with a temporary receiver or a temporary argument counts as a write. Launch and copy calls do not count. These are `subprocess` calls, `asyncio.create_subprocess*`, `os.system`, `os.popen`, `os.exec*`, `os.spawn*`, `os.posix_spawn*`, `shutil.copy*`, `shutil.move`, `os.rename`, `os.renames`, `os.replace`, `os.symlink` and `os.link`. The written value is harmless only when each part is a constant, a temporary value or data that does not come from a path expression. Each other value gives an Unbounded site at the write. A path expression that does not evaluate is not harmless.
- A path text that a call gives to a process also gives an Unbounded site. The channels are the `input=` and `env=` keywords of `subprocess.run`, `call`, `check_call`, `check_output` and `Popen`, and the argument of `X.communicate()` and `X.stdin.write()` on any object. A constant part is harmless, as in a temporary write. Other channels are limit L5.
- The walk that checks a written text for path text follows these forms:
  - each part of a string, a concatenated string and an f-string;
  - a local name, to the text that it is bound to;
  - a parameter with a default, to its default, for example `def test_x(tmp_path, text=f"python3 {TARGET}\n")`. A string default counts as path text and gives a site (fail-closed). The local assignment of a literal gives no site.
- Of the path-derived values, only a whole temporary path and the value of `json.load` of a temporary file are harmless. The `name`, `stem` and `suffix` of a temporary path are path-derived, because the word resolves in the working directory. So `script.write_text(f"echo {(tmp_path / 'x').name}\n")` gives a site. `os.path.basename` and `os.path.splitext` are also path-derived.
- The walk has a depth cut. At the cut, the text gives a site (fail-closed). A chain of more than 24 bound texts reaches the cut. A text that reaches the write through another binding form gives no site (limit L9). An imported name is one such form (limit L13).
- The check of path-derived names follows these forms:
  - an assignment, a `with` target and a default, to their value;
  - an augmented assignment, a walrus target and a tuple unpack give a site (fail-closed);
  - a class name and a function name are harmless;
  - the operators `or`, `and` and `not`, `await` and the conditional expression are followed through their parts.
- A change of the working directory gives a reader site unless the target is a temporary value or evaluates to the working directory, for example `"."` or `os.getcwd()`. The forms are `os.chdir`, `os.fchdir`, `contextlib.chdir`, `monkeypatch.chdir`, `X.chdir()`, `X.as_cwd()`, a local alias of a `chdir` attribute and `getattr(os, "chdir")`.
- `importlib.resources` gives path references. `files(P)` (also `importlib_resources.files`, with `anchor=` or `package=` as the keyword) gives the package directory. `joinpath`, the `/` operator, bound names, helper returns and `as_file` follow the path walk. The readers `read_text`, `read_bytes`, `open`, `glob`, `rglob`, `walk` and `iterdir` give a read record of the path. A computed part gives a site.
- The legacy functions `read_text`, `read_binary`, `open_text`, `open_binary` and `path` with (package, resource) give a read record. So do `pkgutil.get_data` and `pkg_resources.resource_filename`, `resource_string` and `resource_stream`. A computed argument gives a site. `iterdir` of a `files()` path and `contents` also give a module scan site.
- soll reports a reader call with an unresolved path only in files named `test_*.py`, `*_test.py` or `conftest.py`. There it is a class 4 site and taints its file. These names are fixed. They do not follow `python_files`.
- The taint also applies to each file that a pytest run collects, for example a file that a `python_files` pattern such as `check_*.py` matches. The taint step reads the test mark of the pytest reducer (`python_taint.rs`). Such a file gets the taint and no report.
- A parameter of a fixture can be a temporary path. A sys.path edit from a fixture parameter keeps the function name and the parameter name in its site. The taint step (`crates/cli/src/python_taint.rs`) treats the parameter X as a temporary path only when all of these hold:
  - each binding of the name X in the repository is temp-derived (see the binding rule below);
  - no `parametrize` call names X, in any file;
  - no computed fixture name exists in the repository, in any file. A `parametrize` call whose names soll cannot read and an undecorated `fixture(...)` call set the same flag (see the namespace writes below);
  - the requesting fixture sits in a `conftest.py` or a test module that has a module-level fixture named X.

  The decision reads the facts of all files, so it runs on each soll run with a non-empty change. A fixture parameter that fails one condition keeps the site of its file, with the taint rules of its class. This site (`FixtureParam`) taints its file and gives no report.

- Binding rule: a fixture name is temp-derived only when each binding of the name is temp-derived. A binding that soll cannot read is not temp-derived. The bindings are these:
  - A fixture definition. It is temp-derived when each return and yield value is a temporary path, or a parameter that names a temp-derived fixture of the repository. A bare parameter counts only when the repository defines a temp-derived fixture of that name. Example: `return tmp_path / "w"` is temp-derived. `return tmp_path` is not, because the repository defines no fixture named `tmp_path`. A definition whose values differ in kind is not temp-derived.
  - Another module-level binding in a `conftest.py` or a test module, for example an import, an import alias or an assignment. It is never temp-derived.
  - A `parametrize` call, also through a one-step alias (`P = pytest.mark.parametrize` or an import alias). It disables the name.
  - A built-in temporary name (`tmp_path`, `tmpdir` and their factories) counts only when the repository does not bind it. When the repository binds it, each file whose parameters read that name as a temporary path (`python.temp_param_uses`) is tainted. When any file sets the computed fixture names flag, all built-in temporary names count as bound. Then each file that reads such a name as a temporary path is tainted. Example: a star import in a `conftest.py` sets the flag, so a test that uses `tmp_path` is tainted.
- The binding rule reads only these places: the module scope of a file with a fixed test name (`test_*.py`, `*_test.py` or `conftest.py`), and the module namespace writes below outside a nested scope. `setattr` counts only through `sys.modules[...]`. A binding in another place is not seen. This is limit L1 (see "Known limits"). Example: `class TestB: X = repo_method` in a test module. Effect: soll reads X as temporary, and a test that reads a repository path through X can be missed.
- A fixture definition is temporary only under an allow list:
  - each decorator is a dotted name that ends in `fixture` or `yield_fixture`, for example `pytest.fixture`, with or without arguments (keyword or positional);
  - each call in the body is on the allowed call list. The list has the known path functions, the functions of the same file that the rule follows, `os.makedirs` and `os.fspath`. It also has the methods `mkdir`, `touch`, `write_text`, `write_bytes`, `joinpath`, `with_name`, `with_suffix`, `resolve` and `absolute`;
  - an allowed method call has a temporary receiver, and its arguments have no path anchored at the file, the working directory or a module. A constant string is not such a path. An allowed method that writes path text makes the fixture not temporary;
  - the body has no link call (`symlink_to`, `hardlink_to`, `os.symlink`, `os.link`).

  A fixture can request the built-in fixtures `tmp_path`, `tmpdir`, `tmp_path_factory`, `tmpdir_factory`, `monkeypatch` and `request`. A fixture can also request repository fixtures. Then each requested fixture, except the returned parameter, must be a temporary fixture of the same file. The returned parameter follows the binding rule. Each other fixture has the value Other. An autouse fixture with the value Other sets the annotation `python.autouse_other` of its file. The parser writes this annotation. No step reads it yet.

- A module namespace write in a `conftest.py` or a test module sets the computed fixture names flag. The flag also comes from a computed fixture name, from a `parametrize` call with names that soll cannot read and from an undecorated `fixture(...)` call. The writes are these: a reference to `vars`, `locals` or `globals` (also an alias), a `__dict__` attribute, `setattr(sys.modules[...], ...)`, a star import and a module-level `exec` or `eval`.

- In another file, such as production code, a reader call with an unresolved path gives no report. It taints the file only when a pytest run collects the file or when the file defines a fixture with a literal name. The read does not have to be inside the fixture. A `Bounded` site never taints the file.
- A file that only a custom `python_files` pattern collects gets no class 2 literal edges. These edges come only from the three file names above.
- The examples of a doctest follow the same rules as the code of their file (see "Doctest examples"). An unresolved read in a doctest text file is a class 4 site. It taints the file and gives a report.
- Reads with an unresolved path in production code are a documented gap. The mutation check shows this gap.

#### Subprocess calls

A subprocess call of a repository script with a literal or `__file__` path becomes an edge. The launch calls are `PROCESS_CALLS` in `crates/parser/src/python/commands.rs`.

For `os.exec*`, `os.spawn*` and `os.posix_spawn*`, the parser reads the argument words of the call. It does not read the program path argument or the mode of `os.spawn*` (limit L18, see "Known limits").

soll reads command strings (`shell=True`), argv lists and `-c` scripts of these shells: `sh`, `bash`, `zsh`, `dash` and `ksh`. soll skips these wrapper programs to find a Python interpreter after them:

- `env`
- `uv run`
- `poetry run`
- `pipenv run`
- `pdm run`
- `hatch run`
- `conda run`

A wrapper option and a `NAME=value` word after the wrapper are skipped too. With a `cwd=` that evaluates to a repository directory, a wrapper word with `/` before the interpreter gives a subprocess record below that directory. Example: `conda run -p ./envs/x python` with `cwd=ROOT`. Without `cwd=`, a wrapper word with a slash gives a record anchored at the working directory. After an option without `=`, soll tries the next word as the option value and as the program. Example: in `conda run -n env python`, soll finds `python`.

Another program after a wrapper is a data argument of the wrapper. soll does not scan its `-c` script. Example: `["env", "bash", "-c", "python tools/gen.py"]` gives no edge and no report. A shell directly in the call, `["bash", "-c", ...]`, is scanned. A computed program after a wrapper is a reader site (D2).

After another program, literal or computed, soll also finds an interpreter at any later word, for example `["timeout", "60", "python", "-m", "a.b"]`. The words after the interpreter are its arguments. The data arguments end before the interpreter.

**Program words.**

- A program word that evaluates to a repository path gives a subprocess record. A program word below a temporary directory gives no record.
- In an argv list with no `cwd=`, a relative literal program word with a slash gives a record anchored at the working directory. Examples: `["./tools/run.sh"]` and `["tools/run.sh"]`. With a `cwd=` that evaluates to a repository directory, the record is below that directory. A word without a slash is a program name that the system looks up in `PATH`, and it gives no record. An absolute word and a word with `~`, `$` or a backquote give no record.
- A computed program word whose path ends in an interpreter name counts as that interpreter. The name is `py`, `python` or `pypy`. `python` and `pypy` take an optional version of digits and dots, for example `python3.12`. `py` takes no version.
- In an argv list, `sys.executable` counts as an interpreter. An expression that evaluates to a repository path whose relative path ends in an interpreter name also counts as an interpreter, as for a shell word. Example: in `[ROOT / ".venv/bin/python", "tools/gen.py"]`, `tools/gen.py` is the script and gives a record. An expression outside the repository is not an interpreter, also when it ends in an interpreter name (limit L10).
- `shutil.which` with a literal argument is that literal.
- A computed program word gives a site. It has the Param class only in two cases. The parameter is the whole word, also inside `str`, `os.fspath` or `Path`. Or the word has a literal directory prefix before the parameter. Then the site has the Param class with that prefix, also with text after the parameter. This applies to an argv list. Example: `f"bin/{name}.sh"` and `f"bin/x{name}"` as list items. The prefix of a Param site adds the directory dependency for a reader site and for a program word. A parameter without a prefix inside a longer word gives an Unbounded site. Example: `f"{name}.sh"`. In an argv list, a parameter after a repository path prefix keeps the Param class. In a command string (`shell=True`), the shell word rule below applies. So `subprocess.run(f"bin/{name}.sh", shell=True)` gives an Unbounded site.
- A join of a parameter and a relative literal (`str(p / "a")`, `os.path.join(p, "a")`, `f"{p}/a"`) gives an unbounded site. Limit (issue #189, see "Known limits"): the Param class would need a record at each caller, and three forms give no record there. The forms are a default argument, a caller in a module that is not a test module and an f-string argument with a repository path. The parser has no call graph.

**Data arguments** (an owner decision of 2026-12-19). For a literal program that is no shell and no interpreter, each data argument is a reader argument. The data arguments are the words after the program and before the first interpreter word. A data word with an interpreter name ends the data arguments. Example: `["tox", "-e", "py"]`.

- A literal with `/` or `.` is a read record. A literal with neither gives no record (limit L14). soll takes the value of `--option=value` and `-x=value` as the argument. soll skips an option without a value, the word `-` and the module after `-m`. A literal with `$`, a backquote or `~` gives no record (limit L6).
- A computed value that evaluates to a path anchored at the working directory gives a read record, the same as a literal. This applies to an argv expression and to a shell word, for example `f"tool {DATA}/x.txt"` with `shell=True`. A proven relative value is anchored at the `cwd=` directory. It gives no record when that directory is computed or outside the repository.
- A literal or a working-directory value that names the working directory, the directory of the file or one of their ancestors gives no record (L7). Examples: `.`, `..` and `Path.cwd()`.
- A computed value anchored at `__file__` or at a module gives a subprocess record. This also applies to a value that names such a directory, for example `os.path.dirname(__file__)`. The record is of that directory.
- A computed value below a temporary directory gives no record.
- A computed value that does not evaluate gives a site. In an argv list, the site is a reader site and follows D2: outside a test file, it gives no report. It taints the file only when a pytest run collects the file or when the file defines a fixture with a literal name. The read does not have to be inside the fixture. In a test file, it is a class 4 site, or class 2 for a parameter. In test code, a read through a parameter taints the file. A narrower rule (taint only when the parameter is not a temporary fixture) is issue 206. In a shell word, it is a subprocess site with class 2 for a parameter, else class 4. A parameter inside a longer word gives class 4 (see the shell word rule below). A class 4 site gives a report and taints its file.
- A redirection target is a read for every program. This covers shells and interpreters.

**Argv lists built in steps.** soll reads these forms word by word:

- a splat of a local list;
- one assignment plus `+=` in the same block, after the assignment;
- the `+` of two lists;
- a loop over `items()`, `keys()` or `values()` of a literal dict that nothing changes.

Container rule: a reader reads a list or dict by value only when no other use changes it. Each occurrence of the name in its scope must be one of these:

- the one assignment;
- a `+=` target;
- a call of `append`, `extend` or `insert`;
- a copy (a list splat or a `+` operand);
- a read as an argument of a subprocess call. The call result must be unused, or used only through attributes other than `args` and `__dict__`.

A dict view must be the iterable of a loop. A nested function that binds the same name has its own variable, so soll skips its body. An `append`, `extend` or `insert` gives a site for its value, with the class of that value. soll still reads the other words. Each other use gives one site for the whole list, with the class of the list value. Example: `cmd = ["t", p]; log(cmd); run(cmd)` gives a Param site when `p` is a parameter. A list with more than 256 `+=` steps gives one Unbounded site for the whole list, because reading it word by word at each call is quadratic.

**Loops over literals.** A loop over a literal list, tuple or set gives each element as a value. Each element gives its own record. An element that does not evaluate keeps its site. A target that the body rebinds keeps the site of the loop. Each loop nest has a budget of 1 000 passes, and each file has a budget of 5 000 passes. Above a budget, the loop target is Unknown and gives the site.

- A shell word is a list of pieces. A piece is text or an expression. Each consumer of a word evaluates the whole word. The consumers are the script path, the program, a `cd` target, a file argument and a redirection target.
- A word that evaluates gives a path record. A word that does not evaluate gives a site. The site has the class of the expression (class 2 for a function parameter) only in two cases: the word is a single expression, or the word is a text and an expression with a bounded last part. The last part is bounded when the text after the last space or after the last one of `;|&<>()` is empty or ends in `/`. So `--out={p}` gives class 4. A parameter inside a longer word gives class 4. This also applies to the module word after `python -m`.
- soll evaluates the words of a shell script in each directory that a subset of its `cd` commands gives. A script with more than 4 `cd` commands gives a class 4 site. soll then uses the starting directory and the directory after all `cd` commands.
- A `-c` script of a shell (`sh`, `bash`, `zsh`, `dash` or `ksh`) is scanned from its pieces. The scan follows nested `-c` scripts up to depth 8. A `-c` script at the limit gives a class 4 site. A `python -c` script gives a class 4 site.
- soll decodes the full Python escapes of a string before the shell reads it. A `\N{name}` escape gives a class 4 site, because soll does not decode names.
- The shell tokenizer ignores backslashes: a quote ends at the next quote character of the same kind. Example: the shell text `bash -c "sh -c \"python tools/e.py\""` gives no edge and no report. Only a constructed input reaches this form.

#### Cost bound

The analysis of names in one file has a bound on its cost:

- a memo of the results for names;
- a stop at the first Opaque value;
- a budget of 100 000 binding visits for each file;
- the depth limits 24 and 64 of the evaluators (see "File reads");
- a budget of passes for each loop nest (`LOOP_PASS_BUDGET` in `crates/parser/src/python/analysis.rs`) and a budget for each file (`FILE_LOOP_PASS_BUDGET` in the same file), see "Loops over literals";
- a depth limit for nested shell `-c` scripts (`MAX_SHELL_DEPTH` in `crates/parser/src/python/commands.rs`).

A file that uses the whole binding budget gets Unknown or Opaque for the names that remain. This gives an unbounded site, so the file stays safe.

#### File size

soll parses Python files up to 2 MiB, as for JS and TS. The limit is 100 KiB when a fact collector claims the file. A file above the limit gets the fact `python.oversized` and taints its file, because soll does not know its imports. It gets the `OversizedFile` report only when no fact collector claims the file. A doctest text file (`.txt`, `.rst` or `.md`) above the limit with the text `>>>` anywhere in the file gets the same fact. The report rule is the same.

A `.py` file or a doctest text file with `>>>` that is not valid UTF-8 gets the opaque Python fact. It taints its file and gives `IO_ERROR`. A file of this kind above the limit gets the `OversizedFile` report and no `IO_ERROR`.

Replaced rules of section 4:

- Earlier rounds gave a literal program that is no shell and no interpreter only the arguments that name a script or a module. They gave it no data reads and no site for a computed argument. The data argument rule replaces this.
- Earlier rounds said that an unresolved reader call in an example of another `.py` file gives no taint. The taint applies when a pytest run collects the file.
- Earlier rounds let a temporary path absorb each operand of a join. The rule that it absorbs only a relative operand replaces this.
- Earlier rounds made a free name `tmp_path` with no binding in the file temporary. It is now Unknown.
- Earlier rounds made the `name`, `stem` and `suffix` of a temporary path harmless in a temporary write. They are now path-derived.

### 5. Python import cycles

**Rule:** an import cycle between Python files is a defect for soll.

- The command is `soll check python-cycles`. The baseline is `python-cycles.baseline.json` at the repository root: a JSON list of cycles, each a list of paths. A missing baseline counts as an empty list. A baseline that soll cannot read or parse stops the command with the error `INVALID_CONFIG`.
- The output has `cycles`, `stale` and `removable`. `cycles` has one entry for each strongly connected group of two or more Python files, with its member paths. The Python graph drops a link from a file to itself, so a self link gives no cycle. The output has no import site.
- `stale` has each cycle that is not inside one baseline cycle, with `newFiles`, the members that no baseline cycle names. `removable` has each baseline cycle that is not a current cycle.
- With `--strict`, the command exits with 1 when `stale` is not empty. The command is `soll check python-cycles --strict`. The soll repository has no baseline file and no job for this command.
- Edges in the check: each edge that has a raw specifier. These are the edges of:
  - each import statement outside `if TYPE_CHECKING`, also inside a function (D8);
  - each literal dynamic import of section 1 (`import_module`, `__import__` and the other forms of its list);
  - each `pytest_plugins` module;
  - each import in a doctest example of the file.
- Not in the check:
  - `if TYPE_CHECKING` imports;
  - the excluded `__init__.py` edges of section 2;
  - the string targets of section 1, the bounded imports of class 1 and the path references;
  - the class 2 literal edges of test modules (section 4). These edges have no raw specifier;
  - the edges that the pytest plugin adds for each test file (`conftest.py`, `-p` module, entry-point plugin and config edges of section 3).
- Existing cycles go into the baseline (D7).
- Cost of the check: one linear pass (Tarjan) over the Python part of the graph, with the existing `cycles.rs` code. S4 measures its time on the synthetic repositories and the public test repositories.
- Cost for the code: each existing cycle needs a baseline entry or a refactor.
- Scope: Python files only.

### 6. Constraints for higher selection

These rules let soll select fewer tests. Each rule has a gain, a cost, a check and a baseline.

#### C1. A shared conftest.py imports no application code

- **Rule:** a `conftest.py` imports only pytest, plugins and test-support modules. Tests import the application modules.
- **Gain:** each test has an edge to each `conftest.py` above it. A module that the root `conftest.py` imports reaches every test. With the rule, a change in that module selects only its importers.
- **Cost:** fixtures that build application objects move into the tests, or into a `conftest.py` next to the tests that use them.
- **Check:** planned, not built. The check counts the application files in the closure of each `conftest.py`. No soll check and no ruff rule exists.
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
- **Gain:** with D3 A, each `pyproject.toml` change selects all tests of the project. With the rule, a change of a ruff setting or of another non-pytest `[tool.*]` table does not. A pytest setting change still selects all tests of that project, because `pytest.ini` and `pytest.toml` are in the D3 list. A tool section in `setup.cfg` or `tox.ini` also gives `runAll`, because both files are in the D3 list. D3 B gives the same gain without the rule.
- **Cost:** one move per project.
- **Check:** planned, not built. The check finds `[tool.*]` tables in `pyproject.toml`. No soll check and no ruff rule exists.
- **Baseline:** not necessary. The move is one change per project.

#### C4. `__init__.py` files have no imports and no code

- **Rule:** an `__init__.py` has only a docstring. No re-exports, no side effects.
- **Gain:** importing `pkg.sub.mod` runs `pkg/__init__.py`. A re-export there makes each importer of any module in `pkg` depend on each re-exported module. With the rule, an importer depends only on the modules it names.
- Symbol-level filtering through a re-exporting `__init__.py` is not safe. An import-time failure in any re-exported module breaks every importer. So this rule is the only safe way to remove that fan-out.
- **Cost:** call sites change from `from pkg import X` to `from pkg.mod import X`. A codemod does most of it. Public library packages need a deprecation step.
- **Check:** planned, not built. No soll check exists. ruff has no rule for it (F401 flags only unused imports).
- **Baseline:** the list of `__init__.py` files with imports today.

#### C5. No import cycles

- **Gain:** in a cycle of n files, a change in one member selects the dependents of all n members.
- **Cost:** one refactor per cycle (move the shared code into a new module).
- **Check:** the cycle check of section 5. ruff has no cycle rule.
- **Baseline:** see D7.

#### C6. Each first-party package directory has an `__init__.py`

- **Gain:** an exact pytest basedir. A name in two roots still gets an edge to each root (section 2).
- **Cost:** empty files. Test module names can change.
- **Check:** ruff INP001.
- **Baseline:** ruff per-file ignores.

#### C7. No star imports, no module-level side effects, pytest_plugins and autouse fixtures only in the root conftest.py

- **Gain with file-level edges (D4 A):** none. A star import gives the same edges as other imports. A `pytest_plugins` entry in a test module also gives each test file of each run an edge to that module (section 3). An autouse fixture is in a `conftest.py` that is already an edge.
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

A second measurement ran soll on 20 commits of three public repositories. For each commit, it computed the share of the selected test files:

| Repository | Commits | Median share | Main cause of the share                 |
| ---------- | ------- | ------------ | --------------------------------------- |
| flask      | 20      | 1.0          | a manifest change in 4 of 20 commits    |
| httpx      | 20      | 0.065        | not measured                            |
| pre-commit | 20      | 1.0          | `unreadEntryPoints` in 20 of 20 commits |

For flask, the range is the last 20 non-merge commits at HEAD 49943b5a. A manifest change (`manifestChanged`) occurs in 4 of the 20 commits. In the other 16 commits, each test reaches `src/flask`, so soll selects all test files without `runAll`.

### 7. Crate changes

| Crate              | Change                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `core`             | `Language::Python`. `annotations.rs` adds the annotation tag 31 (`PythonDirectoryDependencies`)                                                                                                                                                                                                                                                                                                                          |
| `annotations-json` | `decode.rs` decodes the tag 31                                                                                                                                                                                                                                                                                                                                                                                           |
| `store`            | `CachedLanguage::Python`, appended to the enum. `types.rs` sets the constant `CACHE_SCHEMA_VERSION`                                                                                                                                                                                                                                                                                                                      |
| `facts`            | `extract.rs` dispatches Python files, parses them in a block next to the other languages, makes the doctest facts and sets the size limit. `python.rs` (new file) reads the doctest examples and builds the fact annotations. `cache_convert.rs` has 2 match arms. `lib.rs` exports the module `python`. `custom/non_literal.rs` adds `NonLiteralSpecifier::located`, the report entry of a site that the parser located |
| `parser`           | `python.rs` and the modules in `python/`                                                                                                                                                                                                                                                                                                                                                                                 |
| `resolver`         | `python.rs`, `python_index.rs` and `python_startup.rs`                                                                                                                                                                                                                                                                                                                                                                   |
| `graph`            | `reducer/builtins/python.rs` and one line in `builtins/mod.rs`. `reducer/pipeline.rs` has one filter that keeps Python facts out of the JS import work. The cycle check reuses `cycles.rs` without a change                                                                                                                                                                                                              |
| `plugin`           | `builtins/python.rs`, `builtins/python_cycles.rs` (the cycle check), `builtins/pytest.rs` and the modules in `builtins/pytest/` (reducer, projection, manifest). `traits.rs` adds `changed_paths` to the projection context                                                                                                                                                                                              |
| `pytest-config`    | New crate (merged in #145). The wiring adds `entry_points.rs` and changes `projects.rs`, `config.rs`, `fnmatch.rs`, `glob.rs`, `ini.rs` and `lib.rs`                                                                                                                                                                                                                                                                     |
| `lockfile`         | No change. `plugin/src/builtins/pytest/manifest.rs` classifies the Python manifests                                                                                                                                                                                                                                                                                                                                      |
| `cli`              | `diagnose` detects a Python project. `python_taint.rs` adds the taint. `main.rs` and `output.rs` add the `warnings` array                                                                                                                                                                                                                                                                                                |

The rows name the main files. The S4 files are in #203 on `main`. The files of S1 to S3 are on `main`.

The safety work also changes `facts` and `graph`. Coordinate the line ranges with it before a change in these crates.

### 8. Test strategy

#### Unit and CLI tests

- Each slice writes failing tests first, then the code.
- Unit tests use `MemoryFs` and synthetic sources.
- CLI tests use synthetic git repositories, as `unresolved_evidence_cli_tests.rs` does.

#### Ground-truth corpus and mutation check

- The ground truth has three synthetic corpora with real pytest suites:
  - the main corpus (239 mutations). Its share of selected test files measures precision, so it has no pattern that makes soll run all tests;
  - the config corpus (18 mutations), with several pytest runs;
  - the global corpus (9 mutations), with the patterns that make soll run all tests and with tainted `conftest.py` files.
- Each mutation breaks one file: function body, module top level, `__init__.py`, conftest fixture, plugin module, data file, mock target.
- The corpora also have mutations for the known gaps. The check marks them with five gap markers (`GAP_MARKERS` in `scripts/python-ground-truth.ts`):
  - class 2 callers with a computed value;
  - class 3 imports in an executed string;
  - production reads with an unresolved path;
  - `sys.modules` alias installs;
  - test order (a deselected test no longer runs before a selected one).
- The full pytest run gives the failed test files F. `soll affected pytest --base HEAD~1` gives the selection S.
- The check builds a new git repository for each mutation, with the corpus as `HEAD~1` and the mutation as `HEAD`. So soll runs on a clean checkout.
- The check judges each mutation by the CI command of the plugin README. CI runs the initial paths of the entry and deselects the files that the printed `--deselect` arguments name.
- A miss is a failing file that these arguments deselect, or a failing file whose entry gives no run.
- Pass: no failing file is a miss, or `runAll` is set.
- A mutation with a gap marker or a control never fails the check. An error fails it.
- Planned, not done: a failure-first run without the conftest edges and the string-target edges. The script `scripts/python-soll-check.ts` accepts only `--soll` and `--only`. It has no switch that turns off these edges. The run must show misses.
- Planned, not done: a CI job with uv.

#### Cycle check tests

- A fixture with a cycle through a function-level import fails (D8).
- The same fixture with the cycle in the baseline passes (D7).
- A new member in a baselined cycle fails. The test `new_member_fails` in `crates/cli/tests/python_cycles_cli_tests.rs` uses top-level imports. It does not use a cycle through a function-level import.

#### Public repositories

The mutation check runs on 2 or 3 public Python repositories at pinned commits.

### 9. Slices

Each slice is a draft PR to `main`. There are no stacked PRs.

Status: S1 (#148), S2 (#147), S3 (#145), S4 (#203), the fix of the program word (#213) and the corpus with the mutation check (#144, #163) are merged.

| Slice                  | Content                                                                                                                                                                             | Dependencies                       |
| ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------- |
| S1 Language and parser | Import forms, literal dynamic forms, string targets, path references, diagnostic sites with their D1 class.                                                                         | None                               |
| S2 Resolver            | Roots, packages, the `__init__.py` chain with the ancestor exception, namespace packages, src layout, relative imports, string names with dashes, compiled candidates.              | None                               |
| S3 pytest-config crate | Config discovery, test files, doctest files, conftest chain, plugins, session-wide plugins, basedir.                                                                                | None                               |
| S4 Wiring              | Facts dispatch, graph reducer, pytest plugin, diagnostics with taint, cycle check, manifest deopt and CLI tests. Small parser changes in `fixtures.rs`, `paths.rs` and `python.rs`. | S1 to S3 merged. D3 to D8 decided. |
| S5 Proof               | The mutation check on public repositories.                                                                                                                                          | S4                                 |

S4 has these parts:

| Part | Content                                                 |
| ---- | ------------------------------------------------------- |
| S4.1 | Facts dispatch and the Python import reducer.           |
| S4.2 | pytest edges and the `soll affected pytest` projection. |
| S4.3 | Manifest deopt (D3).                                    |
| S4.4 | Taint and the diagnostic reports.                       |
| S4.5 | The cycle check.                                        |

S1, S2 and S3 run in parallel and share no files. They do not depend on D3 to D8. Work on S4 can start on a local branch with S1 to S3. The S4 PR opens after S1 to S3 merge.

## Known limits

The owner decided that a form that only a constructed input reaches is a named limit, not a blocking defect. No public repository of the corpus uses these forms. Issue #194 keeps the list. Each limit gives the form, an example and the effect: which test file can be missed.

- **L1. Fixture name bindings that the binding rule does not see** (see "File reads"). The binding rule reads only the module scope of a file with a fixed test name, and only some namespace writes. There are seven forms:
  - a class attribute `class TestB: X = repo_method`;
  - `sys.modules[__name__].X = repo_dir`;
  - `from helpers import repo_dir as X` in a collected file with a non-standard name, for example `check_a.py` with `python_files = check_*.py`;
  - `fx = pytest.fixture` and `@fx(name="X")`;
  - `@getattr(pytest.mark, "parametrize")("X", [...])`;
  - `global X` in a function that the module calls;
  - `globals()["X"] = ...` in a nested function.

  Effect: soll reads a fixture as temporary, and a test that reads a repository path through it can be missed.

  A sys.path edit has the same effect (the FixtureParam class). Example: `class TestB: X = repo_method` next to a temporary fixture `X`, and `@pytest.fixture def add_path(X): sys.path.insert(0, str(X))`. soll reads X as temporary, so the edit does not taint its file. A static import of a repository module still gives a candidate report.

  A read through a fixture name that module scope binds to a repository path is not L1. Example: `X = repo_fixture` with an imported `repo_fixture`. The read gives a Param site. In test code, a read through a parameter taints the file. A narrower rule (taint only when the parameter is not a temporary fixture) is issue 206.

- **L2. A hook bound by assignment.** Example: `pytest_collection_finish = _count` in a `conftest.py`. soll gives `afterDeselectHook` only for a `def` hook. Effect: a selected test that reads `session.items` can get another result than in the full run.
- **L4. A text that goes through a container into a temporary script.** Examples: a dict that maps a script path to its text, and a list of lines. Effect: a test that runs the script with a repository path in the text can be missed.
- **L5. A text with a repository path in other process channels** (see "File reads"). Examples: the `env` argument of `os.exec*e` and `os.spawn*e`, and a stdin stream with another name, for example `w = p.stdin` and then `w.write(text)`. Effect: a test that runs a program with that text can be missed.
- **L6. A shell word with `$`, a backquote or `~`** (see "Data arguments"). Example: `subprocess.run("tool $HOME/x.txt", shell=True)` where the word names a repository file. Effect: the word gives no record, and a change of that file can be missed.
- **L7. A value that names the working directory, the directory of the file or one of their ancestors, in a literal or a working-directory value** (see "Data arguments"). Examples: `.`, `..` and `Path.cwd()`. A computed value anchored at `__file__` gives a record. Effect: in a module that is not a test module, a tool that reads the whole directory has no edge to the files below it. In a test module, the class 2 test literals can give these edges.
- **L8. The argument list of the CI command.** The entry has one `--deselect` pair for each unselected node id. With a path of 30 characters, 3 000 test files give about 180 000 bytes with the pointers (132 000 bytes of strings and 48 000 bytes of pointers). Each unselected node id gives the two arguments `--deselect` and `<path>::`, which use 44 bytes of strings and 16 bytes of pointers, 60 bytes in total. The argument size limit of a default Linux system is 2 MiB (`getconf ARG_MAX` gives 2097152), for the strings and their pointers. Effect: with this path length, a repository with about 35 000 test files reaches the limit, and the command does not start.
- **L9. A text that reaches a temporary write through another binding form** (see "File reads"). Example: a default in a helper whose call passes no text. Effect: the write gives no site, and a test that runs the written script can be missed. A fixture that returns a repository path is the class 2 gap (issue #181).
- **L10. A computed interpreter outside the repository** (see "Program words"). Example: in a helper module, `[Path("/usr/bin/python3"), "tools/gen.py"]`. The expression is not an interpreter, so `tools/gen.py` gives no record and no site. Effect: a change of `tools/gen.py` can miss the test.
- **L11. The output for many unread doctest files** (see "Config discovery"). Each pair of a config and a file that its `--doctest-glob` pattern matches with an unread suffix gives one error. Each such file gives one reason. Effect: a repository with many such files gets a long output. No test file is missed, because the entry gets `runAll`.
- **L12. The prefix of a parameter path** (see "File reads"). One form gives a wrong prefix: a prefix that starts with a name of the file directory and has more text before the next `/`, for example `f"{HERE}x/{name}"`. Effect: the directory dependency can name another directory, and a change of a data file can miss the test.
- **L13. A path constant that another module defines** (see "File reads"). Example: `from helpers import TOOL` with `TOOL = Path(__file__).parent.parent / "scripts" / "zqtool.py"` in `tests/helpers.py`, then `script.write_text(f"python3 {TOOL}\n")`. The walk treats an imported name as harmless. Effect: a test that runs the written script can be missed. The fix needs a rule for imported values, and it adds sites in public repositories. So it is a limit of the class 2 gap family (issue #181).
- **L14. A bare directory word in a data argument** (see "Data arguments"). A word without a slash or a dot is not read as a path. Example: `["ls", "data"]` in a helper module, with a change of `data/f.txt`. Effect: the word gives no record, and a test that depends on that file can be missed. `["ls", "./data"]` gives the record.
- **L15. A reader in a helper module that is not a test-named file, with no prefix or no bound** (see "File reads"). Examples: `open("%s/%s" % (FIXTURES, name))`, and a path constant built with `+` in a helper (`DATA = os.path.dirname(__file__) + "/data"`, then `open(DATA + "/" + name + ".txt")`). The site is Param without a prefix, or Unbounded. A helper module gets no report (D2). Effect: a change of the data file can miss the test. An Unbounded site in a test-named file or in a `conftest.py` gives a report and a taint. A Param site in a collected test file gives a taint.
- **L17. A path method on an object that soll cannot show to be a path** (see "File reads"). The methods are `open`, `glob`, `rglob`, `iterdir` and `walk`. Example: `DATA.open()` with `DATA` imported from `tests/helpers.py`. Effect: the call gives no record and no site, so a test that reads a file this way can be missed. The methods `read_text` and `read_bytes` are not part of this limit: they follow the rules of "File reads" for each receiver. This limit belongs to the class 2 gap family (issue #181) and to L13.
- **L18. The program path argument of `os.execv` and `os.spawnv`** (see "Subprocess calls"). Example: `os.spawnv(os.P_WAIT, f"scripts/{name}.sh", ["x"])`. The parser reads only the argv list of the launch call (`PROCESS_CALLS` in `crates/parser/src/python/commands.rs`), not the path argument. Effect: a change of the script can miss the test. The same word in argv[0] (`[f"scripts/{name}.sh"]`) selects the test.
- **L19. A prefix directory that has no tracked file** (see "File reads"). Example: a helper runs `f"newdir/{name}.sh"`, and `newdir/build.sh` exists only in the working tree, untracked. With `--base` or `--changed`, and without `--include-untracked`, the directory dependency sees tracked files only. Effect: the test is missed until the file is tracked. After a commit it selects the test.

These limits are also named in the text:

- **The class 2 gap** (issue #181, see "Site classes"). A function reads a file or runs a program through a parameter, and the caller passes a computed value. Example: `def run_tool(directory): subprocess.run([str(directory / "tool")])`, and a test calls `run_tool(compute_directory())`. Effect: a change in the computed directory can miss that test.
- **The program word forms** (issue #189, see "Program words"). A program word that joins a parameter and a relative literal gives an Unbounded site, not Param. Example: `def run(directory): subprocess.run([str(Path(directory) / "tool")])`. Effect: each test file that reaches the module is selected for each change. A whole-word parameter with a default, `def run(program="bin/tool")` with the call `run()`, gives no record at the caller. A change of `bin/tool` can then miss the test.
- **The depth limits of the evaluators** (see "File reads"). The path evaluator stops at depth 24 (`paths.rs`, `writes.rs`). The name and derivation evaluators stop at depth 64 (`values.rs`, `derivation.rs`). Example: a path built from 30 nested `os.path.join` calls. Effect: the expression keeps its site, so soll selects more tests. No test file is missed.

The code closes three more gaps of review round 10: a free temporary name, a computed interpreter in an argv list and a computed shell word anchored at the working directory. Limit L3 of issue #194, an oversized doctest text file, is also closed (see "File size"). L16 is closed (PR 203): the taint step taints test code with a Param read (see "File reads"). The cost is false taint for a test that reads through a helper parameter that holds a temporary path. The narrower rule is issue 206.

A script with more than 4 `cd` commands is a rule, not a limit (see "Loops over literals").

## Decisions

| ID  | Topic                                            | Decision                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| --- | ------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D1  | Which unanalysable sites taint their file        | Classes 1 to 4 of section 4                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| D2  | Where soll reports reads with an unresolved path | Only in files named `test_*.py`, `*_test.py` and `conftest.py`, and in doctest text files. A file that a pytest run collects also gets the taint, without a report. The examples of a doctest follow the rules of their file. Production reads are a documented gap.                                                                                                                                                                                                                                                                                                                                                                              |
| D3  | Changes to Python manifests and config files     | A. A change to `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt` (for example `test-requirements.txt` and `dev-requirements.txt`), each `.txt` and `.in` file at any depth below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions` or `mise.toml` selects all tests of that Python project. |
| D4  | Precision                                        | A. File-level edges only. No symbol filter through `__init__.py` re-exports.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| D5  | Consumer interface                               | A. The consumer interface is `soll affected pytest`. No PyPI plugin package.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| D6  | Measurement on application code                  | A. A read-only measurement ran on private application code. Its numbers stay private.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| D7  | Existing Python import cycles                    | A. Existing cycles go into a baseline. With `--strict`, CI fails on a cycle that is not inside one baseline cycle: a new cycle, or a cycle with a new member. A baseline cycle that is not a current cycle goes into `removable` and does not fail the check.                                                                                                                                                                                                                                                                                                                                                                                     |
| D8  | Edges in the cycle check                         | A. The cycle check counts each runtime import, also imports inside functions.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

### D3. Changes to Python manifests and config files

- **Decision:** A. A change to `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt` (for example `test-requirements.txt` and `dev-requirements.txt`), each `.txt` and `.in` file at any depth below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions` or `mise.toml` selects all tests of that Python project.
- **Reason:** A is safe and simple. A precise diff waits until a replay shows how often A fires.

Files: `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt` (for example `test-requirements.txt` and `dev-requirements.txt`), each `.txt` and `.in` file at any depth below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions`, `mise.toml`.

Code: the projection sets `runAll` with the reason `manifestChanged`. The file list is `PYTHON_MANIFESTS` in `crates/plugin/src/builtins/pytest/manifest.rs`. A `.txt` or `.in` file at any depth below a directory named `requirements` matches. This is a superset of a direct child, because no Python run shows that `pip -r` cannot read a nested file.

Scope: D is the directory of the changed file. For a file below a directory named `requirements`, D is the parent of the topmost such directory, because these files belong to the Python project that holds that directory. So root `requirements/dev.txt` has the same scope as root `requirements.txt`. A changed file of the list in directory D sets `runAll` for each entry whose rootdir is D or below D. It also sets `runAll` for the entry of the run that governs D, which is the entry with the nearest rootdir at or above D. When no entry matches these two rules, it sets `runAll` for each entry. A deleted file of the list has no node, so the `deletedFile` rule sets `runAll` for each entry.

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

- **Decision:** A. Existing cycles go into a baseline. With `--strict`, CI fails on a cycle that is not inside one baseline cycle: a new cycle, or a cycle with a new member. A baseline cycle that is not a current cycle goes into `removable` and does not fail the check.
- **Reason:** The check can start now, and the baseline stops new cycles while teams fix the old cycles.

- **A:** a baseline with the member set of each cycle. With `--strict`, CI fails on a cycle that is not inside one baseline cycle: a new cycle, or a cycle with a new member. A baseline cycle that is not a current cycle goes into `removable` and does not fail the check. A cycle that loses members goes into `removable`. The team then removes it from the baseline.
- **B:** fix first. The Python cycle check starts after each cycle is removed.

### D8. Edges in the cycle check

- **Decision:** A. The cycle check counts each runtime import, also imports inside functions.
- **Reason:** A function-level import also runs in the tests, so a cycle through it also widens the selection.

- **A:** each runtime import, also imports inside functions.
- **B:** module-level imports only, as pylint `cyclic-import` does.

Impact of A: a function-level import that works around a cycle today also fails the check.
