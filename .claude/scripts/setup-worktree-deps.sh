#!/usr/bin/env bash
# PostToolUse hook (EnterWorktree): bootstraps node_modules in a new worktree
# by symlinking from the main worktree when the lockfile matches, falling back
# to bun install when the lockfile diverges or the symlink fails.
# Exits 0 always (advisory — never blocks worktree entry).

set -euo pipefail

# ── Locate main worktree ─────────────────────────────────────────────
main_worktree=$(git worktree list --porcelain | head -1 | sed 's/^worktree //')

if [[ -z "$main_worktree" ]]; then
  echo "setup-worktree-deps: could not determine main worktree, running bun install" >&2
  bun install || true
  exit 0
fi

# ── Guard: already has node_modules (real dir or symlink) ────────────
if [[ -e "node_modules" || -L "node_modules" ]]; then
  exit 0
fi

# ── Guard: parent has no node_modules ────────────────────────────────
if [[ ! -d "$main_worktree/node_modules" ]]; then
  echo "setup-worktree-deps: parent has no node_modules, running bun install" >&2
  bun install || true
  exit 0
fi

# ── Lockfile check ───────────────────────────────────────────────────
# If lockfiles match: symlink (instant, zero disk).
# If they differ: full bun install (1-2s, real disk).
if diff -q "$main_worktree/bun.lock" bun.lock >/dev/null 2>&1; then
  # Symlink root node_modules
  if ! ln -s "$main_worktree/node_modules" node_modules 2>/dev/null; then
    echo "setup-worktree-deps: symlink failed, running bun install" >&2
    bun install || true
    exit 0
  fi

  # Symlink workspace package/site node_modules
  workspaces=$(bun -e "console.log((require('$main_worktree/package.json').workspaces||[]).join(' '))" 2>/dev/null || true)
  for pattern in $workspaces; do
    for parent_ws in $main_worktree/$pattern; do
      ws_dir="${parent_ws#"$main_worktree"/}"
      parent_nm="$parent_ws/node_modules"
      if [[ -d "$parent_nm" && -d "$ws_dir" && ! -e "$ws_dir/node_modules" ]]; then
        ln -s "$parent_nm" "$ws_dir/node_modules" 2>/dev/null || true
      fi
    done
  done
else
  echo "setup-worktree-deps: bun.lock differs from parent, running bun install" >&2
  bun install || true
fi

exit 0
