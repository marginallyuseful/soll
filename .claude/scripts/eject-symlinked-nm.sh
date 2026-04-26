#!/usr/bin/env bash
# preinstall lifecycle script: ensures bun install never writes through a
# symlinked node_modules (created by setup-worktree-deps.sh for worktrees).
# Only ejects when dependencies have actually diverged from the parent.
# Fast no-op (~0ms) when node_modules is a real directory or deps match parent.

# Not a symlink → nothing to do
[[ -L "node_modules" ]] || exit 0

# Find the parent worktree whose node_modules we're symlinked to
main_worktree=$(git worktree list --porcelain 2>/dev/null | head -1 | sed 's/^worktree //')
[[ -n "$main_worktree" ]] || { rm -f node_modules; mkdir -p node_modules; exit 0; }

# Check if dependencies have diverged from the parent.
# Compare bun.lock (catches already-resolved divergence) and the dependency
# sections of root package.json (catches newly-added deps before lockfile update).
lockfile_match=true
diff -q "$main_worktree/bun.lock" bun.lock >/dev/null 2>&1 || lockfile_match=false

deps_match=$(bun -e "
  const a = require('$main_worktree/package.json');
  const b = require('./package.json');
  const keys = ['dependencies','devDependencies','optionalDependencies','peerDependencies'];
  const same = keys.every(k => JSON.stringify(a[k]||{}) === JSON.stringify(b[k]||{}));
  console.log(same ? 'yes' : 'no');
" 2>/dev/null || echo "no")

if $lockfile_match && [[ "$deps_match" == "yes" ]]; then
  exit 0
fi

echo "eject-symlinked-nm: deps diverged from parent, ejecting symlinked node_modules" >&2

# Replace root symlink with empty directory so bun does a real install
rm -f node_modules
mkdir -p node_modules

# Remove workspace node_modules symlinks
workspaces=$(bun -e "console.log((require('$main_worktree/package.json').workspaces||[]).join(' '))" 2>/dev/null || true)
for pattern in $workspaces; do
  for parent_ws in $main_worktree/$pattern; do
    ws_dir="${parent_ws#"$main_worktree"/}"
    if [[ -L "$ws_dir/node_modules" ]]; then
      rm -f "$ws_dir/node_modules"
    fi
  done
done
