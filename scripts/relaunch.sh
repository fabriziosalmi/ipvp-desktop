#!/usr/bin/env bash
# scripts/relaunch.sh: a shared service comes back after IPVP quits and starts
# again, and a stopped one does not. A debug build runs with its own home folder
# under a fresh temporary directory and its ports moved by +40000, so a real ipvp
# on this Mac is not touched.
#
#   R1  quitting stops the share, and keeps it on the list
#   R2  the next launch shares it again, under the same name
#   R3  the name answers again through the proxy, with the local service's page
#   R4  Stop takes it off the list
#   R5  the launch after Stop shares nothing
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "relaunch: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/ipvp" "$work/www"
echo "served again after a relaunch" > "$work/www/index.html"
list="$work/ipvp/.ipvp/desktop-shares.json"
proxy=47380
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
launch() { # <log> <e2e steps>
  IPVP_DESKTOP_HOME="$work/ipvp" IPVP_DESKTOP_PORT_OFFSET=40000 \
    IPVP_DESKTOP_E2E="$2" "$app" > "$1" 2>&1 &
  pid=$!
}
quit() {
  kill -TERM "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  pid=""
}
exposing() { pgrep -f "expose --service web --to 127.0.0.1:$port" >/dev/null; }
listed() { python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1])); s=d["shares"]
sys.exit(0 if s.get("web")==int(sys.argv[2]) and len(s)==1 else 1)' "$list" "$port"; }

port=18083
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
www=$!

launch "$work/1.log" "share $port; wait 60000"
wait_line 60 "e2e share $port (done|FAILED)" "$work/1.log" || { cat "$work/1.log"; exit 1; }
name="$(grep -Eo 'TIMING shared web\.[a-z2-7]{16}' "$work/1.log" | head -1 | cut -d' ' -f3)"
[ -n "$name" ] || { echo "relaunch: no shared name"; cat "$work/1.log"; exit 1; }
quit
ok=1; if ! exposing && listed; then ok=0; fi
check R1 $ok "quit stopped $name, and the list keeps web -> $port"

launch "$work/2.log" "wait 60000"
wait_line 60 "TIMING restore done=" "$work/2.log" || { cat "$work/2.log"; exit 1; }
ok=1; if grep -q "TIMING restored $name " "$work/2.log" && grep -q "restore done=1 failed=0" "$work/2.log"; then ok=0; fi
check R2 $ok "the next launch shared $name again ($(grep -Eo 'restored [^ ]+ [0-9]+ms' "$work/2.log" || true))"

body=""
for _ in $(seq 1 100); do
  body="$(curl -s -m 5 -x "http://127.0.0.1:$proxy" "http://$name.ipvp/" || true)"
  [ "$body" = "served again after a relaunch" ] && break
  sleep 0.1
done
ok=1; [ "$body" = "served again after a relaunch" ] && ok=0
check R3 $ok "through the proxy, $name answers with the local page"
quit

launch "$work/3.log" "stop-share; wait 60000"
wait_line 60 "e2e stop-share (done|FAILED)" "$work/3.log" || { cat "$work/3.log"; exit 1; }
ok=1
if grep -q "e2e stop-share done" "$work/3.log" && ! exposing \
  && python3 -I -c 'import json,sys; sys.exit(0 if json.load(open(sys.argv[1]))["shares"]=={} else 1)' "$list"; then ok=0; fi
check R4 $ok "Stop stopped $name and took it off the list"
quit

launch "$work/4.log" "wait 60000"
wait_line 60 "TIMING restore done=" "$work/4.log" || { cat "$work/4.log"; exit 1; }
ok=1; if grep -q "restore done=0 failed=0" "$work/4.log" && ! exposing; then ok=0; fi
check R5 $ok "the launch after Stop shared nothing"
quit

grep -h "TIMING" "$work"/[1-4].log | grep -E "ready|restored|restore done|shared" || true
echo "--- requests the local service got: $(grep -c '"GET' "$work/www.log" || true)"
exit "$fail"
