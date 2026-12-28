#!/usr/bin/env bash
# Builds what the Android app takes from the rest of the repository into android/generated/: the basa-ffi shared library,
# its Kotlin bindings and the editor bundle (run `npm run build` in editor/ first). Then builds the debug APK.
# Extra arguments replace the Gradle task, for example `scripts/build-android.sh installDebug`.
set -euo pipefail
cd "$(dirname "$0")/.."

API=31
NDK_VERSION=27.1.12297006
TARGET=aarch64-linux-android
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/$NDK_VERSION"
if [ -z "${JAVA_HOME:-}" ] && [ -d "/Applications/Android Studio.app" ]; then
  export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
fi
case "$(uname -s)" in Darwin) HOST=darwin-x86_64 ;; *) HOST=linux-x86_64 ;; esac
BIN="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/$HOST/bin"
[ -x "$BIN/llvm-ar" ] || { echo "Install Android NDK $NDK_VERSION first." >&2; exit 1; }
[ -f editor/dist/index.html ] || { echo "Run 'npm run build' in editor/ first." >&2; exit 1; }

export CC_aarch64_linux_android="$BIN/$TARGET$API-clang"
export AR_aarch64_linux_android="$BIN/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
# Android devices may use 16 KB memory pages, and a library aligned to 4 KB does not load on them.
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"

cargo rustc --release --locked -p basa-ffi --lib --crate-type cdylib --target "$TARGET"
LIB="$TARGET_DIR/$TARGET/release/libbasa_ffi.so"

GEN=android/generated
rm -rf "$GEN"
mkdir -p "$GEN/kotlin" "$GEN/jniLibs/arm64-v8a" "$GEN/assets"
cargo run --release -q --locked -p basa-ffi --features bindgen --bin uniffi-bindgen -- generate \
  --library "$LIB" --language kotlin --no-format --out-dir "$GEN/kotlin"
cp "$LIB" "$GEN/jniLibs/arm64-v8a/"
cp -R editor/dist "$GEN/assets/editor"

cd android
if [ $# -eq 0 ]; then set -- assembleDebug; fi
./gradlew --console=plain "$@"
