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
#   M3  the first line of B's menu says it is on IPVP and that 1 other device shares services
#   M4  on A, started hidden, Share a local service… puts the window on screen with
#       the focus in the Share form's Name field
#   M6  on A, Add a device… opens Settings with the focus on Show pairing code
#   M7  Settings shows the version of the app and of the bundled ipvp
#   M5  Copy zone ID hands B's zone_id to the clipboard command: B runs with
#       IPVP_DESKTOP_PBCOPY (debug builds only) set to a script that writes to a
#       file, so the clipboard of this Mac is not touched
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
# What the page shows after each shortcut of the menu, read through the e2e expect step.
share_focus="expect !document.getElementById('main-view').hidden && document.activeElement.id==='share-name'"
versions="expect /^IPVP [0-9]+[.][0-9]+[.][0-9]+ · ipvp [0-9]+[.][0-9]+[.][0-9]+ [(][0-9a-f]+[)]\$/.test(document.getElementById('versions').textContent)"
pair_focus="expect !document.getElementById('settings-view').hidden && document.activeElement.id==='pair-show'"
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)
IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=14000 \
  IPVP_DESKTOP_E2E="share $port; export $work/x; hidden; tray-action share; $share_focus; tray-action pair; $pair_focus; $versions; wait 120000" "$app" --autostart > "$work/a.log" 2>&1 &
pids+=($!)
n=300; until [ -s "$work/x/pairing" ]; do n=$((n - 1)); [ "$n" -gt 0 ] || { cat "$work/a.log"; exit 1; }; sleep 0.1; done
cp "$work/x/pairing" "$work/y/pairing"; chmod 600 "$work/y/pairing"
cp "$work/x/zone" "$work/y/zone"

mkdir -p "$work/z"; chmod 700 "$work/z"
printf '#!/bin/sh\ncat > "%s"\n' "$work/clip" > "$work/pbcopy"; chmod 700 "$work/pbcopy"
status="This Mac is on IPVP · 1 other device shares services"
IPVP_DESKTOP_HOME="$work/b" IPVP_DESKTOP_PORT_OFFSET=24000 IPVP_DESKTOP_PBCOPY="$work/pbcopy" \
  IPVP_DESKTOP_E2E="join $work/y; rename-device $work/y mini2; tray-open $work/y mini2; tray-status $status; tray-action copy-zone; export $work/z; wait 60000" \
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
wait_line 40 "e2e tray-status .* (done|FAILED)" "$work/b.log" || true
ok=1; grep -q "e2e tray-status $status done" "$work/b.log" && ok=0
check M3 $ok "B's menu starts with: $(sed -n 's/^TIMING tray status "\(.*\)" [0-9]*ms$/\1/p' "$work/b.log" | tail -1)"
wait_line 40 "e2e tray-action share (done|FAILED)" "$work/a.log" || true
wait_line 40 "e2e expect .*versions.* (done|FAILED)" "$work/a.log" || true
ok=1
if grep -q "e2e hidden done" "$work/a.log" && grep -q "e2e tray-action share done" "$work/a.log" \
  && grep -Fq "e2e $share_focus done" "$work/a.log"; then ok=0; fi
check M4 $ok "A started hidden, and Share a local service… put its window on screen, the focus in Name"
ok=1
if grep -q "e2e tray-action pair done" "$work/a.log" && grep -Fq "e2e $pair_focus done" "$work/a.log"; then ok=0; fi
check M6 $ok "Add a device… opened Settings with the focus on Show pairing code"
ok=1; grep -Fq "e2e $versions done" "$work/a.log" && ok=0
check M7 $ok "Settings shows IPVP <x.y.z> · ipvp <x.y.z> (<commit>)"
wait_line 40 "e2e export $work/z (done|FAILED)" "$work/b.log" || true
ok=1; if [ -s "$work/z/zone" ] && [ "$(cat "$work/clip" 2>/dev/null)" = "$(cat "$work/z/zone")" ]; then ok=0; fi
check M5 $ok "Copy zone ID handed B's zone_id to the clipboard command"
exit "$fail"
