#!/usr/bin/env bash
# Which parts of CI a change needs (.github/workflows/ci.yml). Reads changed paths, one per line, on stdin and prints
# `rust=true|false`, `editor=true|false` and `android=true|false`, the form GitHub's step outputs take.
#
#   git diff --name-only "$BASE"...HEAD | scripts/ci/changes.sh
#
# A path runs nothing only when no check reads it; any path not named below runs everything.
#
#   - Runs nothing: docs/, brand/ and the top-level Markdown files, except what a check reads:
#       docs/agent-guide.md         include_str! in crates/app (`basa guide`), crates/ffi and its MCP test
#       brand/mark.svg              the Android launcher icon
#   - Android only: android/, the Android build and release scripts, brand/mark.svg
#   - Editor only: editor/, except editor/src/app/i18n/, which crates/core's menu tests read and the wasm crate's
#     TypeScript imports; editor changes also rebuild the Android app bundle.
#   - Everything: the rest, which includes crates/, spec/, scripts/, .github/, .config/, Cargo.*, rust-toolchain.toml,
#     deny.toml and resources/ (the starters, read by crates/core/tests/starters.rs, the crates/ffi template tests and
#     the freeze; the themes, read by the editor's colorTheme test).
set -euo pipefail

rust=false
editor=false
android=false
while IFS= read -r path; do
  [ -n "$path" ] || continue
  case "$path" in
    editor/src/app/i18n/*) rust=true; editor=true; android=true ;;
    editor/*) editor=true; android=true ;;
    docs/agent-guide.md) rust=true; editor=true; android=true ;;
    docs/*) ;;
    brand/mark.svg) android=true ;;
    brand/*) ;;
    android/* | scripts/build-android.sh | scripts/sign-android.sh | scripts/android-*.py | scripts/check/android-*.py) android=true ;;
    */*) rust=true; editor=true; android=true ;;
    *.md) ;;
    *) rust=true; editor=true; android=true ;;
  esac
done
echo "rust=$rust"
echo "editor=$editor"
echo "android=$android"
