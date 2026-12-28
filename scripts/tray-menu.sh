#!/usr/bin/env bash
# scripts/tray-menu.sh: the menu bar menu lists the services of the network under
# the name of their device, and its entry opens the service. Two debug instances
# run with their own home folders under a fresh temporary directory and ports
# moved by +14000 (A, started hidden) and +24000 (B), so a real ipvp is not
# touched. A shares a local web server; B joins A's network and names A "mini2".
# A script cannot click a menu bar menu: B's e2e step waits for the entry in the
# menu it set and runs what a click on it runs.
#
#   M1  B's menu lists web.<zone of A> under "mini2"
#   M2  the entry opened a window of B that loaded the service: one request to A's server
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "tray-menu: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a" "$work/b" "$work/x" "$work/y" "$work/www"
chmod 700 "$work/x" "$work/y"
echo "served by A" > "$work/www/index.html"
pids=()
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || true; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null || true; done
  # IPVP_E2E_KEEP=<dir> keeps the logs (never the homes, which hold keys).
  if [ -n "${IPVP_E2E_KEEP:-}" ]; then mkdir -p "$IPVP_E2E_KEEP"; cp "$work"/*.log "$IPVP_E2E_KEEP"/ 2>/dev/null || true; fi
  rm -rf "$work"
}
trap cleanup EXIT

fail=0
check() { # <name> <0|1> <what>
  if [ "$2" = 0 ]; then echo "ok   $1 $3"; else echo "FAIL $1 $3"; fail=1; fi
}
wait_line() { # <seconds> <ERE> <log>
  local n=$(( $1 * 10 ))
  until grep -Eq "$2" "$3" 2>/dev/null; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.1; done
}

port=18087
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)
IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=14000 \
  IPVP_DESKTOP_E2E="share $port; export $work/x; wait 120000" "$app" --autostart > "$work/a.log" 2>&1 &
pids+=($!)
n=300; until [ -s "$work/x/pairing" ]; do n=$((n - 1)); [ "$n" -gt 0 ] || { cat "$work/a.log"; exit 1; }; sleep 0.1; done
cp "$work/x/pairing" "$work/y/pairing"; chmod 600 "$work/y/pairing"
cp "$work/x/zone" "$work/y/zone"

IPVP_DESKTOP_HOME="$work/b" IPVP_DESKTOP_PORT_OFFSET=24000 \
  IPVP_DESKTOP_E2E="join $work/y; rename-device $work/y mini2; tray-open $work/y mini2; wait 60000" \
  "$app" > "$work/b.log" 2>&1 &
pids+=($!)
wait_line 120 "e2e tray-open .* (done|FAILED)" "$work/b.log" || true

ok=1; grep -Eq 'tray lists web\.[a-z2-7]{16} under "mini2": true' "$work/b.log" && ok=0
check M1 $ok "B's menu lists web.<zone of A> under mini2"
wait_line 20 "page-finished" "$work/b.log" || true
sleep 1
got="$(grep -c 'GET /' "$work/www.log" || true)"
ok=1; if grep -Eq "e2e tray-open .* done" "$work/b.log" && [ "$got" = 1 ]; then ok=0; fi
check M2 $ok "the menu entry opened the service in a window of B ($got request(s) to A's server)"
exit "$fail"
