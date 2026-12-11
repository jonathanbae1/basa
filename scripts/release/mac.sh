#!/usr/bin/env bash
# Builds the Mac app for release and packages it as a signed, notarized and stapled DMG:
#
#   scripts/release/mac.sh            writes target/release-mac/Basa-<version>.dmg
#
# The app and the DMG are each notarized and stapled, so the app opens without a network connection too.
#
# The app is built for Apple silicon only: scripts/build-xcframework.sh builds the Rust core for arm64 macOS.
#
# The version is the workspace version in Cargo.toml. What it needs on the Mac that runs it:
#
#   - Xcode, XcodeGen, Node 22 and the Rust toolchain with the Apple targets (the same as a development build);
#   - a "Developer ID Application" certificate with its private key in the login keychain
#     (Xcode, Settings, Accounts, Manage Certificates);
#   - notarization credentials stored in the keychain under a profile name, once:
#       xcrun notarytool store-credentials basa-notary --apple-id <apple id> --team-id <team id>
#     (it asks for an app-specific password). Nothing secret is read from or written to the repository.
#
# Environment:
#   BASA_TEAM_ID         the Developer ID team (default: the team of the first Developer ID Application certificate)
#   BASA_NOTARY_PROFILE  the notarytool keychain profile (default: basa-notary)
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
[ -n "$version" ] || { echo "mac.sh: no workspace version in Cargo.toml" >&2; exit 2; }
profile="${BASA_NOTARY_PROFILE:-basa-notary}"
identity_line="$(security find-identity -v -p codesigning | grep -m 1 '"Developer ID Application: ' || true)"
[ -n "$identity_line" ] || {
  echo "mac.sh: no Developer ID Application certificate in the keychain (Xcode, Settings, Accounts, Manage Certificates)" >&2
  exit 2
}
identity="$(sed -E 's/.*"(Developer ID Application: [^"]*)".*/\1/' <<<"$identity_line")"
team="${BASA_TEAM_ID:-$(sed -E 's/.*\(([A-Z0-9]{10})\)"$/\1/' <<<"$identity_line")}"
xcrun notarytool history --keychain-profile "$profile" >/dev/null || {
  echo "mac.sh: no notarytool credentials under the profile '$profile' (see the header of this script)" >&2
  exit 2
}

out="$root/target/release-mac"
rm -rf "$out"
mkdir -p "$out"
echo "== Basa $version, signed as $identity (team $team)"

echo "== the editor and the Rust core"
(cd editor && npm ci && npm run build)
scripts/build-xcframework.sh

echo "== the app (Release, Apple silicon, hardened runtime)"
(cd apple && xcodegen)
xcodebuild -project apple/Basa.xcodeproj -scheme BasaMac -configuration Release \
  -destination 'generic/platform=macOS' -archivePath "$out/Basa.xcarchive" archive ARCHS=arm64 \
  CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY="$identity" DEVELOPMENT_TEAM="$team" \
  ENABLE_HARDENED_RUNTIME=YES CODE_SIGN_ENTITLEMENTS="$root/scripts/release/Basa.entitlements" \
  OTHER_CODE_SIGN_FLAGS=--timestamp MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$version"
app="$out/Basa.xcarchive/Products/Applications/Basa.app"
codesign --verify --deep --strict --verbose=2 "$app"
# The output is read whole first: `grep -q` stopping early would end codesign with SIGPIPE, which pipefail reports.
signature="$(codesign --display --verbose=2 "$app" 2>&1)"
grep -q 'flags=.*runtime' <<<"$signature" || {
  echo "mac.sh: the app is not signed with the hardened runtime" >&2
  exit 1
}

# Submits a file for notarization and waits; fails unless Apple accepts it.
notarize() {
  local file="$1" record="$2"
  xcrun notarytool submit "$file" --keychain-profile "$profile" --wait --output-format json | tee "$record"
  grep -q '"status" *: *"Accepted"' "$record" || {
    echo "mac.sh: notarization of $file was not accepted; see: xcrun notarytool log <id> --keychain-profile $profile" >&2
    exit 1
  }
}

# The app is notarized and stapled first, so that a copy dragged out of the DMG carries its own ticket and opens
# offline; then the DMG around it is notarized and stapled too.
echo "== notarization of the app (waits for Apple's answer)"
ditto -c -k --keepParent "$app" "$out/Basa.zip"
notarize "$out/Basa.zip" "$out/notary-app.json"
xcrun stapler staple "$app"
xcrun stapler validate "$app"

echo "== the DMG"
stage="$out/dmg"
mkdir -p "$stage"
ditto "$app" "$stage/Basa.app"
ln -s /Applications "$stage/Applications"
dmg="$out/Basa-$version.dmg"
# APFS keeps file names byte for byte; HFS+ rewrites accented names (a starter has one) to another Unicode form,
# which no longer matches the names the app signature sealed.
hdiutil create -volname "Basa $version" -srcfolder "$stage" -fs APFS -format UDZO -ov "$dmg"
codesign --sign "$identity" --timestamp "$dmg"

echo "== notarization of the DMG (waits for Apple's answer)"
notarize "$dmg" "$out/notary-dmg.json"
xcrun stapler staple "$dmg"
xcrun stapler validate "$dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
spctl --assess --type execute --verbose=2 "$stage/Basa.app"

# From the DMG's folder, so the file names the DMG alone and `shasum -c` works where it is downloaded.
(cd "$out" && shasum -a 256 "$(basename "$dmg")") | tee "$dmg.sha256"
echo "== $dmg"
