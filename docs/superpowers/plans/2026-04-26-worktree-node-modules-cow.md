# Worktree node_modules CoW Clone — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate redundant `bun install` in git worktrees by CoW-cloning the parent's `node_modules`, with automatic fallback when the lockfile diverges.

**Architecture:** A single bash script (`.claude/scripts/setup-worktree-deps.sh`) triggered by a `PostToolUse` hook on `EnterWorktree`. The script finds the main worktree, clones its `node_modules` directories via APFS `cp -cR`, and only runs `bun install` when `bun.lock` differs between parent and worktree.

**Tech Stack:** Bash, APFS copy-on-write (`cp -cR`), bun workspaces, Claude Code hooks

---

## File Structure

| File | Action | Responsibility |
|------|--------|----------------|
| `.claude/scripts/setup-worktree-deps.sh` | Create | CoW clone logic, lockfile comparison, fallback |
| `.claude/hooks.json` | Modify | Add `PostToolUse` entry for `EnterWorktree` |

---

### Task 1: Create the setup-worktree-deps.sh script

**Files:**
- Create: `.claude/scripts/setup-worktree-deps.sh`

- [ ] **Step 1: Create the script with all logic**

Create `.claude/scripts/setup-worktree-deps.sh`:

```bash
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
  bun install
  exit 0
fi

# ── Guard: already has node_modules (re-entering existing worktree) ──
if [[ -d "node_modules" ]]; then
  exit 0
fi

# ── Guard: parent has no node_modules ────────────────────────────────
if [[ ! -d "$main_worktree/node_modules" ]]; then
  echo "setup-worktree-deps: parent has no node_modules, running bun install" >&2
  bun install
  exit 0
fi

# ── CoW clone node_modules from parent ───────────────────────────────
clone_ok=true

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
      ws_dir="${parent_ws#$main_worktree/}"
      parent_nm="$parent_ws/node_modules"
      if [[ -d "$parent_nm" && -d "$ws_dir" && ! -d "$ws_dir/node_modules" ]]; then
        if ! cp -cR "$parent_nm" "$ws_dir/node_modules" 2>/dev/null; then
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
  bun install
  exit 0
fi

# ── Reconcile if lockfile diverges ───────────────────────────────────
if ! diff -q "$main_worktree/bun.lock" bun.lock >/dev/null 2>&1; then
  echo "setup-worktree-deps: bun.lock differs from parent, reconciling with bun install" >&2
  bun install
fi

exit 0
```

- [ ] **Step 2: Make the script executable**

Run: `chmod +x .claude/scripts/setup-worktree-deps.sh`

- [ ] **Step 3: Verify the script parses correctly**

Run: `bash -n .claude/scripts/setup-worktree-deps.sh`
Expected: No output (no syntax errors).

- [ ] **Step 4: Commit**

```bash
git add .claude/scripts/setup-worktree-deps.sh
git commit -m "feat: add setup-worktree-deps.sh for CoW node_modules cloning"
```

---

### Task 2: Wire the hook into hooks.json

**Files:**
- Modify: `.claude/hooks.json`

- [ ] **Step 1: Add the PostToolUse entry for EnterWorktree**

In `.claude/hooks.json`, add a new entry to the `PostToolUse` array:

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

The full `PostToolUse` array after the change:

```json
"PostToolUse": [
  {
    "matcher": "Write|Edit|MultiEdit",
    "hooks": [
      {
        "type": "command",
        "command": "bun .claude/scripts/format-on-write.ts",
        "timeout": 30
      }
    ]
  },
  {
    "matcher": "Bash",
    "hooks": [
      {
        "type": "command",
        "command": "bash .claude/scripts/check-lockfile.sh",
        "timeout": 30
      }
    ]
  },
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
]
```

- [ ] **Step 2: Validate JSON syntax**

Run: `bun -e "JSON.parse(require('fs').readFileSync('.claude/hooks.json','utf8')); console.log('valid JSON')"`
Expected: `valid JSON`

- [ ] **Step 3: Commit**

```bash
git add .claude/hooks.json
git commit -m "feat: wire setup-worktree-deps hook to EnterWorktree"
```

---

### Task 3: Manual integration test

This task verifies the end-to-end flow by simulating what the hook does.

- [ ] **Step 1: Test the script in the current worktree context**

The current session is already in a worktree. To test the script's clone logic without `EnterWorktree`, simulate the scenario:

```bash
# Create a temp directory to simulate a fresh worktree
test_dir=$(mktemp -d)
cd "$test_dir"
git clone --shared "$(git -C /Users/mario.nebl/Development/personal/soll rev-parse --git-common-dir)/.." "$test_dir/test-wt" 2>/dev/null || true

# Instead, test individual pieces:
# 1. Verify main worktree detection works
main=$(git worktree list --porcelain | head -1 | sed 's/^worktree //')
echo "Main worktree: $main"
# Expected: /Users/mario.nebl/Development/personal/soll

# 2. Verify CoW clone works on this filesystem
mkdir -p /tmp/cow-test-src/sub
echo "test" > /tmp/cow-test-src/sub/file.txt
cp -cR /tmp/cow-test-src /tmp/cow-test-dst
diff /tmp/cow-test-src/sub/file.txt /tmp/cow-test-dst/sub/file.txt
echo "CoW clone works: $?"
# Expected: CoW clone works: 0

# 3. Clean up
rm -rf /tmp/cow-test-src /tmp/cow-test-dst "$test_dir"
```

- [ ] **Step 2: Verify the hook fires on next worktree creation**

The hook will be tested naturally the next time `EnterWorktree` is used. Verify by checking for the script's stderr output (e.g., "setup-worktree-deps: ..." messages) or by confirming `node_modules` exists in the new worktree without a preceding `bun install`.

- [ ] **Step 3: Commit all changes (if any test-driven fixes were needed)**

```bash
git add -A
git commit -m "fix: address issues found during integration testing"
```
