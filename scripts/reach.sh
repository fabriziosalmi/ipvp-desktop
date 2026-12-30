#!/usr/bin/env bash
# scripts/reach.sh: the Settings for reaching this Mac from other networks change
# the arguments of the ipvp processes the app runs, and outlive a relaunch. A
# debug build runs with its own home folder under a fresh temporary directory and
# its ports moved by +43000, so a real ipvp on this Mac is not touched.
#
#   T1  the Tailscale switch starts the share's ipvp expose again with --tailnet,
#       and leaves ipvp up running
#   T2  a peer starts ipvp up again with --peers, and the share again after it
#   T3  through the proxy, the name still answers with the local page
#   T4  desktop-reach.json keeps the switch and the peer
#   T5  the next launch starts ipvp up with the peer and the share with --tailnet
#   T6  switch off and no peer: neither argument is passed any more
#   T7  Settings opens with the switch and the peer it saved
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "reach: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/ipvp" "$work/www"
echo "reached after new settings" > "$work/www/index.html"
settings="$work/ipvp/.ipvp/desktop-reach.json"
offset=43000
ctrl=$((7357 + offset))
proxy=$((7380 + offset))
peer="127.0.0.1:$((ctrl + 100))"
port=18090
pid=""
www=""
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  [ -n "$pid" ] && kill -TERM "$pid" 2>/dev/null || true
  [ -n "$pid" ] && wait "$pid" 2>/dev/null || true
  [ -n "$www" ] && kill -TERM "$www" 2>/dev/null || true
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
# Only the processes of this run: their net key lives under $work.
expose_pid() { pgrep -f "expose --service web --to 127.0.0.1:$port --net-key $work/" | head -1 || true; }
up_pid() { pgrep -f " up --mcast --ctrl :$ctrl " | head -1 || true; }
args_of() { [ -n "$1" ] && ps -p "$1" -o command= || true; }
has() { [[ " $1 " == *" $2 "* ]]; }
launch() { # <log> <steps>
  IPVP_DESKTOP_HOME="$work/ipvp" IPVP_DESKTOP_PORT_OFFSET=$offset IPVP_DESKTOP_E2E="$2" "$app" > "$1" 2>&1 &
  pid=$!
}
quit() {
  kill -TERM "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  pid=""
}

(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
www=$!

log="$work/app1.log"
launch "$log" "share $port; wait 1500; reach on -; wait 1500; reach on $peer; wait 60000"
wait_line 60 "e2e share $port (done|FAILED)" "$log" || { cat "$log"; exit 1; }
name="$(grep -Eo 'TIMING shared web\.[a-z2-7]{16}' "$log" | head -1 | cut -d' ' -f3)"
[ -n "$name" ] || { echo "reach: no shared name"; cat "$log"; exit 1; }
ex0="$(expose_pid)"; up0="$(up_pid)"

wait_line 60 "e2e reach on - (done|FAILED)" "$log" || true
ex1="$(expose_pid)"; up1="$(up_pid)"
ok=1
if grep -q "e2e reach on - done" "$log" && [ -n "$ex1" ] && [ "$ex1" != "$ex0" ] && has "$(args_of "$ex1")" --tailnet \
  && [ -n "$up1" ] && [ "$up1" = "$up0" ]; then ok=0; fi
check T1 $ok "the switch started ipvp expose again with --tailnet (pid $ex0 -> ${ex1:-none}), ipvp up kept pid $up0"

wait_line 60 "e2e reach on $peer (done|FAILED)" "$log" || true
ex2="$(expose_pid)"; up2="$(up_pid)"
ok=1
if grep -q "e2e reach on $peer done" "$log" && [ -n "$up2" ] && [ "$up2" != "$up1" ] && has "$(args_of "$up2")" "--peers $peer" \
  && [ -n "$ex2" ] && [ "$ex2" != "$ex1" ] && has "$(args_of "$ex2")" --tailnet; then ok=0; fi
check T2 $ok "the peer started ipvp up again with --peers $peer (pid $up1 -> ${up2:-none}), and the share after it"

body=""
for _ in $(seq 1 100); do
  body="$(curl -s -m 5 -x "http://127.0.0.1:$proxy" "http://$name.ipvp/" || true)"
  [ "$body" = "reached after new settings" ] && break
  sleep 0.1
done
ok=1; [ "$body" = "reached after new settings" ] && ok=0
check T3 $ok "through the proxy, $name answers with the local page"

ok=1
python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1]))
sys.exit(0 if d=={"tailnet":True,"peers":[sys.argv[2]]} else 1)' "$settings" "$peer" && ok=0
check T4 $ok "desktop-reach.json keeps the switch on and $peer"
quit

log="$work/app2.log"
# Settings opened from the gear shows what the first launch saved.
shown="(document.getElementById('settings-view').hidden&&document.getElementById('settings-open').click(),true)&&document.getElementById('reach-tailnet').checked&&[...document.querySelectorAll('#peer-list .name')].map(n=>n.textContent).join()==='$peer'"
launch "$log" "wait 4000; expect $shown; reach off -; wait 60000"
wait_line 60 "e2e wait 4000 done" "$log" || true
ex3="$(expose_pid)"; up3="$(up_pid)"
ok=1
if has "$(args_of "$up3")" "--peers $peer" && has "$(args_of "$ex3")" --tailnet; then ok=0; fi
check T5 $ok "the next launch started ipvp up with --peers $peer and the restored share with --tailnet"

wait_line 60 "e2e reach off - (done|FAILED)" "$log" || true
ok=1; grep -q "e2e expect .* done" "$log" && ok=0
check T7 $ok "Settings opened with the switch on and $peer in Peers"
ex4="$(expose_pid)"; up4="$(up_pid)"
ok=1
if grep -q "e2e reach off - done" "$log" && [ -n "$up4" ] && ! has "$(args_of "$up4")" --peers \
  && [ -n "$ex4" ] && ! has "$(args_of "$ex4")" --tailnet; then ok=0; fi
check T6 $ok "switch off and no peer: ipvp up runs without --peers, ipvp expose without --tailnet"

grep -h "TIMING" "$work"/app*.log | grep -E "shared|restored|reach|restarted" || true
exit "$fail"
