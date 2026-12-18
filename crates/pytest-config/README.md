# soll-pytest-config

Pytest configuration reading for Soll.

## Why this crate exists

Soll must select the pytest tests that a change can break, with no missed failures.
Pytest loads conftest.py files, plugins and config files that no import statement names.
This crate finds them, so a later slice can add the missing graph edges.

## What it answers

`PytestProjects::discover` reads the tracked files once. Then you can ask, for a path:

| Method | Answer |
|--------|--------|
| `config_for(path)` | The config file that governs the path. |
| `is_test_file(path)` | Whether a full pytest run collects the path. |
| `conftest_chain(path)` | Tracked conftest.py files from the root to the path directory. |
| `plugin_modules()` | Modules from `-p` in addopts and from `pytest11` entry points. |
| `sys_path_roots(path)` | Directories that pytest puts on `sys.path`. |
| `config_files(path)` | Config files in the directory of the path and each ancestor. |
| `diagnostics()` | Config files that do not parse, and other read problems. |

Paths are root-relative strings with forward slashes. The root directory is the empty string.
`sys_path_roots` prints the root directory as `.`.

## Rules

- The nearest directory with a config file wins. Inside a directory the order is
  `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `pyproject.toml`, `tox.ini`, `setup.cfg`.
- `pytest.ini`, `.pytest.ini`, `pytest.toml` and `.pytest.toml` count even when empty.
  `tox.ini`, `setup.cfg` and `pyproject.toml` count only with a pytest section or table.
- A `pyproject.toml` without a pytest table sets the rootdir only when no config file exists above.
- INI values follow iniconfig, not configparser.
- The crate supports pytest 8.4 and 9. Where they differ, it takes the superset.
- `conftest_chain` goes up to the repository root. It ignores `confcutdir`, because CI can set it.
- `config_files` returns a superset of the one file that pytest uses.

## Known gaps

Soll does not see these inputs:

- `PYTEST_ADDOPTS`
- `PYTEST_PLUGINS`
- `-o` overrides
- command-line arguments

## Architecture position

This crate reads files through `soll_core::vfs::Vfs`. It has no graph knowledge.
A later slice wires it into the plugin system.
