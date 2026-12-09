#!/usr/bin/env bash
# The editor checks: the tests that drive the real binary (CLI and `basa mcp`) through the edits the editor makes,
# the WebAssembly build and its size, the editor bundle within its size budgets, and the editor's tests.
#
#   scripts/check/editor.sh                    all of it
#   scripts/check/editor.sh --list-tests       its tests, one `<package> <test target>` per line
#   scripts/check/editor.sh --no-cargo-tests   all but its tests: CI runs them with every test of the default
#                                          members and checks they are among them (.github/workflows/ci.yml)
set -euo pipefail
cd "$(dirname "$0")/../.."

# The tests that drive the real binary: concurrent writers, a stale MCP session, a restart, direct file writes,
# byte-exact and lossy round trips, block addresses and the input size limit.
tests=(concurrent_edits mcp_stale_base base_store_restart direct_write write_back_bytes write_back_lossy block_addressing
  input_limits)
case "${1:-}" in
  "") run_tests=true ;;
  --no-cargo-tests) run_tests=false ;;
  --list-tests) printf 'basa %s\n' "${tests[@]}"; exit 0 ;;
  *) echo "usage: $0 [--list-tests | --no-cargo-tests]" >&2; exit 2 ;;
esac
if "$run_tests"; then
  for t in "${tests[@]}"; do
    cargo test -p basa --test "$t"
  done
fi

# The WebAssembly build, and its size on record. The profile is the one the editor ships and the size budgets
# measure (`release-wasm`); `npm run build` below reuses this build instead of compiling the module a second time.
# BASA_WASM names a module built already (CI's `wasm` job); then nothing is compiled here.
if [[ -n "${BASA_WASM:-}" ]]; then
  wasm="$BASA_WASM"
else
  cargo build -p basa-wasm --target wasm32-unknown-unknown --profile release-wasm
  wasm=target/wasm32-unknown-unknown/release-wasm/basa_wasm.wasm
fi
if [[ ! -f "$wasm" ]]; then
  echo "expected build output $wasm is missing" >&2
  exit 1
fi
bytes=$(wc -c <"$wasm" | tr -d ' ')
mkdir -p target
printf '{\n  "artifact": "%s",\n  "target": "wasm32-unknown-unknown",\n  "profile": "release-wasm",\n  "bytes": %s\n}\n' \
  "$wasm" "$bytes" >target/wasm-size.json

# The editor is built on the WebAssembly module, and the TypeScript stand-in it replaced is gone.
(
  cd editor
  npm run build
  npm test
  if test -e src/wasm-standin; then
    echo "editor/src/wasm-standin still exists" >&2
    exit 1
  fi
  # grep exits 1 when nothing matches (the pass case) and 2 on an error (a failure).
  status=0
  grep -rl 'wasm-standin' src || status=$?
  if [[ "$status" -ne 1 ]]; then
    echo "a file under editor/src still names wasm-standin (grep exit $status)" >&2
    exit 1
  fi
)
