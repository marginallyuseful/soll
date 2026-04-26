# Worktree node_modules CoW Clone Optimization

## Problem

Every git worktree created via `EnterWorktree` needs its own `node_modules`. Currently each worktree runs a full `bun install`, which:

- Takes significant time (dependency resolution + linking for 1,274 packages)
- Consumes ~900 MB of disk per worktree
- With 28 active worktrees, duplicated `node_modules` accounts for ~4.5 GB of wasted disk

## Solution

Use APFS copy-on-write clones (`cp -cR`) to share the parent worktree's `node_modules` with new worktrees. When dependencies are identical (the common case), this is near-instant and uses zero additional disk. When dependencies diverge, a fast `bun install` reconciles the delta on top of the cloned base.

## Approach: CoW Clone + Conditional Reconcile

### Trigger

A `PostToolUse` hook on `EnterWorktree` in `.claude/hooks.json`:

```json
{
  "matcher": "EnterWorktree",
  "hooks": [
    {
      "type": "command",
      "command": "bash .claude/scripts/setup-worktree-deps.sh",
      "timeout": 120
    }
  ]
}
```

After Claude Code switches CWD into the new worktree, the hook runs automatically.

### Script: `.claude/scripts/setup-worktree-deps.sh`

**Flow:**

1. **Find the main worktree** via `git worktree list --porcelain` (first entry is always the main worktree).
2. **Guard: already has `node_modules/`** — skip if re-entering an existing worktree.
3. **Guard: parent has no `node_modules/`** — fall back to full `bun install`.
4. **CoW clone all `node_modules/` directories** — root `node_modules/` plus every workspace package and site that has a `node_modules/` in the parent. Uses `cp -cR` (APFS clone, recursive). Bun's internal symlinks are relative (e.g., `oxfmt -> .bun/oxfmt@0.45.0/node_modules/oxfmt`), so they resolve correctly within the worktree without fixup.
5. **Compare `bun.lock`** — `diff -q` between parent and worktree.
6. **If identical** — done. Zero disk overhead, near-instant.
7. **If different** — run `bun install` to reconcile. Fast because most packages are already present from the clone.
8. **If clone fails** (not APFS, disk full, etc.) — log warning, fall back to full `bun install`.

**Workspace `node_modules/` discovery:** The script reads the `workspaces` field from the parent's `package.json`, expands globs, and checks which resolved directories have a `node_modules/` to clone.

### Why CoW Clones Work Here

- **APFS `cp -cR`** clones the entire directory tree as a single filesystem operation. The clone is instant and shares all disk blocks with the source until either side writes, at which point only the changed blocks are duplicated.
- **Bun's symlink structure** uses relative paths throughout `node_modules/`. Since worktrees mirror the parent's directory layout, all symlinks resolve correctly after cloning.
- **Workspace package `node_modules/`** directories (8 packages + 1 site in this repo) are also cloned, preserving the full dependency tree.

## Edge Cases

| Scenario | Behavior |
|----------|----------|
| Parent has no `node_modules/` | Full `bun install` |
| Re-entering existing worktree (has `node_modules/`) | Skip entirely |
| `cp -cR` fails (not APFS, disk full) | Log warning, fall back to `bun install` |
| Workspace package dir missing in worktree | Skip that package's `node_modules/` |
| `bun.lock` missing in worktree | Treat as diverged, run `bun install` |
| Parent's `node_modules/` is stale | Worktree inherits that state (not in scope) |

## Deliverables

1. `.claude/scripts/setup-worktree-deps.sh` — CoW clone + conditional reconcile script
2. New `PostToolUse` entry in `.claude/hooks.json` matching `EnterWorktree`

## Expected Impact

- **Same lockfile (common case):** ~0s setup, 0 bytes additional disk
- **Diverged lockfile:** Fast `bun install` on pre-populated `node_modules` instead of from scratch
- **Disk savings:** ~4.5 GB across current worktrees (assuming most share the same lockfile)
