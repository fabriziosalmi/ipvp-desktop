#!/usr/bin/env bash
# scripts/release-macos.sh: build IPVP.app from the committed code, sign it with a
# Developer ID, notarize and staple it, wrap it in a signed DMG, notarize and
# staple that, and prove Gatekeeper accepts both as a browser download.
#
# Usage: scripts/release-macos.sh [--out <dir>]
#
#   SIGN_IDENTITY   default: "Developer ID Application: Fabrizio Salmi (7FC7ZTYMYU)"
#   NOTARY_PROFILE  a profile saved with `xcrun notarytool store-credentials`
#                   (default: proxymate-notarize, the team's existing profile)
#
# The order follows what proxymate and l0-git learned: the nested ipvp binary is
# signed before the bundle (an outer signature must cover the inner ones), the
# app is notarized and stapled before it goes into the DMG (so it also launches
# offline), the DMG itself is signed (an unsigned DMG is rejected by Gatekeeper
# even when notarized), and the last step assesses copies that carry the
# quarantine attribute a browser sets.
set -euo pipefail

die() { echo "release-macos: $*" >&2; exit 1; }

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/dist"
[ "${1:-}" = "--out" ] && out="$2"
identity="${SIGN_IDENTITY:-Developer ID Application: Fabrizio Salmi (7FC7ZTYMYU)}"
profile="${NOTARY_PROFILE:-proxymate-notarize}"

[ "$(uname -s)" = Darwin ] || die "must run on macOS"
cd "$root"
[ -z "$(git status --porcelain)" ] || die "the work tree is not clean: a release is built from a commit"
commit="$(git rev-parse --short HEAD)"
version="$(python3 -c 'import json;print(json.load(open("src-tauri/tauri.conf.json"))["version"])')"

echo "==> ipvp sidecar (pinned in ipvp.lock)"
scripts/fetch-ipvp.sh

echo "==> build IPVP $version ($commit)"
(cd src-tauri && cargo tauri build --bundles app)
built="src-tauri/target/release/bundle/macos/IPVP.app"
[ -d "$built" ] || die "no app at $built"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
app="$work/IPVP.app"
ditto "$built" "$app"

sign() { codesign --force --options runtime --timestamp --sign "$identity" "$@"; }

echo "==> sign, inside out"
sign "$app/Contents/MacOS/ipvp"
sign "$app"
codesign --verify --strict --deep --verbose=2 "$app"

notarize() { # <file to submit>
  local result id status
  result="$(xcrun notarytool submit "$1" --keychain-profile "$profile" --wait --timeout 30m --output-format json)"
  id="$(plutil -extract id raw -o - - <<<"$result")"
  status="$(plutil -extract status raw -o - - <<<"$result")"
  echo "    submission $id: $status"
  if [ "$status" != Accepted ]; then
    xcrun notarytool log "$id" --keychain-profile "$profile" || true
    die "notarization of $(basename "$1") is '$status', not Accepted"
  fi
}

echo "==> notarize and staple the app"
ditto -c -k --keepParent "$app" "$work/IPVP.zip"
notarize "$work/IPVP.zip"
xcrun stapler staple "$app"

echo "==> DMG"
mkdir "$work/dmg"
ditto "$app" "$work/dmg/IPVP.app"
ln -s /Applications "$work/dmg/Applications"
dmg="$work/IPVP-$version.dmg"
hdiutil create -volname "IPVP $version" -srcfolder "$work/dmg" -ov -format UDZO "$dmg" >/dev/null
codesign --force --timestamp --sign "$identity" "$dmg"
notarize "$dmg"
xcrun stapler staple "$dmg"

echo "==> Gatekeeper, as after a browser download"
quarantine() { xattr -w com.apple.quarantine "0081;$(printf '%x' "$(date +%s)");Safari;" "$1"; }
probe="$work/probe"
mkdir "$probe"
ditto "$app" "$probe/IPVP.app"
cp "$dmg" "$probe/"
quarantine "$probe/IPVP.app"
quarantine "$probe/$(basename "$dmg")"
spctl --assess --type execute -vv "$probe/IPVP.app" 2>&1 | tee "$work/gk-app.txt"
grep -q "source=Notarized Developer ID" "$work/gk-app.txt" || die "Gatekeeper does not accept the app as notarized"
spctl --assess --type open --context context:primary-signature -vv "$probe/$(basename "$dmg")" 2>&1 | tee "$work/gk-dmg.txt"
grep -q "source=Notarized Developer ID" "$work/gk-dmg.txt" || die "Gatekeeper does not accept the DMG as notarized"
xcrun stapler validate "$probe/IPVP.app"
xcrun stapler validate "$probe/$(basename "$dmg")"

mkdir -p "$out"
cp "$dmg" "$out/"
(cd "$out" && shasum -a 256 "$(basename "$dmg")" > "$(basename "$dmg").sha256")
echo "==> done: $out/$(basename "$dmg") ($commit)"
cat "$out/$(basename "$dmg").sha256"
