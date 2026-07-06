#!/usr/bin/env bash
# Red-CI shard entrypoint (runs inside the soll-redci container).
#
# Clones the seed repo (mounted read-only at /trpc-src) into a writable working
# tree, pulls the mined red-CI commits (refs/red/*, which a plain clone omits),
# then runs the red-CI driver for this shard. Results land in /out (bind mount).
#
# args: <shardIndex> <shardTotal>
# env:  REPO (default trpc), CANDIDATES (default the baked-in candidate file)
set -euo pipefail

SHARD="${1:?shard index required}"
TOTAL="${2:?shard total required}"
REPO="${REPO:-trpc}"
CAND="${CANDIDATES:-/soll-repo/docs/validation/red-ci/${REPO}-candidates.json}"
QUAR="/soll-repo/docs/validation/quarantine/${REPO}.json"

git config --global --add safe.directory /trpc-src
git config --global --add safe.directory /work
# --shared: use the seed's object store via alternates (no cross-device hardlink,
# no 100s-of-MB copy). The seed is a bind-mounted read-only bare mirror, so every
# commit — including mined unmerged-PR heads under refs/red/* — is reachable.
git clone --quiet --shared /trpc-src /work
# Bring the mined refs in too (objects already reachable via the alternate).
git -C /work fetch --no-tags --quiet origin 'refs/red/*:refs/red/*' || true

cd /soll-repo
exec bun scripts/shadow/red-ci.ts \
  "$REPO" /work "$CAND" "$SHARD" "$TOTAL" \
  "/out/red-out-${SHARD}.json" "$QUAR" origin/main
