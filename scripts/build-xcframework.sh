#!/usr/bin/env bash
# Builds the release static libraries of basa-ffi for macOS, iOS and the iOS simulator,
# generates the Swift bindings into apple/Generated/ and assembles
# apple/Frameworks/BasaFFI.xcframework.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
# The archive paths passed to bindgen and Xcode must point to this build,
# even when the calling shell normally shares a Cargo target directory.
export CARGO_TARGET_DIR="$ROOT/target"

TARGETS=(aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim)
LIB=libbasa_ffi.a
GEN="$ROOT/apple/Generated"
OUT="$ROOT/apple/Frameworks/BasaFFI.xcframework"
STAGE="$ROOT/target/xcframework-stage"

export MACOSX_DEPLOYMENT_TARGET=26.0
export IPHONEOS_DEPLOYMENT_TARGET=26.0

for t in "${TARGETS[@]}"; do
  echo "== cargo build --release --target $t"
  cargo build --release -p basa-ffi --target "$t"
done

echo "== uniffi-bindgen (swift)"
rm -rf "$GEN" "$STAGE"
mkdir -p "$GEN" "$STAGE"
cargo run --release -q -p basa-ffi --features bindgen --bin uniffi-bindgen -- generate \
  --library "target/aarch64-apple-darwin/release/$LIB" \
  --language swift --out-dir "$STAGE/bindings"

# Swift source goes into the app; the C header and module map go into the xcframework headers.
mv "$STAGE/bindings/basa_ffi.swift" "$GEN/"
mkdir -p "$STAGE/headers"
mv "$STAGE/bindings/basa_ffiFFI.h" "$STAGE/headers/"
mv "$STAGE/bindings/basa_ffiFFI.modulemap" "$STAGE/headers/module.modulemap"

echo "== xcodebuild -create-xcframework"
rm -rf "$OUT"
mkdir -p "$(dirname "$OUT")"
args=()
for t in "${TARGETS[@]}"; do
  args+=(-library "target/$t/release/$LIB" -headers "$STAGE/headers")
done
xcodebuild -create-xcframework "${args[@]}" -output "$OUT"

echo "== done"
ls "$GEN" "$OUT"
