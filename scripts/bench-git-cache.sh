#!/bin/bash
# Benchmark the git-aware cache across multiple scenarios.
# Usage: ./scripts/bench-git-cache.sh <repo-path> [binary-path]

set -euo pipefail

REPO="${1:?Usage: bench-git-cache.sh <repo-path> [binary-path]}"
BINARY="${2:-$(dirname "$0")/../target/release/filescope}"

if [ ! -x "$BINARY" ]; then
  echo "Binary not found: $BINARY"
  exit 1
fi

if [ ! -d "$REPO/.git" ]; then
  echo "Not a git repo: $REPO"
  exit 1
fi

cd "$REPO"

# Count files
FILE_COUNT=$(find . -name '*.ts' -o -name '*.tsx' | wc -l | tr -d ' ')
echo "=== Git-Aware Cache Benchmark ==="
echo "Repo: $REPO"
echo "TS/TSX files: $FILE_COUNT"
echo "Binary: $BINARY"
echo ""

# Helper to extract timing from JSON output
extract_timing() {
  local json="$1"
  local total=$(echo "$json" | python3 -c "import sys,json; d=json.load(sys.stdin); print(d.get('timing',{}).get('totalMs', 'N/A'))" 2>/dev/null || echo "N/A")
  local facts=$(echo "$json" | python3 -c "import sys,json; d=json.load(sys.stdin); t=d.get('timing',{}); print(t.get('build',{}).get('facts_ms', t.get('factsMs', 'N/A')))" 2>/dev/null || echo "N/A")
  local t1=$(echo "$json" | python3 -c "import sys,json; d=json.load(sys.stdin); print(d.get('timing',{}).get('cacheTier1Hits', 'N/A'))" 2>/dev/null || echo "N/A")
  local t2=$(echo "$json" | python3 -c "import sys,json; d=json.load(sys.stdin); print(d.get('timing',{}).get('cacheTier2Hits', 'N/A'))" 2>/dev/null || echo "N/A")
  local misses=$(echo "$json" | python3 -c "import sys,json; d=json.load(sys.stdin); print(d.get('timing',{}).get('cacheMisses', 'N/A'))" 2>/dev/null || echo "N/A")
  echo "  total=${total}ms facts=${facts}ms tier1=${t1} tier2=${t2} misses=${misses}"
}

# Clean any existing git-aware cache
COMMON_DIR=$(git rev-parse --git-common-dir)
rm -rf "$COMMON_DIR/filescope"

echo "--- Scenario 1: Cold start (no cache) ---"
OUTPUT=$("$BINARY" affected --base HEAD~1 2>/dev/null || echo '{}')
extract_timing "$OUTPUT"
echo ""

echo "--- Scenario 2: Warm cache (exact manifest hit) ---"
OUTPUT=$("$BINARY" affected --base HEAD~1 2>/dev/null || echo '{}')
extract_timing "$OUTPUT"
echo ""

echo "--- Scenario 3: Ancestor manifest (HEAD~5 → HEAD) ---"
# Save the current manifest, make 4 empty commits, run
CURRENT_BRANCH=$(git branch --show-current)
git stash --include-untracked 2>/dev/null || true
for i in 1 2 3 4; do
  git commit --allow-empty -m "bench-empty-$i" 2>/dev/null
done
OUTPUT=$("$BINARY" affected --base HEAD~1 2>/dev/null || echo '{}')
extract_timing "$OUTPUT"
# Clean up the empty commits
git reset --hard HEAD~4 2>/dev/null
git stash pop 2>/dev/null || true
echo ""

echo "--- Scenario 4: No-cache baseline ---"
OUTPUT=$("$BINARY" affected --base HEAD~1 --no-cache 2>/dev/null || echo '{}')
extract_timing "$OUTPUT"
echo ""

echo "--- Scenario 5: Dirty tree (modified file, no manifest write) ---"
# Create a temp modification
FIRST_FILE=$(git ls-files '*.ts' | head -1)
if [ -n "$FIRST_FILE" ]; then
  echo "// bench-temp" >> "$FIRST_FILE"
  OUTPUT=$("$BINARY" affected --base HEAD~1 2>/dev/null || echo '{}')
  extract_timing "$OUTPUT"
  git checkout -- "$FIRST_FILE" 2>/dev/null
else
  echo "  (no .ts files found for dirty test)"
fi
echo ""

# Report cache directory size
CACHE_SIZE=$(du -sh "$COMMON_DIR/filescope" 2>/dev/null | cut -f1 || echo "N/A")
MANIFEST_COUNT=$(ls "$COMMON_DIR/filescope/manifests/" 2>/dev/null | wc -l | tr -d ' ' || echo "0")
echo "--- Cache Stats ---"
echo "  Cache dir size: $CACHE_SIZE"
echo "  Manifest count: $MANIFEST_COUNT"
echo "  Blobs.redb: $(du -sh "$COMMON_DIR/filescope/blobs.redb" 2>/dev/null | cut -f1 || echo "N/A")"
echo ""
echo "=== Done ==="
