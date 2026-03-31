#!/usr/bin/env bash
# Build the filescope-napi Rust crate and copy the resulting binary to
# packages/jest/native/ so it can be loaded by packages/jest/src/native.ts.
#
# Usage (from workspace root):
#   bash scripts/build-native.sh           # debug build (default)
#   bash scripts/build-native.sh --release # release build
#
# After running this, the native module is loadable via:
#   require('./native')  (from packages/jest/src/)

set -euo pipefail

cd "$(dirname "$0")/.."

PROFILE="debug"
CARGO_FLAGS=""
if [[ "${1:-}" == "--release" ]]; then
  PROFILE="release"
  CARGO_FLAGS="--release"
fi

echo "==> Building filescope-napi ($PROFILE)..."
cargo build $CARGO_FLAGS -p filescope-napi

PLATFORM="$(uname -s | tr '[:upper:]' '[:lower:]')"
ARCH="$(uname -m)"

# Normalize arch names to match the naming in src/native.ts
case "$ARCH" in
  x86_64) ARCH_NORM="x64" ;;
  aarch64|arm64) ARCH_NORM="arm64" ;;
  *) ARCH_NORM="$ARCH" ;;
esac

case "$PLATFORM" in
  darwin)
    SRC="target/$PROFILE/libfilescope_napi.dylib"
    DEST_FILENAME="filescope.darwin-${ARCH_NORM}.node"
    ;;
  linux)
    SRC="target/$PROFILE/libfilescope_napi.so"
    DEST_FILENAME="filescope.linux-${ARCH_NORM}.node"
    ;;
  mingw*|msys*|cygwin*|windows*)
    SRC="target/$PROFILE/filescope_napi.dll"
    DEST_FILENAME="filescope.win32-${ARCH_NORM}.node"
    ;;
  *)
    echo "Unsupported platform: $PLATFORM" >&2
    exit 1
    ;;
esac

if [[ ! -f "$SRC" ]]; then
  echo "ERROR: expected build output at $SRC — did cargo build succeed?" >&2
  exit 1
fi

# Primary destination: packages/jest/native/ (loaded by src/native.ts)
JEST_NATIVE_DIR="packages/jest/native"
mkdir -p "$JEST_NATIVE_DIR"
DEST="$JEST_NATIVE_DIR/$DEST_FILENAME"

echo "==> Copying $SRC → $DEST"
cp "$SRC" "$DEST"

echo "==> Done. Native binary available at $DEST"
echo "    Load via: require('./native') from packages/jest/src/"
