# soll-plugin

Plugin system for composing fact collectors, reducers, and CLI projections.

## Why this crate exists

Groups related components (fact collectors, specifier/graph/enrichment reducers, CLI projections) into cohesive units called plugins. This replaces the previous approach of manually wiring individual collectors and reducers in `compose_pipeline()` and `FactCollectorRegistry::with_defaults()`.

## Architecture

- **`Plugin` trait** -- extension point that declares what a plugin contributes.
- **`PluginRegistry`** -- owns all registered plugins, builds fact registries and reducer pipelines.
- **`PluginConfig`** -- `soll.toml` `[plugins]` section, per-plugin enable/disable and feature overrides.
- **Built-in plugins** -- jest, vitest, bun, rust, php, kotlin, python, pytest, gha, dynamic-imports.
- **`pytest` plugin** -- adds an edge from each pytest test file to the conftest.py files, config files and plugin modules of its session. `soll affected pytest` prints one entry for each pytest run (a project):
  - `rootdir` and `config`: the directory of a config file and its path, each relative to the repository root. The rootdir of the repository root is `.`. A repository root without a config has one entry with no config, for the run with the default settings.
  - `cwd`: the working directory of the run, relative to the repository root. It is the rootdir.
  - `testFiles`: the affected test files of the entry, relative to `rootdir`. A test file is in the entry of each run that collects it: the config that is nearest to it, each config above it whose run collects it, each config whose `testpaths` reach it from another directory, and the run with the default settings at the repository root.
  - `args`: the arguments for pytest, relative to `cwd`: `-c <config>`, `--rootdir .`, then `--deselect <file>::` for each test file of the entry that is not selected. `args` has no path argument. So pytest collects like the full run of the entry: it applies `testpaths` or the working directory, and it loads the same conftest.py files, plugins and test modules at the same time and in the same order. Then it runs only the items of the selected files. The prefix `<file>::` deselects each item of a file, also the doctest items, and no item of another file. A test file that the run collects and soll does not list also stays selected. An entry with a config has no `--confcutdir`, so pytest takes the confcutdir of the full run: the `--confcutdir` of `addopts`, else the directory of the config. An entry without a config has `-c /dev/null`, an empty config, so pytest does not read a nested config. It also has `--confcutdir .`. With `runAll`, or with no selected file, `args` has no `--deselect`.
  - `runAll` and `reasons`: `runAll` is true for a project with a config that soll cannot read (`unparsedConfig`), and for each project when a changed file has no node (`deletedFile`, a deleted file).
  - Rule after collection: the CI run is the same as the full run up to pytest's own deselect step. After that step, each difference is a `runAll` reason or a known limit.
  - `afterDeselectHook`: a conftest.py or plugin module that defines `pytest_collection`, `pytest_collection_finish`, `pytest_collection_modifyitems`, `pytest_deselected`, `pytest_report_collectionfinish` or `pytest_runtestloop` at module level sets `runAll`. These hooks see the item list, the deselected items or the counts after the deselect step. soll does not read the hook options, so each `pytest_collection_modifyitems` counts and each `pytest_collection` counts as a wrapper. A conftest.py sets `runAll` for each entry whose rootdir is at, above or below its directory, and for each entry whose run loads it. Another file sets `runAll` for each entry.
  - `testFilesOutsideRootdir`: a run that collects a test file outside its rootdir sets `runAll` and has no `--deselect`. pytest gives such a file a node id relative to its initial path, so the node id can equal the `<file>::` prefix of a file inside the rootdir.
  - `manifestChanged`: a changed Python manifest or environment file sets `runAll`. No import edge points to these files, and a dependency bump can break any test of the project. The files are the D3 list of the Python design brief: `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt`, each `.txt` and `.in` file below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions` and `mise.toml`. For a file below a directory named `requirements`, D is the parent of the topmost such directory. Else D is the directory of the file. A file in directory D sets `runAll` for each entry whose rootdir is D or below D, and for the entry of the run that governs D. With no such entry, it sets `runAll` for each entry. A deleted file of the list has no node, so the `deletedFile` rule sets `runAll` for each entry.
  - `unreadEntryPoints`: a `setup.py` that declares `pytest11` entry points sets `runAll` for each entry. pytest loads an installed `pytest11` plugin in each run of the environment, not only in the runs of its project. soll does not model environments.
  - `entryPointsChanged`: a changed `pyproject.toml`, `setup.cfg` or `setup.py` that can declare `pytest11` entry points in its old or new state sets `runAll` for each entry. Such a file has the reach of an installed plugin. soll reads the old state from the base revision, like the F-1 manifest rule. A text counts when it has the word `pytest11`, when a TOML key is `pytest11`, or when soll cannot parse the `pyproject.toml`. A `setup.py` that builds the group name at run time, or that reads its entry points from another file, is not detected.
  - Taint: the CLI adds each file that reaches a tainted Python file to the affected set of each change. A tainted file has a site of unknown reach (class 4, a `NON_LITERAL_IMPORTS` entry) or is above the parse limit (`python.oversized`). Such a file can import or read any file. An unresolved reader call taints a file named `test_*.py`, `*_test.py` or `conftest.py`, and each file that a pytest run collects (for example a file that a `python_files` pattern such as `check_*.py` matches). In another file it gives no report and no taint (a documented gap). A collected file that only `python_files` matches gets the taint and no report. An `exec` or `eval` of code that soll cannot read and a write to `sys.modules` (class 3) give an error report and no taint.
  - Doctest imports: soll reads the imports of the doctest examples. These are the `>>>` and `...` lines in each `.py` file, and in each `.txt`, `.rst` and `.md` file. pytest runs them with `--doctest-modules` (also in conftest.py) and for the doctest text files (`test*.txt` and the `--doctest-glob` patterns). Each import resolves like an import of a file in the same directory. A change of the imported module then selects the doctest file. In a `.py` file, the path refs and the sites of the examples join those of the code, with the same edge, taint and report rules. A doctest text file keeps the imports, path refs and sites of its examples, with the same edge, taint and report rules. A site of unknown reach in a text file taints it and soll reports it. An unresolved reader call in a text file counts as unknown reach, as in a test-named `.py` file, because a text file that pytest collects is a test item. soll skips an example with a syntax error that the parser reports. A text file that pytest does not collect gets edges that select nothing.
  - Literal edges: the Python reducer adds the edges of module and path literals (class 2) only from a file named `test_*.py`, `*_test.py` or `conftest.py` (decision D1).
  - Warnings: an unknown `addopts` option goes into the `warnings` array of the output, not into `errors`, so `--strict` does not fail on it. The other diagnostics stay errors.
  - CI rule: a job runs `cd <cwd> && pytest <args>` from the repository root when `runAll` is true or `testFiles` is not empty. In the other cases it does not run pytest, because `args` without a file runs each test. For an entry with `--deselect`, CI treats exit code 5 as a pass. pytest exits with 5 when it deselects each item, for example when a selected file has no test.
  - Known limits: `/dev/null` exists only on POSIX systems. The CI run imports each test module of the entry during collection, also the deselected ones, so its collection time is the collection time of the full run. A test in a deselected file does not run, so it no longer runs before a selected test. A selected test that passes or fails only because of the state that such a test leaves gives another result than in the full run. Code that reads the item list, the deselected items or the counts after the deselect step (a test or fixture that reads `session.items` or `session.testscollected`, a hook method of a registered plugin object, a hook of a plugin installed from outside the repository) can see another list than in the full run. soll does not detect it. For example, with pytest-xdist the scheduler gets the item list after the deselect step, so it can put a test on another worker than in the full run. With `--maxfail`, the run stops after another count of failed tests than the full run, because the deselected tests do not run.
- **`generated-sources` plugin** -- `[plugins.generated-sources]` rules map an untracked generator output to its tracked sources. An import of the output resolves to a virtual node with edges to the sources. See `docs/context/workspace-config.md`.

## Usage

```rust
use soll_plugin::registry::PluginRegistry;
use soll_plugin::builtins::default_plugins;

let registry = PluginRegistry::new()
    .with_defaults()
    .with_config(&plugin_config);

let fact_registry = registry.build_fact_registry();
let pipeline = registry.build_pipeline(&soll_config);
```

## Development

```bash
cargo nextest run -p soll-plugin
```
