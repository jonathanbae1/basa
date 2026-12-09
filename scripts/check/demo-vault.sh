#!/usr/bin/env bash
# The example vault in examples/demo-vault is what scripts/demo_vault.py writes: regenerate it into a temporary folder
# and compare. After changing the script, run `scripts/check/demo-vault.sh --write` and commit the result.
set -euo pipefail
cd "$(dirname "$0")/../.."

case "${1:-}" in
  "") ;;
  --write) rm -rf examples/demo-vault && mkdir -p examples/demo-vault && python3 scripts/demo_vault.py examples/demo-vault
    exit 0 ;;
  *) echo "usage: $0 [--write]" >&2; exit 2 ;;
esac

out="$(mktemp -d "${TMPDIR:-/tmp}/basa-demo.XXXXXX")"
trap 'rm -rf "$out"' EXIT
python3 scripts/demo_vault.py "$out"
if ! diff -r examples/demo-vault "$out"; then
  echo "examples/demo-vault differs from what scripts/demo_vault.py writes; run scripts/check/demo-vault.sh --write" >&2
  exit 1
fi
echo "demo-vault: examples/demo-vault matches scripts/demo_vault.py"
