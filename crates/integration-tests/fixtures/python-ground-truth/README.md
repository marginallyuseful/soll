# python-ground-truth

A synthetic Python project with a pytest suite. It gives the ground truth for the soll pytest selection: for each mutation, the test files that fail in a full pytest run. The soll selection must contain every failing test file. The slice that compares them comes later.

All code here is synthetic.

## Files

- `repo/`: the project. Pytest settings are in `repo/pyproject.toml`.
- `mutations.json`: one entry per mutation (`id`, `file`, `kind`, `find`, `replace`, `pattern`, optional `gap`, optional `expect`).
- `expected.json`: the recorded ground truth. Do not edit it by hand.
- `../../../../scripts/python-ground-truth.ts`: the driver.

## Patterns

| # | Pattern | Where |
|---|---------|-------|
| 1 | Direct import of a function | `basic/math_ops.py` |
| 2 | Package chain: a raise in `chain/__init__.py` breaks each importer of `chain.sub.mod` | `chain/` |
| 3 | Re-export in `__init__.py`: a raise in `reexp/beta.py` breaks a test that imports `Alpha` | `reexp/` |
| 4 | Relative imports (`from .`, `from ..`) | `rel/` |
| 5 | src layout (`src/` on `pythonpath`) | all of `src/` |
| 6 | Namespace package, portions in `src/` and `plugins_root/` | `nsp/` |
| 7 | conftest chain: root fixture, nested override, nested-only fixture | `conftest.py`, `tests/chain_tests/conftest.py` |
| 8 | Autouse fixture in a nested conftest | `tests/auto_tests/conftest.py` |
| 9 | `pytest_plugins` in the root conftest | `tests_support/plugin.py` |
| 10 | `-p tests_support.early` in `addopts` (hook and fixture) | `tests_support/early.py` |
| 11 | `mock.patch("pkg.mod.func")` with no other import of the module | `patchpkg/` |
| 12 | `monkeypatch.setattr("pkg.mod.CONST", value)` | `cfgpkg/` |
| 13 | Test reads `Path(__file__).parent / "data" / "x.json"` | `tests/data/x.json` |
| 14 | Production code reads a repository data file (documented gap, `"gap": "production-read"`) | `prodread/`, `data/` |
| 15 | Test runs a repository script with `subprocess` and `sys.executable` | `scripts/tool.py` |
| 16 | `importlib.import_module` with a literal name | `dyn/loader.py` |
| 17 | `importlib.import_module` with a computed name (f-string over a list) | `dyn/registry.py`, `dyn/plugins/` |
| 18 | Import under `if TYPE_CHECKING:`. Its mutations are controls (`"expect": "no-failure"`) | `typed/` |
| 19 | Import cycle through a function-level import | `cyc/` |
| 20 | `sys.path.insert` in a conftest for a non-package directory | `devtools/`, `tests/devtools_tests/conftest.py` |
| 21 | Test module in a test package that depends on its `__init__.py` | `tests/pkg_tests/` |

## How the driver counts failures

- A failed or errored test counts as a failure of its file.
- A collection error counts as a failure of the affected test files. A broken nested `conftest.py` fails every test file in its directory.
- A test file that produces no testcase at all counts as failed.
- A broken root `conftest.py` or a broken `-p` plugin stops pytest before it writes a report. The outcome is `startup-failure`. Every test file counts as failed.
- The driver adds `--continue-on-collection-errors`. Without it, one collection error stops the run and hides the other files.

## Regenerate and check

Install `uv` and `bun` first. Run from the repository root.

```bash
bun scripts/python-ground-truth.ts --write   # regenerate expected.json
bun scripts/python-ground-truth.ts --check   # exit 1 when the result differs
```

Options: `--jobs N` (default 2), `--only <id>[,<id>]` with `--check` for a debug subset.

The driver fails when the baseline fails, when a control mutation fails a test, or when a non-control mutation fails no test.
