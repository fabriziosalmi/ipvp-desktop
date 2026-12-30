#!/usr/bin/env bash
# scripts/two-instances.sh: the two-Mac flow on one Mac, with two debug instances
# of the app that share nothing with a real ipvp: each has its own home folder
# under a fresh temporary directory and its ports moved (+10000 for A, +20000
# for B), so 7357/7358/7380 stay free.
#
#   A shares a local web server as "web" and exports its pairing link.
#   Before B pairs, B's proxy must not reach A's service.
#   Before B pairs, B's daemon does not list A's service.
#   B joins A's network through its Join form, then presses Open on web.<zone of A>
#   in its network list.
#   B shares a service of its own before the join; the join empties B's list of
#   shared services, in the window and in its saved file (J2).
#   Once B lists A's service, its network list no longer offers Add a device (E2).
#
# Prints the TIMING lines of both instances and the requests the service got, and
# exits 1 if a check fails.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "two-instances: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a" "$work/b" "$work/x" "$work/y" "$work/www"
chmod 700 "$work/x" "$work/y"
echo "served by A through ipvp" > "$work/www/index.html"
pids=()
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || true; done
  sleep 3
  # IPVP_E2E_KEEP=<dir> keeps the logs (never the homes, which hold keys).
  if [ -n "${IPVP_E2E_KEEP:-}" ]; then
    mkdir -p "$IPVP_E2E_KEEP"
    cp "$work"/*.log "$IPVP_E2E_KEEP"/ 2>/dev/null || true
    for side in a b; do
      cp "$work/$side/.ipvp/../"*.log "$IPVP_E2E_KEEP"/ 2>/dev/null || true
    done
  fi
  rm -rf "$work"
}
trap cleanup EXIT

# What holds the default ports already (a real ipvp, say) is not the test's doing.
default_holders() { lsof -t -nP -iTCP:7358 -iTCP:7380 -iUDP:7357 2>/dev/null | sort -u || true; }
held_before="$(default_holders)"
# The ipvp and app processes of this build that run before the test are not its own.
debug_procs() { pgrep -f "$root/src-tauri/target/debug/ipvp" 2>/dev/null | sort -u || true; }
procs_before="$(debug_procs)"

port=18082
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)

IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=10000 \
  IPVP_DESKTOP_E2E="share $port; export $work/x; wait 60000" "$app" > "$work/a.log" 2>&1 &
pids+=($!)
IPVP_DESKTOP_HOME="$work/b" IPVP_DESKTOP_PORT_OFFSET=20000 \
  IPVP_DESKTOP_E2E="share $port; join $work/y; expect 'J2'&&document.querySelectorAll('#shares li').length===0; open-listed $work/y; expect 'E2'&&document.getElementById('net-add-row').hidden; wait 60000" "$app" > "$work/b.log" 2>&1 &
pids+=($!)

wait_for() { # <seconds> <command...>
  local n=$(( $1 * 10 )); shift
  until "$@" >/dev/null 2>&1; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.1; done
}
wait_for 30 test -s "$work/x/pairing" || { echo "A did not export its pairing link"; cat "$work/a.log"; exit 1; }
wait_for 30 curl -sf -m 1 http://127.0.0.1:27358/status || { echo "B did not start"; cat "$work/b.log"; exit 1; }
zone="$(cat "$work/x/zone")"

# T1: B is not in A's network yet.
code="$(curl -s -o /dev/null -w '%{http_code}' -m 10 -x http://127.0.0.1:27380 "http://web.$zone.ipvp/" || true)"
before="$(grep -c 'GET /' "$work/www.log" || true)"
echo "T1 before pairing: B's proxy answered $code; the service logged $before request(s)"
fail=0
[ "$code" = 502 ] && [ "$before" = 0 ] || { echo "FAIL T1"; fail=1; }
# Entries named web.<zone of A> in B's list (the JSON is one line, so grep -c would count 1 for two).
listed() { curl -s -m 2 http://127.0.0.1:27358/services | python3 -I -c 'import json,sys
print(sum(1 for s in json.load(sys.stdin)["services"] if s["name"]==sys.argv[1]))' "web.$zone" 2>/dev/null || echo 0; }
l_before="$(listed)"
echo "L1 before pairing: B's daemon lists web.<zone of A> $l_before time(s)"
[ "$l_before" = 0 ] || { echo "FAIL L1"; fail=1; }

# Hand the link over, as a user would paste it.
cp -p "$work/x/pairing" "$work/x/zone" "$work/y/"
wait_for 40 grep -q "page-finished" "$work/b.log" || echo "B did not load the page"
sleep 1
after="$(grep -c 'GET /' "$work/www.log" || true)"
echo "T2 after pairing: the service logged $((after - before)) request(s) from B"
[ "$((after - before))" = 1 ] || { echo "FAIL T2"; fail=1; }
# J2: the join emptied B's shares, in the window and in the file the next launch reads.
wait_for 40 grep -Eq "e2e expect 'J2'.* (done|FAILED)" "$work/b.log" || true
# clear() removes the file; a file still there must hold no share.
saved_file="$work/b/.ipvp/desktop-shares.json"
if [ -e "$saved_file" ]; then
  saved_b="$(python3 -I -c 'import json,sys
print(len(json.load(open(sys.argv[1])).get("shares", {})))' "$saved_file" 2>/dev/null || echo unreadable)"
else
  saved_b=0
fi
echo "J2 after the join: B's window lists $(grep -Eq "e2e expect 'J2'.* done" "$work/b.log" && echo no || echo some) shares; its saved file holds $saved_b share(s)"
grep -Eq "e2e share $port done" "$work/b.log" && grep -Eq "e2e expect 'J2'.* done" "$work/b.log" && [ "$saved_b" = 0 ] || { echo "FAIL J2"; fail=1; }
l_after="$(listed)"
echo "L2 after pairing: B's daemon lists web.<zone of A> $l_after time(s)"
[ "$l_after" = 1 ] || { echo "FAIL L2"; fail=1; }
# E2: once another device shares a service, B's list no longer offers Add a device.
wait_for 40 grep -Eq "e2e expect 'E2'.* (done|FAILED)" "$work/b.log" || true
if grep -Eq "e2e expect 'E2'.* done" "$work/b.log"; then echo "E2 B lists A's service and no longer offers Add a device"
else echo "FAIL E2 B still offers Add a device while it lists A's service"; fail=1; fi
echo "--- A"; grep TIMING "$work/a.log" || true
echo "--- B"; grep TIMING "$work/b.log" || true
new_holders="$(comm -13 <(echo "$held_before") <(default_holders) | grep -c . || true)"
echo "--- default ports bound by the run: $new_holders (held before it: $(echo "$held_before" | grep -c . || true))"
[ "$new_holders" = 0 ] || { echo "FAIL default ports bound"; fail=1; }
# Quit both apps the normal way; nothing they started may outlive them.
for p in "${pids[@]:1}"; do kill -TERM "$p" 2>/dev/null || true; done
for p in "${pids[@]:1}"; do wait "$p" 2>/dev/null || true; done
sleep 1
left="$(comm -13 <(echo "$procs_before") <(debug_procs) | grep -c . || true)"
echo "--- processes of this build left after both apps quit: $left"
[ "$left" = 0 ] || { echo "FAIL processes left"; fail=1; }
exit "$fail"
