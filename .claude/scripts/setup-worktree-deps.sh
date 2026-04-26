#!/usr/bin/env bash
# PostToolUse hook (EnterWorktree): bootstraps node_modules in a new worktree
# by CoW-cloning from the main worktree, falling back to bun install when
# the lockfile diverges or the clone fails.
# Exits 0 always (advisory — never blocks worktree entry).

set -euo pipefail

# ── Locate main worktree ─────────────────────────────────────────────
main_worktree=$(git worktree list --porcelain | head -1 | sed 's/^worktree //')

if [[ -z "$main_worktree" ]]; then
  echo "setup-worktree-deps: could not determine main worktree, running bun install" >&2
  bun install || true
  exit 0
fi

# ── Guard: already has node_modules (re-entering existing worktree) ──
if [[ -d "node_modules" ]]; then
  exit 0
fi

# ── Guard: parent has no node_modules ────────────────────────────────
if [[ ! -d "$main_worktree/node_modules" ]]; then
  echo "setup-worktree-deps: parent has no node_modules, running bun install" >&2
  bun install || true
  exit 0
fi

# ── CoW clone node_modules from parent ───────────────────────────────
clone_ok=true
cloned_ws_nms=()

# Clone root node_modules
if ! cp -cR "$main_worktree/node_modules" node_modules 2>/dev/null; then
  clone_ok=false
fi

# Clone workspace package and site node_modules.
# Read workspace globs from package.json via bun, then let bash expand them
# against the parent directory to find matching workspace directories.
if $clone_ok; then
  workspaces=$(bun -e "console.log((require('$main_worktree/package.json').workspaces||[]).join(' '))" 2>/dev/null || true)
  for pattern in $workspaces; do
    # Bash glob expansion against the parent directory
    for parent_ws in $main_worktree/$pattern; do
      ws_dir="${parent_ws#"$main_worktree"/}"
      parent_nm="$parent_ws/node_modules"
      if [[ -d "$parent_nm" && -d "$ws_dir" && ! -d "$ws_dir/node_modules" ]]; then
        if cp -cR "$parent_nm" "$ws_dir/node_modules" 2>/dev/null; then
          cloned_ws_nms+=("$ws_dir/node_modules")
        else
          clone_ok=false
          break 2
        fi
      fi
    done
  done
fi

# ── Fallback: clone failed ───────────────────────────────────────────
if ! $clone_ok; then
  echo "setup-worktree-deps: CoW clone failed, running bun install" >&2
  rm -rf node_modules
  for ws_nm in "${cloned_ws_nms[@]}"; do
    rm -rf "$ws_nm"
  done
  bun install || true
  exit 0
fi

# ── Reconcile if lockfile diverges ───────────────────────────────────
if ! diff -q "$main_worktree/bun.lock" bun.lock >/dev/null 2>&1; then
  echo "setup-worktree-deps: bun.lock differs from parent, reconciling with bun install" >&2
  bun install || true
fi

exit 0
