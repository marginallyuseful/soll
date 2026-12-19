# Python OSS ground truth

For each public repository, the JSON file lists which test files fail in a full
pytest run when one source file breaks. A later slice compares the soll test
selection with these results. Each failed test file must be in the selection.

| File | Repository |
|------|------------|
| `flask.json` | pallets/flask at the recorded `sha` |
| `httpx.json` | encode/httpx at the recorded `sha` |

## Fields

- `sha`, `python`, `pytest`: the exact tree and tools.
- `install`: the install commands. `<clean>` and `<venv>` stand for the local work paths.
- `packages`: the installed packages as `name==version`, without the project itself.
- `jobs`: the number of parallel pytest runs of the write run.
- `baseline_runs`: two clean runs with their counts and failing test files.
- `baseline_test_files`: the files that collect a test in a clean run. An inherited test or an imported test belongs to the collecting file.
- `baseline_failing_tests`: the pytest node ids that fail in both clean runs.
- `flaky_tests`: the pytest node ids that fail in one clean run only.
- `mutations`: one entry per mutation with `id`, `file`, `kind`, `outcome` and `failing_test_files`. An `error` outcome also has an `error` message.
- `skipped_mutations`: mutations not run because the time budget ended.

## Mutation kinds

- `raise-at-import`: every package file, every `conftest.py` and every other `.py` file under the test directories. Test modules (`test_*.py`, `*_test.py`) get no mutation.
- `break-function`: up to 3 module-level functions per package module.
- `corrupt-data`: non-Python test files whose name a test source mentions.

Not mutated: methods, nested functions, module-level functions after the third, and configuration files such as `pyproject.toml` or `tox.ini`.

A `conftest.py` that pytest does not load in the run, such as one under `examples/`, gets outcome `no-failure`.

## Outcomes

- `failed`: at least one test file has a new failing test.
- `no-failure`: no test fails that did not fail in the baseline.
- `startup-failure`: pytest wrote no report. All test files count as failed.
- `timeout`: pytest ran longer than 30 minutes. The process group was killed. All test files count as failed.
- `error`: the driver failed on this mutation. All test files count as failed.

## Baseline exclusion

A node id in `baseline_failing_tests` or `flaky_tests` is removed from every result.
A test file stays in a result when any other test in it fails.
A baseline failure can hide a real failure of the same test. The data cannot show that case.

## Environment

pytest runs with a minimal environment: `PATH`, a `HOME` in the work directory and fixed Python variables.
Proxy, color and plugin variables of the host do not reach the tests.
flask installs from its `uv.lock`. httpx installs its pinned test requirements. Its other dependencies are not pinned, so compare `packages` before a rerun.

## Regenerate

Requires git, uv and bun.

```bash
bun scripts/python-oss-ground-truth.ts --repo flask --write
bun scripts/python-oss-ground-truth.ts --repo httpx --write
```

The run clones the current default branch, so `sha` changes over time.
The httpx tests use a fixed server port, so httpx runs with 1 job and rejects `--jobs 2`.
To keep the `sha`, clone the repository to `<work dir>/clean` and check out that sha first, then pass `--work <work dir>`.

## Rerun

```bash
bun scripts/python-oss-ground-truth.ts --repo flask --rerun 5 --seed 1 --work <work dir of the write run>
```

The rerun checks out the stored `sha` in the work directory and stops with `sha mismatch` when that fails.
A mutation that differs from the stored result runs once more.
The result is `SAME`, `FLAKY` (the two runs disagree, or the second run matches) or `DIFF` (both runs agree and differ from the stored result).
Only `DIFF` gives exit code 1.
