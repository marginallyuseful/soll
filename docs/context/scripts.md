# Scripts

Helper scripts in `scripts/` for code navigation and development tasks. All agents (including subagents) must use these instead of raw shell commands like `find`, `grep`, `ls`, `head`, `tail`.

## Navigation scripts

All navigation scripts cap output by default (limit 50) and print a summary footer to stderr.

| Script | Usage | Options |
|--------|-------|---------|
| `glob.ts` | `bun scripts/glob.ts "**/*.rs" [root]` | `--limit N` |
| `grep.ts` | `bun scripts/grep.ts "pattern" "**/*.ts" [root]` | `-i` (case-insensitive), `-l` (files only), `-c` (counts), `-C N` (context lines), `--limit N` |
| `ls.ts` | `bun scripts/ls.ts [path]` | `-r` (recursive), `-f` (files only), `-d` (dirs only), `--depth N`, `--limit N` |
| `head.ts` | `bun scripts/head.ts <file> [n]` | Line numbers shown, footer with file size |
| `tail.ts` | `bun scripts/tail.ts <file> [n]` | `--offset N` (start line), `--limit N` |

## Benchmark scripts

| Script | Usage | Purpose |
|--------|-------|---------|
| `bench-core-vs-full.ts` | `deno run --allow-all scripts/bench-core-vs-full.ts [repo...]` | Compare core-only vs full pipeline wall-clock time |
| `bench-git-cache.sh` | `./scripts/bench-git-cache.sh <repo-path> [binary-path]` | Benchmark git-aware cache across scenarios |
| `bench-warm-commit.ts` | `bun scripts/bench-warm-commit.ts --binary <label>=<path> [--binary ...]` | Generate a synthetic monorepo and measure the first run after a one-file commit, for one or more soll binaries |

## Conventions

- All scripts are reusable and parameterized (not hard-coded to one task)
- Only use allowlisted commands: `bun`, `bunx`, `cargo`, `gh`, `git`
- When a multi-step operation would produce less output as a single script, create a new composite script in `scripts/`
- `--limit 0` = unlimited output
- Summary footer always goes to stderr so it's visible even when stdout is piped
