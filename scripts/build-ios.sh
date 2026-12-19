#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

usage() {
  cat <<'EOF'
Usage: scripts/build-ios.sh [prepare|build|archive]

Requires Apple silicon, Xcode 26+, XcodeGen, Node/npm and Rust with targets
wasm32-unknown-unknown, aarch64-apple-darwin, aarch64-apple-ios and
aarch64-apple-ios-sim. Each action rebuilds the editor and native bindings.

  prepare  Generate apple/Basa.xcodeproj; open scheme BasaiOS to run tests.
  build    Build the Debug iPhone simulator app (default).
  archive  Create target/ios/Basa.xcarchive for a generic iOS device.
           Set DEVELOPMENT_TEAM to your team ID. First install signing identities
           and profiles for dev.basa.ios, dev.basa.ios.share and dev.basa.ios.controls
           with group.dev.basa.ios enabled. No provisioning changes or upload.
EOF
}

if (( $# > 1 )); then usage >&2; exit 2; fi
action=${1:-build}
case "$action" in
  prepare|build) ;;
  archive) : "${DEVELOPMENT_TEAM:?Set DEVELOPMENT_TEAM to archive; see --help}" ;;
  -h|--help) usage; exit 0 ;;
  *) usage >&2; exit 2 ;;
esac

(cd editor && npm ci && npm run build)
bash scripts/build-xcframework.sh
(cd apple && xcodegen generate)

args=(-project apple/Basa.xcodeproj -scheme BasaiOS -derivedDataPath "$root/target/ios/DerivedData")
case "$action" in
  build)
    xcodebuild "${args[@]}" -configuration Debug -destination 'generic/platform=iOS Simulator' build
    ;;
  archive)
    xcodebuild "${args[@]}" -configuration Release -destination 'generic/platform=iOS' \
      -archivePath "$root/target/ios/Basa.xcarchive" DEVELOPMENT_TEAM="$DEVELOPMENT_TEAM" archive
    ;;
esac
