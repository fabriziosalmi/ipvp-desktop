#!/usr/bin/env bash
# scripts/bundle-open.sh: Open shows a service's page in the app bundle, not only
# in the bare binary the other scripts drive. macOS applies App Transport Security
# to a bundled app only, so a check outside a bundle cannot see it refuse the
# plain-HTTP load of a service window. This builds a debug bundle (it keeps the
# e2e driver), runs it with its own home folder under a fresh temporary directory
# and its ports moved by +45000, so a real ipvp on this Mac is not touched.
#
#   O1  the bundle's Info.plist lets plain HTTP through for names under ipvp
#   O2  Open in the bundled app loads the service's page through the proxy
#   O3  the page is read and its script runs: it fetches /img.png and /js
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
(cd "$root/src-tauri" && cargo tauri build --debug --bundles app >/dev/null 2>&1) \
  || { echo "bundle-open: cargo tauri build --debug failed" >&2; exit 1; }
bundle="$root/src-tauri/target/debug/bundle/macos/IPVP.app"
app="$bundle/Contents/MacOS/ipvp-desktop"

work="$(mktemp -d)"
mkdir -p "$work/ipvp" "$work/www"
echo '<h1>bundle ok</h1><img src="/img.png"><script>fetch("/js")</script>' > "$work/www/index.html"
port=18095
pid=""
www=""
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  [ -n "$pid" ] && kill -TERM "$pid" 2>/dev/null || true
  [ -n "$pid" ] && wait "$pid" 2>/dev/null || true
  [ -n "$www" ] && kill -TERM "$www" 2>/dev/null || true
  [ -n "$www" ] && wait "$www" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

fail=0
check() { # <name> <0|1> <what>
  if [ "$2" = 0 ]; then echo "ok   $1 $3"; else echo "FAIL $1 $3"; fail=1; fi
}
served() { grep -q "\"GET $1 HTTP" "$work/www.log"; }

key=NSAppTransportSecurity.NSExceptionDomains.ipvp
ats=0
[ "$(plutil -extract "$key.NSExceptionAllowsInsecureHTTPLoads" raw "$bundle/Contents/Info.plist" 2>/dev/null)" = true ] \
  && [ "$(plutil -extract "$key.NSIncludesSubdomains" raw "$bundle/Contents/Info.plist" 2>/dev/null)" = true ] || ats=1
check O1 "$ats" "the bundle's Info.plist allows plain HTTP under ipvp"

(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
www=$!
IPVP_DESKTOP_HOME="$work/ipvp" IPVP_DESKTOP_PORT_OFFSET=45000 \
  IPVP_DESKTOP_E2E="share $port; open-share; wait 6000" "$app" > "$work/app.log" 2>&1 &
pid=$!
n=0
until grep -q 'e2e end' "$work/app.log" 2>/dev/null; do
  n=$((n + 1)); [ "$n" -lt 400 ] || break; sleep 0.1
done
grep -E 'TIMING (reached|window-built|page-)' "$work/app.log" | sed 's/^TIMING /     /' || true

page=0; served / || page=1
check O2 "$page" "Open in the bundled app loads the page"
script=0; { served /img.png && served /js; } || script=1
check O3 "$script" "the page is read and its script runs"
exit "$fail"
