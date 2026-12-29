#!/usr/bin/env bash
# Signs a release APK with a keystore kept outside this repository. Run locally by the release owner only.
# The keystore is never created or copied here; apksigner prompts for the passwords on the terminal.
# Usage: scripts/sign-android.sh <unsigned.apk> <signed-output.apk>
set -euo pipefail
cd "$(dirname "$0")/.."
REPO_ROOT="$(pwd -P)"

if [ $# -ne 2 ]; then
  echo "Usage: $0 <unsigned.apk> <signed-output.apk>" >&2
  exit 2
fi
INPUT="$1"
OUTPUT="$2"
[ -f "$INPUT" ] || { echo "Unsigned APK not found: $INPUT" >&2; exit 1; }
case "$INPUT" in *-unsigned.apk) ;; *) echo "Expected an unsigned Gradle APK (name ending -unsigned.apk)." >&2; exit 1 ;; esac
case "$OUTPUT" in *.apk) ;; *) echo "Output must end in .apk." >&2; exit 1 ;; esac

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
BUILD_TOOLS="$(ls -d "$ANDROID_HOME"/build-tools/* 2>/dev/null | sort -V | tail -1 || true)"
[ -n "$BUILD_TOOLS" ] || { echo "Install Android SDK Build Tools first." >&2; exit 1; }
APKSIGNER="$BUILD_TOOLS/apksigner"
ZIPALIGN="$BUILD_TOOLS/zipalign"
[ -x "$APKSIGNER" ] && [ -x "$ZIPALIGN" ] || { echo "apksigner and zipalign are required from $BUILD_TOOLS." >&2; exit 1; }

KEYSTORE="${BASA_ANDROID_KEYSTORE:-}"
if [ -z "$KEYSTORE" ]; then
  read -r -p "Keystore path (outside repository): " KEYSTORE
fi
[ -f "$KEYSTORE" ] || { echo "Keystore does not exist (this script never creates one): $KEYSTORE" >&2; exit 1; }
KEYSTORE_DIR="$(cd "$(dirname "$KEYSTORE")" && pwd -P)"
KEYSTORE_PATH="$KEYSTORE_DIR/$(basename "$KEYSTORE")"
case "$KEYSTORE_PATH" in
  "$REPO_ROOT"/*) echo "The signing keystore must live outside the repository." >&2; exit 1 ;;
esac

ALIAS="${BASA_ANDROID_KEY_ALIAS:-}"
if [ -z "$ALIAS" ]; then
  read -r -p "Key alias: " ALIAS
fi
[ -n "$ALIAS" ] || { echo "A key alias is required." >&2; exit 1; }

ALIGNED="$(mktemp "${TMPDIR:-/tmp}/basa-aligned-XXXXXX.apk")"
trap 'rm -f "$ALIGNED"' EXIT
"$ZIPALIGN" -P 16 -f 4 "$INPUT" "$ALIGNED"
"$APKSIGNER" sign --ks "$KEYSTORE_PATH" --ks-key-alias "$ALIAS" --out "$OUTPUT" "$ALIGNED"
"$APKSIGNER" verify --verbose --print-certs "$OUTPUT"
"$ZIPALIGN" -c -P 16 4 "$OUTPUT"
sha256sum "$OUTPUT" 2>/dev/null || shasum -a 256 "$OUTPUT"
