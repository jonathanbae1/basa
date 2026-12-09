#!/usr/bin/env bash
# Format freeze: runs scripts/check/format-probe.mjs on the current build with the freeze corpus and compares,
# per input, the input's sha256 and one sha256 per output kind (doc, md, blocks, tree, writeback, fmpatch;
# per vault: list_pages, search_pages, list_tags, get_graph, list_rows, conflict_copy) with
# spec/format-freeze.json.
#
#   scripts/check/format-freeze.sh             compare; exit 0 only when nothing differs
#   scripts/check/format-freeze.sh --record    rewrite the JSON (an input changed on purpose, or a new input)
#   scripts/check/format-freeze.sh --self-test negative control: a changed byte in each output kind is detected
#
# Builds nothing. Needs target/release/basa and the release-wasm module (BASA_BIN and BASA_WASM override them):
#   cargo build --release -p basa   and   cargo build -p basa-wasm --target wasm32-unknown-unknown --profile release-wasm
# Budget: under 60 s with the binaries prebuilt.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
basa="${BASA_BIN:-$root/target/release/basa}"
wasm="${BASA_WASM:-$root/target/wasm32-unknown-unknown/release-wasm/basa_wasm.wasm}"
core="$root/crates/wasm/js/core.ts"
frozen="$root/spec/format-freeze.json"
probe="$root/scripts/check/format-probe.mjs"

mode=compare
for arg in "$@"; do
  case "$arg" in
    --record) mode=record ;;
    --self-test) mode=self-test ;;
    *) echo "format-freeze: unknown argument $arg" >&2; exit 2 ;;
  esac
done

[ -x "$basa" ] || { echo "format-freeze: $basa does not exist; build it with: cargo build --release -p basa" >&2; exit 2; }
[ -f "$wasm" ] || { echo "format-freeze: $wasm does not exist; build it with: cargo build -p basa-wasm --target wasm32-unknown-unknown --profile release-wasm" >&2; exit 2; }
command -v node >/dev/null || { echo "format-freeze: node (22.18 or newer) is required" >&2; exit 2; }

if [ "$mode" = self-test ]; then
  exec node "$probe" self-test --basa "$basa" --wasm "$wasm" --core "$core"
fi

# FREEZE_KEEP=<dir> keeps the probe's outputs there (CI uploads them when the freeze fails).
if [ -n "${FREEZE_KEEP:-}" ]; then
  out="$FREEZE_KEEP"; rm -rf "$out"; mkdir -p "$out"
else
  out="$(mktemp -d "${TMPDIR:-/tmp}/basa-freeze.XXXXXX")"
  trap 'rm -rf "$out"' EXIT
fi
start=$(date +%s)
node "$probe" run --basa "$basa" --wasm "$wasm" --core "$core" --corpus freeze --out "$out"
elapsed=$(( $(date +%s) - start ))
status=0
if [ "$mode" = record ]; then
  node "$probe" freeze --out "$out" --frozen "$frozen" --record --seconds "$elapsed" || status=$?
else
  node "$probe" freeze --out "$out" --frozen "$frozen" || status=$?
fi
total=$(( $(date +%s) - start ))
echo "format-freeze: ${total} s (budget 60 s)"
[ "$total" -le 60 ] || echo "format-freeze: over the 60 s budget" >&2
exit "$status"
