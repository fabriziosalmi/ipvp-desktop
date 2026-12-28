#!/usr/bin/env bash
# scripts/daemon-restart.sh: when ipvp up stops answering, the app starts it again
# while its shares keep running. A debug build runs with its own home folder under a
# fresh temporary directory and its ports moved by +39000, so a real ipvp on this
# Mac is not touched.
#
#   D3  the control port held by another program: the window says why ipvp up did
#       not start again, and the app tries at most 3 times in 12 s
#   D4  the port free again: ipvp up answers again within 8 s, the share too
#   D1  the app's own ipvp up killed (kill -9, as a crash): a new one answers within 6 s
#   D2  the share answers again through the proxy within 15 s, served by the same
#       ipvp expose it started with: through D3, D4 and D1 it was never interrupted
#   D5  an ipvp up started outside the app, used by it, then stopped: the app's own
#       one answers within 6 s and the share answers again
#   D6  the app quit: no process of this run is left 5 s later
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
ipvp="$root/src-tauri/binaries/ipvp-aarch64-apple-darwin"
[ -x "$app" ] || { echo "daemon-restart: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/www"
page="served again after ipvp up came back"
echo "$page" > "$work/www/index.html"
ctrl=46357 metrics=46358 proxy=46380 dns=44354 port=18103
pid=""
www=""
holder=""
outside=""
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in $holder $outside; do kill -TERM "$p" 2>/dev/null || true; done
  if [ -n "$pid" ]; then
    kill -TERM "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  pkill -TERM -f -- "--net-key $work/" 2>/dev/null || true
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
now() { python3 -c 'import time; print(time.time())'; }
since() { python3 -c "import time; print(f'{time.time() - $1:.1f}')"; }
up_pid() { pgrep -f -- "up .*--net-key $work/" | head -1 || true; }
expose_pid() { pgrep -f -- "expose --service web --to 127.0.0.1:$port --net-key $work/" | head -1 || true; }
answers() { curl -s -m 1 -o /dev/null "http://127.0.0.1:$metrics/status"; }
wait_answers() { # <seconds>: until /status answers
  local n=$(( $1 * 10 ))
  until answers; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.1; done
}
served() { [ "$(curl -s -m 2 -x "http://127.0.0.1:$proxy" "http://$name.ipvp/" || true)" = "$page" ]; }
wait_served() { # <seconds>
  local n=$(( $1 * 10 ))
  until served; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.1; done
}
launch() { # <log> <e2e steps>
  IPVP_DESKTOP_HOME="$work" IPVP_DESKTOP_PORT_OFFSET=39000 IPVP_DESKTOP_E2E="$2" "$app" > "$1" 2>&1 &
  pid=$!
}
quit_app() {
  kill -TERM "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  pid=""
}

(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
www=$!

# --- the app's own daemon
log="$work/app.log"
launch "$log" "share $port; expect document.getElementById(\"subline\").textContent.includes(\"did not start again\"); wait 600000"
wait_line 60 "e2e share $port (done|FAILED)" "$log" || { cat "$log"; exit 1; }
name="$(grep -Eo 'TIMING shared web\.[a-z2-7]{16}' "$log" | head -1 | cut -d' ' -f3)"
wait_served 15 || { echo "daemon-restart: $name never served"; exit 1; }
shared_by="$(expose_pid)"
started() { grep -c "TIMING daemon started again" "$log" || true; }

# D3: kill it and take its port on every address before the app's next check.
for _ in 1 2 3 4 5; do
  kill -KILL "$(up_pid)" 2>/dev/null || true
  python3 -I -c 'import socket,sys,time
s=socket.socket(socket.AF_INET6,socket.SOCK_DGRAM)
s.setsockopt(socket.IPPROTO_IPV6,socket.IPV6_V6ONLY,0)
s.bind(("::",int(sys.argv[1]))); print("held",flush=True); time.sleep(600)' "$ctrl" > "$work/holder.log" 2>&1 &
  holder=$!
  sleep 0.5
  grep -q held "$work/holder.log" && break
  kill "$holder" 2>/dev/null || true; holder=""
done
[ -n "$holder" ] || { echo "daemon-restart: could not take the control port"; exit 1; }
before="$(grep -c 'daemon not started again' "$log" || true)"
sleep 12
tries=$(( $(grep -c 'daemon not started again' "$log" || true) - before ))
shown=1; wait_line 20 'e2e expect .* done' "$log" && shown=0
ok=1; [ "$shown" = 0 ] && [ "$tries" -ge 1 ] && [ "$tries" -le 3 ] && ok=0
check D3 $ok "port held by another program: $tries start(s) in 12 s, the window says why: $([ $shown = 0 ] && echo yes || echo no)"
grep -m1 -Eo 'daemon not started again: .{0,70}' "$log" | sed 's/^/     /' || true

# D4: the port free again.
n0="$(started)"
kill -TERM "$holder"; wait "$holder" 2>/dev/null || true; holder=""
t0="$(now)"
ok=1; wait_answers 8 && wait_served 15 && ok=0
check D4 $ok "port free again: ipvp up and the share answer again after $(since "$t0") s"
# /status answers a little before the app's start returns: a kill in between would
# test a crash during the start, not after it.
n=100; until [ "$(started)" -gt "$n0" ]; do n=$((n - 1)); [ "$n" -gt 0 ] || break; sleep 0.1; done

# D1, D2: a crash of the app's own ipvp up.
old="$(up_pid)"
kill -KILL "$old"
t0="$(now)"
ok=1; wait_answers 6 && [ "$(up_pid)" != "$old" ] && ok=0
check D1 $ok "after a kill -9 of its ipvp up, a new one answered after $(since "$t0") s"
ok=1; wait_served 15 && [ -n "$shared_by" ] && [ "$(expose_pid)" = "$shared_by" ] && ok=0
check D2 $ok "the share answered again through the proxy after $(since "$t0") s, ipvp expose pid ${shared_by:-none} -> $(expose_pid)"
grep -Eo 'TIMING daemon (started|not started) again.{0,60}' "$log" | tail -2 | sed 's/^/     /' || true
quit_app

# --- an ipvp up started outside the app
HOME="$work" "$ipvp" up --mcast --ctrl ":$ctrl" --dns "127.0.0.1:$dns" --proxy "127.0.0.1:$proxy" \
  --metrics "127.0.0.1:$metrics" --net-key "$work/.ipvp/mesh.netkey" --state "$work/.ipvp/state.bin" \
  < /dev/null > "$work/outside.log" 2>&1 &
outside=$!
wait_answers 10 || { echo "daemon-restart: the outside ipvp up never answered"; exit 1; }
log2="$work/app2.log"
launch "$log2" "wait 600000"
wait_line 60 "TIMING restore done=1" "$log2" || { cat "$log2"; exit 1; }
wait_served 15 || { echo "daemon-restart: $name not served through the outside daemon"; exit 1; }
kill -TERM "$outside"; wait "$outside" 2>/dev/null || true; outside=""
t0="$(now)"
ok=1; wait_answers 6 && [ -n "$(up_pid)" ] && wait_served 15 && ok=0
check D5 $ok "outside ipvp up stopped: the app's own answered and the share came back after $(since "$t0") s"

quit_app
sleep 5
left="$(pgrep -f -- "$work/" | grep -c . || true)"
ok=1; [ "$left" = 0 ] && ok=0
check D6 $ok "the app quit: processes of this run left 5 s later: $left"
exit "$fail"
