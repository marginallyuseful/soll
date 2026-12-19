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
| `config_files(path)` | Files with a config name in the directory of the path, each ancestor and the config directory of each session that reaches the path from outside, the option files that addopts names with `@`, and the config files of the checkers that addopts enables. |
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
- `--collect-in-virtualenv` in addopts switches the virtualenv markers off. `norecursedirs` still applies.
- The config directory is a literal prefix of each `testpaths` entry. Glob characters in its name do not act as a pattern.
- `testpaths` entries and initial paths can point outside the config directory. Soll adds a session for the config
  to each file below such a root, and to each conftest.py in a directory above such a root.
- A word in addopts that is no option and no option value is an initial path. It replaces `testpaths`.
  Soll resolves it like a `testpaths` entry without a glob. A word that names no tracked path is dropped.
  Soll knows which core options take a value, so `--ignore src` and `-k src` give no path.
  Each word after an unknown option, up to the next option, can be a value or a path, so soll reads both and also keeps `testpaths`.
- `--pyargs` in addopts makes pytest resolve each `testpaths` entry and each initial path as a module name first.
  For the entry `a.b`, soll looks for `a/b/__init__.py` and `a/b.py` below the config directory and below each
  `pythonpath` entry. A path that exists stays a root. An entry that resolves to nothing gives a diagnostic,
  and soll then adds the whole config directory.
- An initial `.py`, `.txt` or `.rst` file is collected without `python_files` or a doctest glob.
- `python_files` applies to `.py` files only.
- `python_files` and doctest globs ignore ASCII case in addition to the exact match, because `fnmatch` folds case on Windows.
  The result is a superset on Linux and macOS. `norecursedirs` keeps the exact match, so it excludes fewer directories.
- `testpaths` entries match with the exact case first. Only when no entry matches exactly does soll add the whole directory,
  like pytest on Linux. A match without case adds a root and does not remove the fallback.
- A bracket expression with a reversed range follows CPython: it drops the range and joins the characters around it.
- A pattern with a slash matches the absolute path, so the checkout path is part of the match.
  Soll does not know that path. A `python_files` or doctest glob pattern therefore also matches
  each suffix that follows a star, a slash, a question mark, or a bracket expression that matches a slash.
  `norecursedirs` keeps the strict match.
- INI values follow iniconfig, not configparser. The reader drops a byte order mark and splits lines like `str.splitlines`.
- A config file that does not parse has `parsed` false. Every file is a test for that config.
- `conftest_chain` goes up to the repository root. It ignores `confcutdir`, because CI can set it.
- `session_conftests` lists the conftest files that a session loads. Their session hooks can act on any test.
  Before collection, pytest also loads the conftest.py of each `test*` directory directly below an initial path.
  `norecursedirs` and virtualenv markers do not apply to that step, so the list has these files too.
- `sys_path_roots` adds the basedir of each conftest and of each file collected in the session,
  because `sys.path` grows during collection. Importlib mode adds no basedir.
- `sys_path_roots` also adds the invocation directory of each session, in every import mode.
  `python -m pytest` puts it on `sys.path`.
- `config_files` returns every tracked file with a config name in the path directory, each ancestor and the directory of each session that reaches the path.
  An edit can make a file that does not govern now govern later.
- `-o` and `--override-ini` in addopts replace `testpaths`, `python_files`, `norecursedirs`, `pythonpath` and
  `flake8-extensions` in pytest 9.2, one level deep. The last override of a key wins. An override of `addopts` has no effect.
  Pytest 8.4 ignores these overrides. Each config therefore has a base variant and an override variant, and soll takes the union.
- A word that starts with `@` in addopts reads more options from a file in the invocation directory.
  Soll does not read that file. The config gets `parsed` false, a diagnostic names the file, and `config_files` lists it.
  Pytest 8.4.2 and 9.2.0 do not load a `-p` plugin that the file names, so the file adds no plugin module.
- `plugin_modules` reads `-p`, `[project.entry-points]`, `[tool.poetry.plugins]` and `[options.entry_points]` in setup.cfg.
  A `setup.py` that names `pytest11` gives a diagnostic, because soll does not parse Python.
- The checker flags `--mypy*`, `--ruff`, `--flake8`, `--pylint`, `--black`, `--isort`, `--pycodestyle`, `--flakes`,
  `--pydocstyle`, `--mccabe` and `--pep8` make `.py` and `.pyi` files test items.
  `--flake8` also makes each file with a suffix of the `flake8-extensions` key a test item.
  `config_files` lists `.flake8` for `--flake8`, `mypy.ini` and `.mypy.ini` for the `--mypy*` options,
  `ruff.toml` and `.ruff.toml` for `--ruff`, `.pylintrc` for `--pylint` and `.isort.cfg` for `--isort`.
- An unknown long option in addopts gives a diagnostic. The known options are the core options of pytest 8.4 and 9.2
  and the checker flags above. A plugin option can add a collector that soll does not know.

## Known gaps

Soll does not see these inputs:

- `PYTEST_ADDOPTS`
- `PYTEST_PLUGINS`
- `-o` overrides on the command line
- other command-line arguments
- the content of an option file that addopts names with `@`
- the options `--nbval` and `--doctest-rst`, which collect `.ipynb` and `.rst` files
- plugins that collect files without a flag, for example pytest-mypy-plugins with `test-*.yml`, `test_*.yml`,
  `test-*.yaml` and `test_*.yaml` files
- runs that start in a directory without a config-named file
- initial paths and `--pyargs` modules for a run that starts below the config directory
- a checker config file that an option names, such as `--mypy-config-file`
- the `test*` directories of the invocation directory as conftest anchors, when `--pyargs` names only modules

## Architecture position

This crate reads files through `soll_core::vfs::Vfs`. It has no graph knowledge.
A later slice wires it into the plugin system.
