#!/usr/bin/env bash
# PostToolUse hook: warns when bun.lock is out of sync with package.json files.
# Uses bun install --frozen-lockfile (dry-run equivalent) to detect staleness.
# Exits 0 always (advisory only — never blocks).

if ! bun install --frozen-lockfile > /dev/null 2>&1; then
  echo "WARNING: bun.lock is out of sync. Run \`bun install\` to update it." >&2
fi

exit 0
