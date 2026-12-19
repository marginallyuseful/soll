# python-ground-truth-config

A second synthetic corpus for the pytest ground truth. The main corpus (`../python-ground-truth/`) has one pytest session. This corpus has one session for each entry of `runs.json`, because its patterns need a different config, working directory or command line for each session.

All code here is synthetic.

## Files

- `repo/`: the project. Each session has its own directory or arguments.
- `runs.json`: one entry per pytest session. Each entry has `id`, `cwd`, `rootdir`, `args`, optional `candidates` and optional `with`.
  - `cwd` is the working directory of pytest. `rootdir` is the directory that pytest uses as rootdir. Both are relative to `repo/`.
  - `args` go to pytest after the fixed options.
  - `candidates` are the file globs that can fail. The default is `test_*.py` and `*_test.py`.
  - `with` are extra pinned packages.
- `mutations.json`: as in the main corpus. Each entry also has `run`, the id of the one session that runs it.
- `expected.json`: the recorded ground truth. `runs` has the baseline test files of each session. Each mutation result has its `run`. Do not edit it by hand.

The driver `../../../../scripts/python-ground-truth.ts` runs each corpus as its own set of pytest sessions. It installs only pytest and the pins of the session, with `uv run --no-project`. File names in a result are relative to `repo/`.

## Patterns

| # | Pattern | Session | Where |
|---|---------|---------|-------|
| 78 | Ini-format configs: `pytest.ini`, `tox.ini` (section `[pytest]`) and `setup.cfg` (section `[tool:pytest]`). The value `python_files = chk_*.py # test_*.py` keeps the comment: ini has no inline comments, so `#` and `test_*.py` are globs. The test file `test_*.py` runs. Dropping the comment text drops the file from the run, and its baseline file has no testcase. `chk_other.py` (and `nested/tests/test_other.py`) keeps one test in the run, because a run without a test has exit code 5, which the driver reports as a run error | `ini-pytest-ini`, `ini-tox-ini`, `ini-setup-cfg` | `ini_pytest/`, `ini_tox/`, `ini_setup/` |
| 79 | Nested config with `-c`: `pytest -c nested/pytest.ini nested/tests`. The rootdir is the directory of the config file, so file names are relative to `nested/`. The config sets `python_files = chk_*.py` and `pythonpath = lib` | `nested-config` | `nested/` |
| 80 | `pythonpath` is relative to the config directory, not to the rootdir. `pytest -c sub/pytest.ini --rootdir . sub/tests` has `pythonpath = lib`. pytest adds `sub/lib`, not `lib`. A raise in `sub/lib/m.py` fails `sub/tests/test_m.py`. The decoy `lib/m.py` has another value, so the test would fail if pytest used the rootdir. A raise in the decoy is a control | `nested-pythonpath` | `sub/`, `lib/` |
| 81 | `--confcutdir cc/inner`: pytest does not load `cc/conftest.py` above the cut directory. A raise in `cc/conftest.py` is a control. A raise in `cc/inner/conftest.py` stops pytest at startup | `confcutdir` | `cc/` |
| 82 | Checker flag: `addopts = --mypy` with pytest-mypy pinned. `app/service.py` imports `mypy_only.types` only under `if TYPE_CHECKING:`, so the test run never loads it. A rename or a type change in the module fails the mypy item of `app/service.py`. pytest-mypy puts its `mypy-status` item on the first collected file, `app/__init__.py`, so that file fails with each mypy error. A syntax error in the module fails only that status item, because `mypy_only/` is not under `testpaths`. A raise at import is a control: mypy accepts it and no test loads the module | `checker-flag` | `typed_proj/` |
| 83 | Checker flag, status item on a test file: `testpaths = tests`, so the first collected file of the run is `tests/test_status.py` and pytest-mypy puts its `mypy-status` item there. `status_app/service.py` imports `status_only.shapes` only under `if TYPE_CHECKING:`, and no collected file is a module that mypy reports. The module names differ from those of pattern 82, so an import resolves to one project. A syntax error in `status_only/shapes.py` fails only the status item. A rename of `Thing` is not a mutation of this pattern. In a probe run, pytest-mypy passed it, although plain `mypy tests/test_status.py` reports an error in `status_app/service.py`. A raise at import is a control. The session has the pins of pattern 82 | `checker-status` | `typed_status/` |

## Markers

The corpus has no `gap` marker. A `no-failure` result with `"expect": "no-failure"` is a control.

## Regenerate and check

Run from the repository root. The command covers all corpora.

```bash
bun scripts/python-ground-truth.ts --write
bun scripts/python-ground-truth.ts --check
```

`--only <id>` takes a mutation id of any corpus. A corpus without a selected mutation does not run.
