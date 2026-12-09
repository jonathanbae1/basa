#!/usr/bin/env bash
# Which parts of CI a change needs (.github/workflows/ci.yml). Reads changed paths, one per line, on stdin and prints
# `rust=true|false` and `editor=true|false`, the form GitHub's step outputs take.
#
#   git diff --name-only "$BASE"...HEAD | scripts/ci/changes.sh
#
# A path runs nothing only when no check reads it; any path not named below runs everything.
#
#   - Runs nothing: apple/ (the Swift apps, built on the Mac only), docs/, brand/ and the top-level Markdown files,
#     except what a check reads:
#       apple/Resources/Starters/   read by crates/core/tests/starters.rs, the crates/ffi template tests and the freeze
#       docs/agent-guide.md         include_str! in crates/app (`basa guide`) and its MCP test
#   - Editor only: editor/, except editor/src/app/i18n/, which crates/core's menu tests read and the wasm crate's
#     TypeScript imports.
#   - Everything: the rest, which includes crates/, spec/, scripts/, .github/, .config/, Cargo.*, rust-toolchain.toml
#     and deny.toml.
set -euo pipefail

rust=false
editor=false
while IFS= read -r path; do
  [ -n "$path" ] || continue
  case "$path" in
    editor/src/app/i18n/*) rust=true; editor=true ;;
    editor/*) editor=true ;;
    apple/Resources/Starters/* | docs/agent-guide.md) rust=true; editor=true ;;
    apple/* | docs/* | brand/*) ;;
    */*) rust=true; editor=true ;;
    *.md) ;;
    *) rust=true; editor=true ;;
  esac
done
echo "rust=$rust"
echo "editor=$editor"
