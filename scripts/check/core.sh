#!/usr/bin/env bash
# The core and vault checks: the fixture tests of the core and the vault (opening, ids, ranges, oversize files,
# Notion exports, duplicate ids) and the hygiene check (no `todo!` or `unimplemented!` in core or vault).
#
#   scripts/check/core.sh                    all of it
#   scripts/check/core.sh --list-tests       its tests, one `<package> <test target>` per line
#   scripts/check/core.sh --no-cargo-tests   all but its tests: CI runs them with every test of the default
#                                          members and checks they are among them (.github/workflows/ci.yml)
set -euo pipefail
cd "$(dirname "$0")/../.."

tests=("basa-core fixtures" "basa-vault open" "basa-vault index" "basa-vault ranges" "basa-vault oversize"
  "basa-vault notion" "basa-vault ids" "basa oversize_edit" "basa duplicate_id_write")
case "${1:-}" in
  "") run_tests=true ;;
  --no-cargo-tests) run_tests=false ;;
  --list-tests) printf '%s\n' "${tests[@]}"; exit 0 ;;
  *) echo "usage: $0 [--list-tests | --no-cargo-tests]" >&2; exit 2 ;;
esac

if "$run_tests"; then
  for t in "${tests[@]}"; do
    read -r package target <<<"$t"
    cargo test -p "$package" --test "$target"
  done
fi

status=0
grep -rnE 'todo!|unimplemented!' crates/core/src crates/vault/src || status=$?
if [[ "$status" -ne 1 ]]; then
  echo "hygiene check failed (grep exit $status)" >&2
  exit 1
fi
