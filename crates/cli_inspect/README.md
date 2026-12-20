# soll-cli-inspect

Inspect pipeline for the `soll inspect` sub-command.

## Why this crate exists

Encapsulates the full inspect feature: transitive BFS traversal in both
directions (optionally limited by depth), annotation surfacing,
display/structural filtering, SVG graph rendering, and the compact paths
output. Extracted from `soll-cli` so the inspect logic is
independently testable and doesn't bloat the main CLI crate.

## Architecture

Sits between `soll-graph` (which owns the `ImportGraph` data structure) and
`soll-cli` (which owns the CLI argument parsing and output envelope). This
crate takes a `GraphBuildResult` and `InspectOptions`, and returns an
`InspectData` payload or SVG string.

## Usage

Called from `soll-cli`'s `run_inspect()` function. Not intended for direct
use outside the CLI.

## Options

- `max_depth` in `InspectOptions` limits the traversal to N edges in each
  direction (`soll inspect --depth N`). `None` follows the full closure.
- `OutputFormat::Paths` selects the one-line-per-file output
  (`soll inspect --format paths`). `paths::inspect_paths` returns the
  `PathLists` of imports and importers, sorted by path.
- `PathLists::cap` keeps at most N imports and N importers
  (`soll inspect --format paths --max N`) and counts the paths that it cuts.

## Development

```bash
cargo nextest run -p soll-cli-inspect
```
