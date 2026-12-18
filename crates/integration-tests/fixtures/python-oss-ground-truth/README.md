# Python OSS ground truth

For each public repository, the JSON file lists which test files fail in a full
pytest run when one source file breaks. A later slice compares the soll test
selection with these results. Each failed test file must be in the selection.

| File | Repository |
|------|------------|
| `flask.json` | pallets/flask, default branch at the recorded `sha` |
| `httpx.json` | encode/httpx, default branch at the recorded `sha` |

## Fields

- `sha`, `python`, `pytest`: the exact tree and tools.
- `baseline_runs`, `baseline_test_files`: two clean runs and the test files seen.
- `baseline_failures`: test files that fail in both clean runs. They are removed from every result.
- `flaky_files`: test files that differ between the two clean runs. They are removed from every result.
- `mutations`: one entry per mutation with `id`, `file`, `kind`, `outcome` and `failing_test_files`.
- `skipped_mutations`: mutations not run because the time budget ended.

Mutation kinds: `raise-at-import` (package files and every `conftest.py`),
`break-function` (up to 3 module-level functions per package module),
`corrupt-data` (non-Python test files whose name a test source mentions).
Outcome `startup-failure` means pytest wrote no report. All test files then count as failed.

## Regenerate

Requires git, uv and bun.

```bash
bun scripts/python-oss-ground-truth.ts --repo flask --write --jobs 1
bun scripts/python-oss-ground-truth.ts --repo httpx --write --jobs 1
```

The run clones the current default branch, so `sha` changes over time.
The httpx tests use a fixed server port, so run them with `--jobs 1`.
Check a stored result with `--rerun 5 --seed 1 --work <work dir of the write run>`.
