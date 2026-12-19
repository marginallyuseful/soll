# python-ground-truth-global

A third synthetic corpus for the pytest ground truth. It has the patterns that make soll run all tests of the whole project, and the tainted conftest.py files that make soll select each test file below them. The main corpus (`../python-ground-truth/`) has none of them, so its soll selection measures precision. Here a selection of all tests is the expected answer.

All code here is synthetic.

## Files

- `repo/`: the project. Pytest settings are in `repo/pyproject.toml`. `addopts` is `@opts.txt`.
- `repo/setuppy_plug/`: a small project with a `pytest11` entry point in `setup.py`. The driver installs it as editable.
- `runs.json`: one entry, the session `global`. The entry has `editable`, the list of projects that uv installs as editable. The other fields are as in `../python-ground-truth-config/`.
- `mutations.json`: as in the main corpus. Each entry also has `run`. The mutations keep the ids that they had in the main corpus.
- `expected.json`: the recorded ground truth. Do not edit it by hand.

The driver `../../../../scripts/python-ground-truth.ts` runs the corpus with `uv run --no-project`. It does not grow the oversized module.

## Patterns

The numbers are the numbers of the main corpus.

| # | Pattern | Where | soll reason | Markers |
|---|---------|-------|-------------|---------|
| 29 | Form a: `pytest_collection_modifyitems` in `tests/hook_tests/conftest.py` runs for every item of the session. `break-hook-xfail-all` fails every test file | `tests/hook_tests/` | `afterDeselectHook` | |
| 63 | Class 4, `sys.path` edit that soll cannot evaluate: `tests/syspath_tests/conftest.py` inserts a directory from the environment with a default. A raise in `extra/extra_mod.py` fails its importer | `extra/`, `tests/syspath_tests/` | taint of the conftest.py | |
| 64 | Class 4, unresolved read in a `conftest.py`: a fixture reads `c.json` from a directory that comes from the environment. A corrupt file fails each user of the fixture | `data/c.json`, `tests/cfgread_tests/` | taint of the conftest.py | |
| 66 | Session conftest in a directory without a test file. `tests/hooks_only/conftest.py` has a `pytest_collection_modifyitems` hook. `break-hooks-only-xfail-all` makes the hook mark each item as strict xfail, so each test file fails | `tests/hooks_only/` | `afterDeselectHook` | |
| 70 | `@opts.txt` in `addopts`. pytest reads the argument file, so an unknown flag in it is a startup failure. pytest does not load a `-p` plugin of the argument file: the early plugin scan sees only `@opts.txt`. So a raise in `tests_support/early2.py` is a control | `opts.txt`, `tests_support/early2.py` | `unparsedConfig` | `expect: no-failure` on `raise-tests-support-early2` |
| 72 | `pytest11` entry point in `setup.py`. A raise in the plugin is a startup failure. A changed fixture value fails its user | `setuppy_plug/` | `unreadEntryPoints` | |

## Why a separate corpus

Each pattern gives `runAll` for every change of the repository, also for a change that has nothing to do with it. In the main corpus, the selection was each test file for each mutation. A miss was then impossible and the share of selected test files was always 1.

Add a pattern here when soll gives `runAll` for the whole project because of it. Add it also when a tainted `conftest.py` makes soll select each test file below it. Patterns 63 and 64 are such patterns.

## Regenerate and check

Run from the repository root. The command covers all corpora.

```bash
bun scripts/python-ground-truth.ts --write
bun scripts/python-ground-truth.ts --check
```

`--only <id>` takes a mutation id of any corpus. A corpus without a selected mutation does not run.
