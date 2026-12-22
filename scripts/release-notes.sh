#!/bin/bash
# Prints one version's release notes: its section of CHANGELOG.md, from `## [<version>]` to the next `## `.
# Fails when the section is missing or lacks a heading every release has. Run it before tagging:
#   scripts/release-notes.sh 0.3.0
set -eu -o pipefail
cd "$(dirname "$0")/.."

version=${1:?usage: scripts/release-notes.sh <version>}
notes=$(awk -v head="## [$version]" 'index($0, head) == 1 { on = 1; next } on && /^## / { exit } on' CHANGELOG.md)
if [[ -z $notes ]]; then
  echo "::error::CHANGELOG.md has no notes under ## [$version]" >&2
  exit 1
fi

missing=0
# Improvements and fixes may share a heading or have one each.
for heading in 'Install Basa' 'New' '(Better|Fixed|Better and fixed)' 'Format and compatibility'; do
  if ! grep -qE "^### $heading\$" <<<"$notes"; then
    echo "::error::The $version notes in CHANGELOG.md need a section: ### $heading" >&2
    missing=1
  fi
done
[[ $missing == 0 ]] || exit 1

printf '%s\n' "$notes"
