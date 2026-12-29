#!/usr/bin/env bash
# Builds what the Android app takes from the rest of the repository into android/generated/: the basa-ffi shared library,
# its Kotlin bindings, the TinyASR speech JNI library and the editor bundle, then builds the debug APK.
# Run `npm ci` in editor/ first.
# With no arguments this builds the debug APK. Explicit Gradle tasks are forwarded, for example
# `scripts/build-android.sh installDebug`. `--check` runs the verification tasks; `--candidate` also builds the
# profile and benchmark APKs (final benchmark approval still needs the collected profile).
set -euo pipefail
cd "$(dirname "$0")/.."

API=31
NDK_VERSION=27.1.12297006
# An APK holds one ABI, so phones do not download the other one. BASA_ANDROID_ABI=x86_64 builds for emulators on a PC.
export ORG_GRADLE_PROJECT_basaAbi="${BASA_ANDROID_ABI:-arm64-v8a}"
ABI="$ORG_GRADLE_PROJECT_basaAbi"
case "$ABI" in
  arm64-v8a) TARGET=aarch64-linux-android ;;
  x86_64) TARGET=x86_64-linux-android ;;
  *) echo "BASA_ANDROID_ABI must be arm64-v8a or x86_64, not $ABI." >&2; exit 2 ;;
esac
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/$NDK_VERSION"
if [ -z "${JAVA_HOME:-}" ] && [ -d "/Applications/Android Studio.app" ]; then
  export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
fi
case "$(uname -s)" in Darwin) HOST=darwin-x86_64 ;; *) HOST=linux-x86_64 ;; esac
BIN="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/$HOST/bin"
[ -x "$BIN/llvm-ar" ] || { echo "Install Android NDK $NDK_VERSION first." >&2; exit 1; }
[ -x "$BIN/llvm-strip" ] || { echo "Android NDK $NDK_VERSION has no llvm-strip." >&2; exit 1; }
command -v npm >/dev/null || { echo "npm is required to build the editor bundle." >&2; exit 1; }
[ -d editor/node_modules ] || { echo "Run 'npm ci' in editor/ first." >&2; exit 1; }

name="${TARGET//-/_}"
upper="$(printf %s "$name" | tr '[:lower:]' '[:upper:]')"
export "CC_$name=$BIN/$TARGET$API-clang"
export "AR_$name=$BIN/llvm-ar"
export "CARGO_TARGET_${upper}_LINKER=$BIN/$TARGET$API-clang"
# Android devices may use 16 KB memory pages; keep both ELF segment alignment flags at 16 KB.
export "CARGO_TARGET_${upper}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"

# Fetch every locked target dependency so the notice generator and offline builds see wasm and Android crates alike.
cargo fetch --locked
# android/speech is a separate GPL-3.0-or-later workspace with its own lock file.
cargo fetch --locked --manifest-path android/speech/Cargo.toml

# BASA_WASM names a module built already (CI passes one); otherwise the editor script builds it.
npm --prefix editor run build
[ -f editor/dist/index.html ] || { echo "editor build did not produce editor/dist/index.html." >&2; exit 1; }

cargo rustc --release --locked -p basa-ffi --lib --crate-type cdylib --target "$TARGET"
LIB="$TARGET_DIR/$TARGET/release/libbasa_ffi.so"
cargo rustc --release --locked --manifest-path android/speech/Cargo.toml --lib --crate-type cdylib \
  --target "$TARGET" --target-dir "$TARGET_DIR"
SPEECH_LIB="$TARGET_DIR/$TARGET/release/libbasa_speech.so"

GEN=android/generated
# Replace only the paths this script produces; other asset producers keep their files beside them.
rm -rf "$GEN/kotlin" "$GEN/jniLibs" "$GEN/assets/editor"
mkdir -p "$GEN/kotlin" "$GEN/jniLibs/$ABI" "$GEN/assets/editor"
# Bindings come from the same unstripped cdylib; only the packaged copy is stripped.
cargo run --release --locked -q -p basa-ffi --features bindgen --bin uniffi-bindgen -- generate \
  --library "$LIB" --language kotlin --no-format --out-dir "$GEN/kotlin"
cp "$LIB" "$GEN/jniLibs/$ABI/libbasa_ffi.so"
"$BIN/llvm-strip" --strip-unneeded "$GEN/jniLibs/$ABI/libbasa_ffi.so"
cp "$SPEECH_LIB" "$GEN/jniLibs/$ABI/libbasa_speech.so"
"$BIN/llvm-strip" --strip-unneeded "$GEN/jniLibs/$ABI/libbasa_speech.so"
cp -R editor/dist/. "$GEN/assets/editor/"

CHECK_TASKS=(
  :app:compileDebugKotlin
  :app:testDebugUnitTest
  :app:assembleIsolated
  :app:assembleIsolatedAndroidTest
  :app:lintRelease
  :app:assembleRelease
)
check=0
candidate=0
forward=()
while [ $# -gt 0 ]; do
  case "$1" in
    --check) check=1; shift ;;
    --candidate) check=1; candidate=1; shift ;;
    --) shift; forward+=("$@"); break ;;
    -*) echo "Unknown option: $1" >&2; exit 2 ;;
    *) forward+=("$@"); break ;;
  esac
done
if [ ${#forward[@]} -gt 0 ]; then
  set -- "${forward[@]}"
elif [ "$check" -eq 1 ]; then
  set -- "${CHECK_TASKS[@]}"
  if [ "$candidate" -eq 1 ]; then
    set -- "$@" :app:assembleCollect :app:assembleBenchmark
  fi
else
  set -- assembleDebug
fi

cd android
# Builds never install, upload or sign a release.
./gradlew --console=plain "$@"
