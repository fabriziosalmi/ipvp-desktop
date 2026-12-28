#!/usr/bin/env bash
# scripts/device-names.sh: a name given to another device in the window is kept
# on this Mac, comes back at the next launch, and can be cleared. Two debug
# instances run with their own home folders under a fresh temporary directory and
# ports moved by +12000 (A, started hidden) and +22000 (B), so a real ipvp is not
# touched. A shares a service; B joins A's network and renames A.
#
#   N1  Rename in B's window keeps the name for A's zone_id, in a 0600 file
#   N2  B's next launch knows the name
#   N3  saving an empty name clears it
#   N4  A's home holds no name file: the name stays on B
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "device-names: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a" "$work/b" "$work/x" "$work/y" "$work/www"
chmod 700 "$work/x" "$work/y"
echo "served by A" > "$work/www/index.html"
names="$work/b/.ipvp/desktop-devices.json"
pids=()
bpid=""
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}" $bpid; do kill -TERM "$p" 2>/dev/null || true; done
  for p in "${pids[@]}" $bpid; do wait "$p" 2>/dev/null || true; done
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
launch_b() { # <log> <e2e steps>
  IPVP_DESKTOP_HOME="$work/b" IPVP_DESKTOP_PORT_OFFSET=22000 IPVP_DESKTOP_E2E="$2" "$app" > "$1" 2>&1 &
  bpid=$!
}
quit_b() {
  kill -TERM "$bpid" 2>/dev/null || true
  wait "$bpid" 2>/dev/null || true
  bpid=""
}
kept() { # <name>: B's file keeps <name> for A's zone_id, and nothing else
  python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1]))["names"]
sys.exit(0 if d=={sys.argv[2]: sys.argv[3]} else 1)' "$names" "$(cat "$work/x/zone")" "$1"
}

port=18086
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)
IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=12000 \
  IPVP_DESKTOP_E2E="share $port; export $work/x; wait 120000" "$app" --autostart > "$work/a.log" 2>&1 &
pids+=($!)
n=300; until [ -s "$work/x/pairing" ]; do n=$((n - 1)); [ "$n" -gt 0 ] || { cat "$work/a.log"; exit 1; }; sleep 0.1; done
cp "$work/x/pairing" "$work/y/pairing"; chmod 600 "$work/y/pairing"
cp "$work/x/zone" "$work/y/zone"

launch_b "$work/b1.log" "join $work/y; rename-device $work/y mini2; wait 60000"
wait_line 90 "e2e rename-device .* (done|FAILED)" "$work/b1.log" || true
ok=1
if grep -Eq "e2e rename-device .* done" "$work/b1.log" && kept mini2 \
  && [ "$(stat -f %Lp "$names")" = 600 ]; then ok=0; fi
check N1 $ok "Rename in B's window kept mini2 for A's zone_id ($(stat -f %Lp "$names" 2>/dev/null || echo none))"
quit_b

launch_b "$work/b2.log" "device-name $work/y mini2; rename-device $work/y ; wait 60000"
wait_line 60 "e2e device-name .* (done|FAILED)" "$work/b2.log" || true
ok=1; grep -Eq "e2e device-name .* done" "$work/b2.log" && ok=0
check N2 $ok "B's next launch knows A as mini2"
wait_line 60 "e2e rename-device .* (done|FAILED)" "$work/b2.log" || true
ok=1; if grep -Eq "e2e rename-device .* done" "$work/b2.log" && python3 -I -c 'import json,sys
sys.exit(0 if json.load(open(sys.argv[1]))["names"]=={} else 1)' "$names"; then ok=0; fi
check N3 $ok "saving an empty name cleared it"
quit_b

ok=1; [ ! -e "$work/a/.ipvp/desktop-devices.json" ] && ok=0
check N4 $ok "A's home holds no name file"
exit "$fail"
