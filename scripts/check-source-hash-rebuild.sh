#!/usr/bin/env bash
set -u

root="$(git rev-parse --show-toplevel)"
work="${SOLL_HASH_CHECK_DIR:-$(mktemp -d)}"
tree="$work/tree"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
mkdir -p "$tree"
(cd "$root" && git ls-files -z --cached --others --exclude-standard | xargs -0 -I{} cp --parents {} "$tree")
removed="$(cd "$root" && git ls-files 'crates/*/tests/*.rs' | head -1)"
cd "$tree" || exit 2

build_and_read() {
  local label="$1" start end
  start=$(date +%s.%N)
  cargo build -q -p soll-cli --bin soll || { echo "build failed at $label" >&2; exit 2; }
  end=$(date +%s.%N)
  local hash
  local output
  output="$(find "$CARGO_TARGET_DIR/debug/build" -path '*soll-cli*' \( -name output -o -path '*/run/stdout' \) -print0 | xargs -0 grep -l SOLL_SOURCE_HASH | xargs ls -t | head -1)"
  hash="$(sed -n 's/^cargo:rustc-env=SOLL_SOURCE_HASH=//p' "$output")"
  if ! grep -aqF "$hash" "$CARGO_TARGET_DIR/debug/soll"; then
    echo "binary does not contain the hash $hash at $label" >&2
    exit 2
  fi
  printf '%s hash=%s build_seconds=%.1f\n' "$label" "$hash" "$(awk -v a="$start" -v b="$end" 'BEGIN { print b - a }')" >&2
  echo "$hash"
}

failures=0
expect_different() {
  if [ "$2" = "$3" ]; then
    echo "FAIL: $1: hash unchanged ($2)"
    failures=$((failures + 1))
  else
    echo "ok: $1: $2 -> $3"
  fi
}
expect_same() {
  if [ "$2" != "$3" ]; then
    echo "FAIL: $1: $2 != $3"
    failures=$((failures + 1))
  else
    echo "ok: $1: $2"
  fi
}

added=crates/core/tests/source_hash_probe_added.rs

h0="$(build_and_read base)"
build_and_read noop >/dev/null

echo >> crates/cli/src/lib.rs
h1="$(build_and_read modified_existing_file)"
if [ "$h0" = "$h1" ]; then
  echo "control failed: a changed source file did not change the hash"
  exit 2
fi

echo '#[test]
fn source_hash_probe() {}' > "$added"
h2="$(build_and_read added_file)"
expect_different "adding $added" "$h1" "$h2"

rm "$added"
h3="$(build_and_read removed_added_file)"
expect_different "removing $added" "$h2" "$h3"
expect_same "tree equal to the modified tree" "$h1" "$h3"

rm "$removed"
h4="$(build_and_read removed_existing_file)"
expect_different "removing $removed" "$h3" "$h4"

echo 'probe' > crates/core/tests/source_hash_probe.txt
build_and_read added_non_rust_file >/dev/null
rm crates/core/tests/source_hash_probe.txt

echo "failures: $failures"
exit "$failures"
