# soll-cli-inspect

Inspect pipeline for the `soll inspect` sub-command.

## Why this crate exists

Encapsulates the full inspect feature: transitive BFS traversal in both
directions, annotation surfacing, display/structural filtering, and SVG
graph rendering. Extracted from `soll-cli` so the inspect logic is
independently testable and doesn't bloat the main CLI crate.

## Architecture

Sits between `soll-graph` (which owns the `ImportGraph` data structure) and
`soll-cli` (which owns the CLI argument parsing and output envelope). This
crate takes a `GraphBuildResult` and `InspectOptions`, and returns an
`InspectData` payload or SVG string.

## Usage

Called from `soll-cli`'s `run_inspect()` function. Not intended for direct
use outside the CLI.

## Development

```bash
cargo nextest run -p soll-cli-inspect
```
