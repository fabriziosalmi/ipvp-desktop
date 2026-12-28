#!/usr/bin/env bash
# scripts/stopped-share.sh: a share whose ipvp expose ends on its own stays in the
# window as stopped, and its Restart button shares it again. A debug build runs
# with its own home folder under a fresh temporary directory and its ports moved
# by +41000, so a real ipvp on this Mac is not touched.
#
#   S1  after its ipvp expose is killed, the share is stopped, with the reason
#   S2  Restart in the window starts ipvp expose again on the same port
#   S3  through the proxy, the name answers again with the local service's page
#   S4  the list of shared services kept web -> port all along
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "stopped-share: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/ipvp" "$work/www"
echo "served again after a restart" > "$work/www/index.html"
list="$work/ipvp/.ipvp/desktop-shares.json"
proxy=48380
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
port=18084
# Only the expose of this run: its net key lives under $work.
expose_pids() { pgrep -f "expose --service web --to 127.0.0.1:$port --net-key $work/" || true; }
listed() { python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1])); s=d["shares"]
sys.exit(0 if s.get("web")==int(sys.argv[2]) and len(s)==1 else 1)' "$list" "$port"; }

(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
www=$!

log="$work/app.log"
IPVP_DESKTOP_HOME="$work/ipvp" IPVP_DESKTOP_PORT_OFFSET=41000 \
  IPVP_DESKTOP_E2E="share $port; restart-share; wait 60000" "$app" > "$log" 2>&1 &
pid=$!
wait_line 60 "e2e share $port (done|FAILED)" "$log" || { cat "$log"; exit 1; }
name="$(grep -Eo 'TIMING shared web\.[a-z2-7]{16}' "$log" | head -1 | cut -d' ' -f3)"
[ -n "$name" ] || { echo "stopped-share: no shared name"; cat "$log"; exit 1; }
first="$(expose_pids)"
[ -n "$first" ] || { echo "stopped-share: no ipvp expose for $name"; exit 1; }
ok_listed_before=1; listed && ok_listed_before=0
kill -KILL "$first"

wait_line 30 "TIMING stopped: " "$log" || true
why="$(grep -Eo 'TIMING stopped: .*' "$log" | head -1 | cut -d' ' -f3-)"
ok=1; [[ "$why" == *"signal 9"* ]] && ok=0
check S1 $ok "after a kill -9 of its ipvp expose, $name is stopped (${why:-no reason shown})"

wait_line 40 "e2e restart-share (done|FAILED)" "$log" || true
second="$(expose_pids)"
ok=1
if grep -q "e2e restart-share done" "$log" && [ -n "$second" ] && [ "$second" != "$first" ]; then ok=0; fi
check S2 $ok "Restart in the window started ipvp expose again (pid ${first} -> ${second:-none})"

body=""
for _ in $(seq 1 100); do
  body="$(curl -s -m 5 -x "http://127.0.0.1:$proxy" "http://$name.ipvp/" || true)"
  [ "$body" = "served again after a restart" ] && break
  sleep 0.1
done
ok=1; [ "$body" = "served again after a restart" ] && ok=0
check S3 $ok "through the proxy, $name answers with the local page"

ok=1; if [ "$ok_listed_before" = 0 ] && listed; then ok=0; fi
check S4 $ok "the list of shared services kept web -> $port"

grep -h "TIMING" "$log" | grep -E "shared|stopped|restarted|restart-share" || true
exit "$fail"
