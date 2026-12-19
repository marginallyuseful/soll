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
  - `args`: the arguments for pytest, relative to `cwd`: `-c <config>`, `--rootdir .`, then `--deselect <file>::` for each test file of the entry that is not selected. `args` has no path argument. So pytest collects like the full run of the entry: it applies `testpaths` or the working directory, and it loads the same conftest.py files, plugins and test modules at the same time and in the same order. Then it runs only the items of the selected files. The prefix `<file>::` deselects each item of a file, also the doctest items, and no item of another file. pytest gives a node id relative to the rootdir only to a file at or below it, so a test file outside the rootdir is never deselected (a superset). A test file that the run collects and soll does not list also stays selected. An entry with a config has no `--confcutdir`, so pytest takes the confcutdir of the full run: the `--confcutdir` of `addopts`, else the directory of the config. An entry without a config has `-c /dev/null`, an empty config, so pytest does not read a nested config. It also has `--confcutdir .`. With `runAll`, or with no selected file, `args` has no `--deselect`.
  - `runAll` and `reasons`: `runAll` is true for a project with a config that soll cannot read (`unparsedConfig`), and for each project when a changed file has no node (`deletedFile`, a deleted file).
  - `manifestChanged`: a changed Python manifest or environment file sets `runAll`. No import edge points to these files, and a dependency bump can break any test of the project. The files are the D3 list of the Python design brief: `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt`, each `.txt` and `.in` file below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions` and `mise.toml`. For a file below a directory named `requirements`, D is the parent of the topmost such directory. Else D is the directory of the file. A file in directory D sets `runAll` for each entry whose rootdir is D or below D, and for the entry of the run that governs D. With no such entry, it sets `runAll` for each entry. A deleted file of the list has no node, so the `deletedFile` rule sets `runAll` for each entry.
  - `unreadEntryPoints`: a `setup.py` that declares `pytest11` entry points sets `runAll` for the entries of its project, like a changed manifest in its directory. soll does not read these entry points, so it does not know the plugins that each run loads.
  - Taint: the CLI adds each file that reaches a tainted Python file to the affected set of each change. A tainted file has a site of unknown reach (class 4, a `NON_LITERAL_IMPORTS` entry) or is above the parse limit (`python.oversized`). Such a file can import or read any file. An unresolved reader call taints only a test file or a conftest.py; in a production file it gives no report and no taint (a documented gap). An `exec` or `eval` of code that soll cannot read and a write to `sys.modules` (class 3) give an error report and no taint.
  - Warnings: an unknown `addopts` option goes into the `warnings` array of the output, not into `errors`, so `--strict` does not fail on it. The other diagnostics stay errors.
  - CI rule: a job runs `cd <cwd> && pytest <args>` from the repository root when `runAll` is true or `testFiles` is not empty. In the other cases it does not run pytest, because `args` without a file runs each test.
  - Known limits: `/dev/null` exists only on POSIX systems. The CI run imports each test module of the entry during collection, also the deselected ones, so its collection time is the collection time of the full run. A test in a deselected file does not run, so it no longer runs before a selected test. A selected test that passes or fails only because of the state that such a test leaves gives another result than in the full run.
- **`generated-sources` plugin** -- `[plugins.generated-sources]` rules map an untracked generator output to its tracked sources. An import of the output resolves to a virtual node with edges to the sources. See `docs/context/workspace-config.md`.
- **`python-cycles` plugin** -- `soll check python-cycles [--strict]` lists the import cycles of Python files, including imports inside functions. `--strict` fails on a cycle or cycle member that `python-cycles.baseline.json` at the repository root does not list. The baseline is a JSON list of cycles, each a list of paths.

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
