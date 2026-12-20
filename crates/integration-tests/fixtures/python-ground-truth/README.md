# python-ground-truth

A synthetic Python project with a pytest suite. It gives the ground truth for the soll pytest selection: for each mutation, the test files that fail in a full pytest run. The soll selection must contain every failing test file. `scripts/python-soll-check.ts` compares them (section "Check the soll selection").

All code here is synthetic.

A second corpus with several pytest sessions is in `../python-ground-truth-config/`. A third corpus has the patterns that make soll run all tests of the project or select each test file, in `../python-ground-truth-global/`. The same driver runs all three.

This corpus has none of those patterns. It also has no `conftest.py` that soll taints (patterns 63 and 64 are in the global corpus), because such a conftest makes each test file below it depend on the unknown, and each mutation then selects every test file. So the share of test files that soll selects for a mutation measures the precision of the selection.

## Files

- `repo/`: the project. Pytest settings are in `repo/pyproject.toml`. `addopts` has `--doctest-modules`.
- `repo/localplug/`: a small project with a `pytest11` entry point. The driver installs it with `uv run --with-editable ./localplug`.
- `repo/poetryplug/`: a small project with a `pytest11` entry point in `[tool.poetry.plugins.pytest11]`. `repo/cfgplug/`: the same in `setup.cfg` `[options.entry_points]`. `repo/buildsrc/`: a small project with a src layout that only its build config names. The driver installs all of them as editable, as `localplug`.
- `mutations.json`: one entry per mutation. Each entry has `id`, `file`, `kind`, `pattern`, optional `gap` and optional `expect`.
  - An edit mutation has `find` and `replace`. The `find` text occurs once in `file`.
  - A mutation of kind `add-file` has `content` and creates `file`. The file must not exist.
  - A mutation of kind `delete-file` has no other field and deletes `file`. The file must exist.
- `expected.json`: the recorded ground truth. It has the pytest pin, the Python pin, the baseline test files and one result per mutation. Do not edit it by hand.
- `../../../../scripts/python-ground-truth.ts`: the driver. Before it applies a mutation, it grows `repo/src/oversized/big.py` above 2 MiB in the temporary copy (pattern 75).

Mutation kinds: `raise-at-import`, `raise-at-call`, `break-return`, `rename-symbol`, `corrupt-data`, `syntax-error`, `add-file` and `delete-file`.

## Patterns

Each pattern has a number. A mutation names its pattern in the `pattern` field.

| # | Pattern | Where | Markers |
|---|---------|-------|---------|
| 1 | Direct import of a function | `basic/math_ops.py` | |
| 2 | Package chain: a raise in `chain/__init__.py` breaks each importer of `chain.sub.mod` | `chain/` | |
| 3 | Re-export in `__init__.py`: a raise in `reexp/beta.py` breaks a test that imports `Alpha` | `reexp/` | |
| 4 | Relative imports (`from .`, `from ..`) | `rel/` | |
| 5 | src layout (`src/` on `pythonpath`) | all of `src/` | |
| 6 | Namespace package, portions in `src/` and `plugins_root/` | `nsp/` | |
| 7 | conftest chain: root fixture, nested override, nested-only fixture. `raise-conftest` raises in the root `conftest.py` before `pytest_plugins` is set, so it belongs here | `conftest.py`, `tests/chain_tests/conftest.py` | |
| 8 | Autouse fixture in a nested conftest | `tests/auto_tests/conftest.py` | |
| 9 | `pytest_plugins` in the root conftest | `tests_support/plugin.py` | |
| 10 | `-p tests_support.early` in `addopts` (hook and fixture) | `tests_support/early.py` | |
| 11 | `mock.patch("pkg.mod.func")` with no other import of the module | `patchpkg/` | |
| 12 | `monkeypatch.setattr("pkg.mod.CONST", value)` | `cfgpkg/` | |
| 13 | Test reads `Path(__file__).parent / "data" / "x.json"` | `tests/data/x.json` | |
| 14 | Production code reads a repository data file. Two forms: a path from `__file__` (covered, no marker), and a path from an environment variable with a default from a settings object (gap) | `prodread/`, `data/config.json`, `data/rates.json`; `prodenv/`, `data/limits.json` | `production-read` on `corrupt-prod-limits` |
| 15 | Test runs a repository script with `subprocess` and `sys.executable` | `scripts/tool.py` | |
| 16 | `importlib.import_module` with a literal name | `dyn/loader.py` | |
| 17 | `importlib.import_module` with a computed name (f-string over a list) | `dyn/registry.py`, `dyn/plugins/` | |
| 18 | Import under `if TYPE_CHECKING:`. Its mutations are controls. `raise-src-typed-service` raises after the `__future__` import | `typed/` | `expect: no-failure` |
| 19 | Import cycle. Two forms: a function-level import (`cyc/a.py`, `cyc/b.py`) and a real import-time cycle that loads (`cyc/c.py`, `cyc/d.py` import each other at module level and use the other module only inside functions) | `cyc/` | |
| 20 | `sys.path.insert` in a conftest for a non-package directory | `devtools/`, `tests/devtools_tests/conftest.py` | |
| 21 | Test module in a test package that depends on its `__init__.py` | `tests/pkg_tests/` | |
| 22 | Class 2, literal caller: `load("params.target_a")` passes a literal to `importlib.import_module(name)` | `params/loader.py`, `params/target_a.py` | |
| 23 | Class 2, computed caller: the name comes from `os.environ.get` with a default in `tests_support/targets.py` | `params/target_b.py` | `param-computed-caller` on the mutations of `params/target_b.py` |
| 24 | Class 2, path parameter: `read_config(path)` calls `open(path)`. One test passes a literal path. The other builds the path from a variable | `params/reader.py`, `data/settings.json`, `data/extra.json` | `param-computed-caller` on `corrupt-params-extra` |
| 25 | Class 3, `exec` of a string built from parts. The string imports a module. The `__init__.py` mutation has no marker, because the test imports `hiddenpkg.runner` | `hiddenpkg/` | `exec-import` |
| 26 | Class 3, `sys.modules` alias. `aliaspkg/installer.py` installs `aliaspkg.alias`. Mutations of `real_impl.py` and `installer.py` have the marker | `aliaspkg/` | `sys-modules-alias` |
| 27 | Fixture imported from a helper module. Two forms: `from tests_support.fx import db` in a test file, and `from tests_support.fx_star import *` in a nested conftest | `tests_support/fx.py`, `tests_support/fx_star.py`, `tests/star_tests/` | |
| 28 | Base test class in a file that pytest does not collect. The test file inherits `test_roundtrip` | `tests/codec_base.py`, `jsoncodec/` | |
| 29 | Nested conftest with an effect on other directories. Form a, a collection hook in a conftest, is in the global corpus. Form b: `tests/side_a_tests/conftest.py` changes `sys.path` for `tests/side_b_tests/`. Form b has no marker: soll gives `tests/side_b_tests/test_side_b.py` an edge to each conftest of the session, and the `sys.path.insert` makes `sidefx/` an import root | `tests/side_a_tests/`, `tests/side_b_tests/`, `sidefx/` | |
| 30 | Doctest text file. Two forms: `--doctest-glob=*.rst` and `testpaths` with `docs` make pytest run `docs/usage.rst`, and `--doctest-glob=test*.txt` keeps the pytest default glob, so pytest runs `tests/test_notes.txt`. A change in `basic/` fails both | `docs/usage.rst`, `tests/test_notes.txt` | |
| 31 | Test package `__init__.py` that imports application code. A raise in `apiinit/core.py` fails each test file in `tests/api_tests/`, also the file that imports nothing | `tests/api_tests/`, `apiinit/` | |
| 32 | Parametrize data from a file at collection time. Two forms: a literal path from `__file__`, and a helper that returns the path (`data("rows.json")`) | `tests/data/cases.json`, `tests_support/paths.py`, `tests_support/rows.json` | |
| 33 | Package resource read: `importlib.resources.files` and `pkgutil.get_data` | `resread/` | |
| 34 | `pkgutil.iter_modules` scan and `import_module`. `add-scanpkg-plugin-syntax` adds a plugin file that no file names | `scanpkg/` | |
| 35 | PEP 562 module `__getattr__` that loads a submodule | `lazy/` | |
| 36 | Relative import above a namespace package (`from .. import shared`, no `__init__.py` in `nsrel/`) | `nsrel/` | |
| 37 | `pytest_plugins` in a test module. The plugin is global, so a later test file uses its fixture. Only `rename-plugins-a-list` has the marker: no edge goes from `tests/test_plugins_b.py` to `tests/test_plugins_a.py`. The mutations of `tests_support/extra.py` have no marker, because soll gives each test file of the session an edge to a `pytest_plugins` module | `tests_support/extra.py`, `tests/test_plugins_a.py`, `tests/test_plugins_b.py` | `test-order` on `rename-plugins-a-list` |
| 38 | Shared module state across test files. `test_state_a.py` sets `COUNTER`. `test_state_b.py` reads it | `sharedstate/`, `tests/test_state_a.py`, `tests/test_state_b.py` | `test-order` on the mutations of `test_state_a.py` |
| 39 | Edit of the pytest config. `filterwarnings = ["error"]` and `--strict-markers` change the result of test files that import no changed module. No marker: soll gives each test file an edge to the config files, and a config change selects all tests. `config-filterwarnings-error` also fails the two `tests/test_params_path_*.py` files, because `params/reader.py` does not close the file that it opens (a `ResourceWarning`) | `pyproject.toml`, `warnpkg/`, `tests/test_warns.py`, `tests/test_marks.py` | |
| 40 | Test runs a module with `subprocess` and `sys.executable -m`. The test has a module name, not a file path | `modrun/cli.py` | |
| 41 | Module loaded by file path with `importlib.util.spec_from_file_location` | `loadable/greeter.py` | |
| 42 | `import_module(".target", package="relimp.sub")` | `relimp/` | |
| 43 | `pytest.importorskip`. A missing dependency of the module turns the test into a skip | `skippkg/`, `tests/test_importorskip.py` | |
| 44 | Autouse fixture in a plugin from `pytest_plugins` of a test module. The fixture applies to each test file that pytest collects after `tests/test_plugins_a.py`. No marker: soll has the session plugin edge | `tests_support/extra.py` | |
| 45 | `try: from opt.fast import dumps` with `except ImportError:` and a fallback. A `RuntimeError` in `opt/fast.py` fails the test. `importerror-src-opt-fast` raises `ImportError` and is a control: the fallback hides the break | `opt/` | `expect: no-failure` on `importerror-src-opt-fast` |
| 46 | `__import__("dunderimp.target", fromlist=[...])` with a literal name | `dunderimp/` | |
| 47 | `import_module(".c", package=__package__)` | `pkgrel/` | |
| 48 | `importlib.import_module` with a computed name (`"concat.plugins." + name` over a list). One mutation for each member of the list | `concat/` | |
| 49 | A directory with a dash, imported by string: `import_module("my-tools.helper")` | `src/my-tools/` | |
| 50 | `mock.patch("patchpkg.client.Client.fetch")`: a patch target with a class part and no other import of the module | `patchpkg/client.py`, `tests/test_patch_class.py` | |
| 51 | `mock.patch("prefixpkg.Worker.run")` where the package defines class `Worker` and has a submodule `Worker.py`. The patch imports the submodule | `prefixpkg/`, `tests/test_patch_prefix.py` | |
| 52 | `--doctest-modules`: each `.py` file under the test roots is a doctest source, `conftest.py` included. A failing import of a conftest, a test package `__init__.py` or a helper module now also fails that module | `tests/helpers_doc.py`, `tests/doc_tests/conftest.py` | |
| 53 | Class 4, computed mock target: `mock.patch(os.environ.get(...) + ".fetch")` | `comppkg/`, `tests/test_patch_computed.py` | |
| 54 | Class 4, `runpy.run_path` with a computed path | `scripts/calc.py`, `tests/test_runpy_computed.py` | |
| 55 | Class 4, `spec_from_file_location` with a computed path | `loadable/shout.py`, `tests/test_spec_computed.py` | |
| 56 | Class 4, `exec` of a file with a computed path | `scripts/exec_body.py`, `tests/test_exec_file_computed.py` | |
| 57 | Class 4, `subprocess` with a computed script path | `scripts/report.py`, `tests/test_subprocess_computed.py` | |
| 58 | Class 4, unbounded computed import: production code imports a module name from the environment | `envimp/`, `tests/test_env_import.py` | |
| 59 | Class 4, unresolved read in a test file: the directory comes from the environment | `data/unresolved.json`, `tests/test_read_computed.py` | |
| 60 | `pytest11` entry point. pytest loads the plugin for each run. A raise is a startup failure. A changed fixture value fails its user | `localplug/` | |
| 61 | `*_test.py` file name, the second default of `python_files`. The `basic/` mutations fail it | `tests/sum_test.py` | |
| 62 | Edit of `python_files` and `norecursedirs`. A narrowed `python_files` drops `tests/sum_test.py`. `norecursedirs` drops `tests/side_b_tests/`. No marker, as for pattern 39 | `pyproject.toml` | |
| 65 | Deleted module. `delete-src-basic-math-ops` deletes `basic/math_ops.py`. Each importer fails. soll sets `runAll` with the reason `deletedFile` | `basic/math_ops.py` | |
| 67 | The same regular package `dup` in two roots. `src` comes first on `sys.path`, so `src/dup/mod.py` wins. A raise in `plugins_root/dup/mod.py` is a control. soll gives an edge to each candidate, so it selects the importer for both | `src/dup/`, `plugins_root/dup/`, `tests/test_dup_package.py` | `expect: no-failure` on `raise-plugins-root-dup-mod` |
| 68 | `mocker.patch("mockpkg.mod.fetch")` with pytest-mock pinned. The test has no other import of the module. A raise in `mockpkg/mod.py` fails the test | `mockpkg/`, `tests/test_mocker_patch.py` | |
| 69 | A `.pyi` stub next to a `.py` file. Python does not load the stub, so a syntax error in `core.pyi` is a control. A raise in `core.py` fails its importer | `stubbed/` | `expect: no-failure` on `syntax-src-stubbed-core-pyi` |
| 8a | A compiled module next to a `.py` file. The corpus has no such module: a compiled module is platform-specific, and the corpus has no binary. The `.pyi` stub of pattern 69 is the control | none | no mutation |
| 71 | A `python_files` mutation that adds the glob `check_*.py`. pytest then collects `tests/check_pending.py`, which fails. No marker, as for pattern 39 | `pyproject.toml`, `tests/check_pending.py` | |
| 73 | src layout that only the build config names: `[tool.setuptools.packages.find] where = ["src"]` in an editable subproject that is not on `pythonpath`. A raise in the package fails its importer | `buildsrc/`, `tests/test_build_src.py` | |
| 74 | Ancestor pass: `tests/anc_tests/anc_inner/` is a package, so pytest puts `tests/anc_tests/` on `sys.path`. The test imports the top-level module `anc_top` from that ancestor directory, which is not a root. With `--doctest-modules`, pytest also imports `anc_top.py` as a module, so a raise there fails that file too | `tests/anc_tests/` | |
| 75 | Module over 2 MiB: the test imports `oversized.big`. The repository keeps only the small head of `big.py`. The driver appends a string constant in each copy, so the module is larger than 2 MiB when pytest runs. A raise in it fails its importer, so soll must select the test despite `OversizedFile` | `oversized/`, `tests/test_oversized.py` | |
| 76 | `pytest11` entry point in `[tool.poetry.plugins.pytest11]` (`poetryplug/`, built with a pinned `poetry-core`) and in `setup.cfg` `[options.entry_points]` (`cfgplug/`). The driver installs both as editable. A raise in the plugin or in the `__init__.py` of its package (package chain) is a startup failure. A changed fixture value fails its user. soll reads both forms (design brief line 163), so there is no marker. `raise-localplug-init` is the same package chain for pattern 60 | `poetryplug/`, `cfgplug/`, `localplug/` | |
| 77 | Flags in `addopts`, as mutations of `pyproject.toml`. `-p no:localplug` disables the entry point, so its user fails. `--import-mode=importlib` fails `tests/anc_tests/anc_inner/test_anc_top.py` (the ancestor pass of pattern 74) and `tests/test_json_codec.py` (it imports a base class from `tests/`). Both need the `sys.path` entry that the prepend mode makes. A path argument replaces `testpaths`, so each other baseline file has no testcase and counts as failed. `--pyargs tests.pkg_tests` also replaces `testpaths`. A bare `--pyargs` changes nothing. `-o python_files=check_*.py` in `addopts` also changes nothing: pytest reads `-o` before it applies `addopts`, so the driver does not follow it. Both are controls | `pyproject.toml` | `expect: no-failure` on `addopts-override-python-files` and `addopts-pyargs` |

## Markers

The `gap` field marks a mutation where a static import graph has no path to the failing test file. The marker names the reason.

The class 4 patterns 53 to 59 have no marker. soll taints these test files, so it selects them.

| Marker | Meaning |
|--------|---------|
| `production-read` | Production code reads a repository file from a path that soll cannot resolve |
| `param-computed-caller` | The caller builds the argument of a class 2 call |
| `exec-import` | The import is in a string that `exec` runs |
| `sys-modules-alias` | A module is installed in `sys.modules` under another name |
| `test-order` | The result depends on the order of the test files. See the section on order dependence |

The driver rejects a `gap` value that is not in this table. The `expect` field has one value. `"expect": "no-failure"` marks a control: no test file may fail.

## How the driver counts

Failures:

- A failed or errored testcase counts as a failure of its file. A strict XPASS counts as a failure.
- A collection error counts as a failure of the affected test files. A broken nested `conftest.py` fails every test file in its directory.
- With `--doctest-modules`, each `conftest.py` and `__init__.py` under the test roots is a candidate. A directory collection error maps to each candidate in that directory, so a failing set can contain a `conftest.py`. pytest does not name that conftest in the report. The file comes from the directory mapping of the driver. A failing test package `__init__.py` is different: pytest reports it by name.
- A baseline test file that produces no testcase counts as failed.
- The driver maps a testcase to a test file through the junit `classname`. Only a collection error with an empty `classname` can map to a directory.
- The driver lists the candidate files under `tests` and `docs`: each match of `python_files` (default `test_*.py` and `*_test.py`), and each match of a `--doctest-glob` value. Without such a value, it uses the pytest default `test*.txt`. With `--doctest-modules`, each `.py` file is a candidate.
- A glob without a `/` matches the file name. A glob with a `/` matches the end of the path, as in pytest `fnmatch_ex`. There, `*` also matches a `/`.
- The driver lists the candidates of each run from the config of that run. So a mutation that adds a `python_files` glob maps the files that the new glob collects. The required files stay the baseline test files.
- The driver reads `python_files` and `addopts` of `repo/pyproject.toml` as TOML. `addopts` can be a string or a list.
- The baseline test files are the candidates that have a testcase in the baseline run. A module without a doctest has no testcase, so it is not a baseline test file. A failure that pytest reports for such a module still counts.

Startup failures:

- A broken root `conftest.py` or a broken `-p` plugin stops pytest before it writes a report. The driver gives the outcome `startup-failure` when the exit code is 1, 2, 3 or 4 and the log has a conftest, plugin or usage error. Every test file counts as failed.

Skips:

- A skipped testcase is not a failure. This covers `pytest.skip`, `pytest.importorskip` and xfail.
- The result lists a test file with a skip and no failure in `skipped_test_files`. The field is absent when no file only skips.
- A mutation with a skip and no failure has the outcome `no-failure`. The driver accepts it as a mutation that breaks something.
- The baseline must not skip a test file.
- `missing-dep-skippkg-ops` is the case for pattern 43. A `ModuleNotFoundError` in `skippkg/ops.py` makes `pytest.importorskip` skip `tests/test_importorskip.py`. The break is hidden: the run passes. A `RuntimeError`, a rename and a syntax error in the same module fail the test file.

Infra errors and run errors:

- A run without a report and without a startup error in the log has the outcome `infra-error`. Examples: a uv resolve failure, a killed process, a timeout.
- A timeout kills the pytest process tree. The default is 120 seconds. Use `--timeout <seconds>` to change it.
- An unmapped testcase is a run error.
- An exit code other than 0 or 1 with a report (2, 3 or 4) is a run error.
- The driver exits 1 on an infra error or a run error, in `--check` and in `--write`. It never writes such a result.
- Each run writes its log to a temp directory. The driver prints the path of that directory when it exits with a failure, and removes it on success.

The driver adds `--continue-on-collection-errors`. Without it, one collection error stops the run and hides the other files.

## Pins and environment

- pytest is pinned to 8.4.2 and Python to 3.12.3 (`uv run --python 3.12.3`). Both pins are in `expected.json`. A change of a pin fails `--check`.
- The driver also pins the pytest dependencies: pluggy 1.7.0, iniconfig 2.3.1 and packaging 26.4.
- The driver installs pytest-mock 3.15.1 for pattern 68. It depends only on pytest.
- `repo/localplug/pyproject.toml` pins the build backend to setuptools 84.2.1. uv builds the editable install with it. The first build needs network access to fetch it.
- The driver removes `PYTEST_*`, `PYTHON*`, `MYPY*`, `VIRTUAL_ENV`, `UV_*` and `GT_*` from the environment of pytest. The fixture reads `GT_*` variables, so a host value could change a result. A host `MYPYPATH` also changes the result of pytest-mypy. It sets `PYTHONPATH` to empty and `PYTHONDONTWRITEBYTECODE` to `1`.
- The driver runs `uv run --no-config`, so a user or project `uv.toml` cannot change the run.
- The driver copies only the files of `repo/` that git tracks and that the working tree has. A scratch file or a `.venv` does not go into a run. A deleted tracked file stays deleted. Run `git add` for a new fixture file before `--write`.
- Each git command of the driver and of the soll check runs without the host `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_COMMON_DIR`, `GIT_NAMESPACE` and `GIT_PREFIX`. The check cannot write to the index of the host.
- The same commands run without `HOME`, `XDG_CONFIG_HOME` and each `GIT_CONFIG_*` variable. They set `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`. A host `core.excludesFile`, `core.hooksPath` or `init.templateDir` cannot change the file list or a commit.
- The driver removes its temp directories on each exit path. It keeps the log directory only when it reports a failure.

## Regenerate and check

Install `uv` and `bun` first. Run from the repository root.

```bash
bun scripts/python-ground-truth.ts --write   # regenerate expected.json
bun scripts/python-ground-truth.ts --check   # exit 1 when the result differs
```

Options:

- `--jobs N`: parallel runs. The default is 2.
- `--timeout N`: seconds for each pytest run. The default is 120.
- `--only <id>[,<id>]`: a debug subset. Only with `--check`. An unknown id stops the run.

The driver fails when the baseline fails, when a control mutation fails a test, or when a non-control mutation fails and skips no test.

## Check the soll selection

`scripts/python-soll-check.ts` compares the soll selection with `expected.json` for each corpus. It needs a soll binary with the Python wiring.

```bash
bun scripts/python-soll-check.ts --soll target/release/soll
bun scripts/python-soll-check.ts --soll target/release/soll --only <id>[,<id>]
```

For each mutation, the script builds a git repository with the corpus as `HEAD~1` and the mutation as `HEAD`. In the main corpus, it grows `src/oversized/big.py` above 2 MiB with the function of the driver (pattern 75). It runs `soll affected pytest --base HEAD~1`.

Each corpus has one report:

- The counts of pass, miss, gap, control and error.
- One line for each miss.
- One `stale` line for each gap marker on a mutation that soll now selects in full.
- The median share of the test files that soll selects.

The script judges each mutation by the CI command of the plugin README (`crates/plugin/README.md`, section pytest). CI runs the full initial paths of the entry with the nearest root. Pytest deselects an item when its node id starts with a `--deselect` string. The script applies this rule to the file: `<file>::` must start with the string. The string `tests/sub` deselects `tests/sub/test_c.py` and `tests/subtle/test_e.py`. The string `tests/sub/` deselects only the first.

A miss is a failing file in one of these cases:

- A `--deselect` string of its entry deselects it.
- Soll prints no entry for it.
- Its entry has no test file and no `runAll`.

The share is the part of the baseline test files that this command runs. The script exits 1 on a miss without a gap marker or on an error, in any corpus.

## Order dependence

Pytest runs test files and directories in name order. The results below need this order. A run of the dependent file alone gives another result. The marker `test-order` is only on the results where a static import graph has no edge from the dependent file to the mutated file.

- Pattern 26: `tests/test_alias_b_only.py` imports `aliaspkg.alias` and does not import `aliaspkg.installer`. It passes only when `tests/test_alias_a_installs.py` ran first, because that file imports the installer and so writes the `sys.modules` entry. A run of the B file alone fails at collection. The gap marker on pattern 26 means: the B file fails, and a static import graph has no edge from the B file to `real_impl.py` or `installer.py`. The `__init__.py` mutation of `aliaspkg` has no marker, because the B file imports that package.
- Pattern 29, form b (no marker): `tests/side_b_tests/test_side_b.py` imports `side_mod`. The directory `sidefx` is on `sys.path` only after pytest loads `tests/side_a_tests/conftest.py`. The result needs this order, but soll has both edges: the conftest is a conftest of the session, and `sidefx/side_mod.py` is an import of the test file.
- Pattern 37, `rename-plugins-a-list`: `tests/test_plugins_b.py` uses a fixture that `tests/test_plugins_a.py` declares in `pytest_plugins`. The plugin is global after pytest collects the A file.
- Pattern 44 (no marker): the autouse fixture of `tests_support/extra.py` applies only to the test files that pytest collects after `tests/test_plugins_a.py`, and to `docs/usage.rst`. The files before it pass.
- Pattern 38: `tests/test_state_b.py` asserts the value that `tests/test_state_a.py` sets. An edit of the A file fails the B file.
