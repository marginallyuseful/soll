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
  - `testFiles`: the affected test files of the entry, relative to `rootdir`. A test file is in the entry of each run that collects it: the config that is nearest to it, each config above it whose run collects it, each config whose `testpaths` reach it from another directory, and the run with the default settings at the repository root. When the entry has an affected test file, `testFiles` also has each test file of the run that assigns `pytest_plugins`. pytest loads these plugins only when it imports that file. A plugin acts only on the tests that pytest collects after that file. `testFiles` follows the collection order of the full run: the order of the addopts paths or `testpaths`, then pytest's name order in each directory, with files and directories mixed. pytest 8.4.2 and 9.2.0 use this order.
  - `args`: the arguments for pytest, relative to `cwd`: `-c <config>`, `--rootdir .`, the test files, and the path of each session conftest.py outside the directory chain of the test files. Without the first options, pytest takes the config and the conftest.py files from the config that is nearest to a test file. pytest loads a conftest.py that is a file argument at startup, so its session hooks act on the selected tests like in the full run. The full run loads a conftest.py at startup only when it is on the directory chain of an initial path, or in a `test*` directory of an initial directory. It loads the other session conftest.py files during collection. An entry with a config has no `--confcutdir`, so pytest takes the confcutdir of the full run: the `--confcutdir` of `addopts`, else the directory of the config. An entry without a config has `-c /dev/null`, an empty config, so pytest does not read a nested config. It also has `--confcutdir .`.
  - `runAll` and `reasons`: `runAll` is true for a project with a config that soll cannot read (`unparsedConfig`), and for each project when a changed file has no node (`deletedFile`, a deleted file). It is also true when a session conftest.py that the full run loads during collection assigns `pytest_plugins` (`pluginsInNestedConftest`): the full run then fails at collection. It is also true when such a conftest.py defines `pytest_addoption` or `pytest_configure` (`hookInNestedConftest`), because a file argument calls the hook earlier than the full run. This holds for each such conftest.py outside the directory chain of the test files. For a conftest.py on the chain, it holds for `pytest_addoption`, because the full run cannot read an `addopts` option of that hook and exits 4. It holds for `pytest_configure` when a test file is outside the directory of the conftest.py, because the full run can collect that test file before it calls the hook. `args` then has no test file, so pytest applies the `testpaths` of the config.
  - `manifestChanged`: a changed Python manifest or environment file sets `runAll`. No import edge points to these files, and a dependency bump can break any test of the project. The files are the D3 list of the Python design brief: `pyproject.toml`, `setup.cfg`, `setup.py`, `hatch.toml`, `requirements*.txt`, `*-requirements.txt`, each `.txt` and `.in` file below a directory named `requirements`, `requirements.in`, `constraints*.txt`, `uv.lock`, `poetry.lock`, `pdm.lock`, `Pipfile`, `Pipfile.lock`, `pylock.toml`, `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `tox.ini`, `environment.yml`, `environment.yaml`, `conda-lock.yml`, `pixi.toml`, `pixi.lock`, `.python-version`, `.tool-versions` and `mise.toml`. A file in directory D sets `runAll` for each entry whose rootdir is D or below D, and for the entry of the run that governs D. With no such entry, it sets `runAll` for each entry. A deleted file of the list has no node, so the `deletedFile` rule sets `runAll` for each entry.
  - CI rule: a job runs `cd <cwd> && pytest <args>` from the repository root when `runAll` is true or `testFiles` is not empty. In the other cases it does not run pytest, because `args` without a file runs each test.
  - Known limit: `/dev/null` exists only on POSIX systems.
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
