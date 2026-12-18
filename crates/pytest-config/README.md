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
| `session_conftests(path)` | Each conftest.py that a full run loads, also in other directories. |
| `plugin_modules()` | Modules from `-p` in addopts and from `pytest11` entry points. |
| `sys_path_roots(path)` | Directories that pytest can put on `sys.path`. |
| `config_files(path)` | Files with a config name in the directory of the path and each ancestor. |
| `diagnostics()` | Config files that do not parse, and other read problems. |

Paths are root-relative strings with forward slashes. The root directory is the empty string.
`sys_path_roots` prints the root directory as `.`.

## Rules

- The nearest directory with a config file wins. Inside a directory the order is
  `pytest.toml`, `.pytest.toml`, `pytest.ini`, `.pytest.ini`, `pyproject.toml`, `tox.ini`, `setup.cfg`.
- `pytest.ini`, `.pytest.ini`, `pytest.toml` and `.pytest.toml` count even when empty.
  `tox.ini`, `setup.cfg` and `pyproject.toml` count only with a pytest section or table.
- A `pyproject.toml` without a pytest table sets the rootdir only when no config file exists above.
- `config_for` follows pytest 9. It does not decide which tests run.
- `is_test_file` models one session for each directory that is the repository root or has a config-named file.
  The session uses the nearest governing config at or above that directory.
  The result is true when any such session collects the path.
  When no config exists, the defaults apply.
- Pytest 8.4 and 9 pick different config files when `pytest.toml`, `.pytest.toml` or a native `[tool.pytest]` table exist.
  The crate models both versions, so the result is the superset.
- `testpaths` apply only when the run starts in the config directory. They follow `glob.iglob(recursive=True)`.
  `**` matches zero or more directories, and hidden names match only a pattern that starts with a dot.
  An entry can be a file. An entry that matches no tracked path falls back to the whole directory.
- `norecursedirs` and virtualenv markers apply below a `testpaths` entry or the invocation directory, not to it.
- An initial `.py`, `.txt` or `.rst` file is collected without `python_files` or a doctest glob.
- `python_files` applies to `.py` files only.
- A pattern with a slash matches the absolute path, so the checkout path is part of the match.
  Soll does not know that path. A `python_files` or doctest glob pattern therefore also matches
  each suffix that follows a star or a slash. `norecursedirs` keeps the strict match.
- INI values follow iniconfig, not configparser. The reader drops a byte order mark and splits lines like `str.splitlines`.
- A config file that does not parse has `parsed` false. Every file is a test for that config.
- `conftest_chain` goes up to the repository root. It ignores `confcutdir`, because CI can set it.
- `session_conftests` lists the conftest files that a session loads. Their session hooks can act on any test.
- `sys_path_roots` adds the basedir of each conftest and of each file collected in the session,
  because `sys.path` grows during collection. Importlib mode adds no basedir.
- `config_files` returns every tracked file with a config name in the path directory and each ancestor.
  An edit can make a file that does not govern now govern later.
- `plugin_modules` reads `-p`, `[project.entry-points]`, `[tool.poetry.plugins]` and `[options.entry_points]` in setup.cfg.
  A `setup.py` that names `pytest11` gives a diagnostic, because soll does not parse Python.
- The checker flags `--mypy*`, `--ruff`, `--flake8`, `--pylint`, `--black`, `--isort`, `--pycodestyle` and `--flakes`
  make `.py` and `.pyi` files test items.

## Known gaps

Soll does not see these inputs:

- `PYTEST_ADDOPTS`
- `PYTEST_PLUGINS`
- `-o` overrides
- command-line arguments
- the options `--nbval` and `--doctest-rst`, which collect `.ipynb` and `.rst` files
- runs that start in a directory without a config-named file
- `testpaths` that point outside the directory of their config

## Architecture position

This crate reads files through `soll_core::vfs::Vfs`. It has no graph knowledge.
A later slice wires it into the plugin system.
