#!/usr/bin/env bash
# The lint checks, all of which must exit 0:
#   1. clippy with `clippy::pedantic` (the workspace lints in Cargo.toml) on every target of the crates under crates/,
#      with all features, as errors;
#   2. the same lints on `basa-wasm` for wasm32-unknown-unknown (the library; its tests build only for the host);
#   3. the editor has no explicit TypeScript `any` (editor/scripts/check-no-any.mjs);
#   4. `cargo deny check`: licences, advisories, bans and sources (deny.toml);
#   5. `cargo machete`: no unused dependency.
# Needs `cargo-deny` and `cargo-machete` (`cargo install cargo-deny cargo-machete --locked`) and editor/node_modules;
# `cargo deny` fetches the advisory database, so it needs the network.
#
#   scripts/check/lints.sh          all five
#   scripts/check/lints.sh rust     1, 2, 4 and 5 (CI's Rust job)
#   scripts/check/lints.sh editor   3 (CI's editor job)
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

part="${1:-all}"
case "$part" in
  all | rust | editor) ;;
  *) echo "usage: $0 [rust | editor]" >&2; exit 2 ;;
esac

if [ "$part" != editor ]; then
  echo "== clippy: crates/, all targets and features"
  cargo clippy --workspace --all-targets --all-features -- -D warnings

  echo "== clippy: basa-wasm, wasm32-unknown-unknown"
  cargo clippy -p basa-wasm --target wasm32-unknown-unknown -- -D warnings
fi

if [ "$part" != rust ]; then
  echo "== editor: no explicit any"
  (cd editor && node scripts/check-no-any.mjs)
fi

if [ "$part" != editor ]; then
  echo "== cargo deny"
  cargo deny check

  echo "== cargo machete"
  cargo machete
fi

echo "lints: all clean"
