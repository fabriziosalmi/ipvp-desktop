#!/usr/bin/env bash
# scripts/closed-stdout.sh: the app keeps running when its stdout is a pipe whose
# reader has gone, as in a run from a terminal piped into `head`. A print macro
# panics on that write, and a panic in a WebKit callback aborts the app. A debug
# build runs with its own home folder under a fresh temporary directory and its
# ports moved by +43000, so a real ipvp on this Mac is not touched. The steps
# print their TIMING lines into the closed pipe, so each check reads what a step
# leaves behind instead.
#
#   C1  share: the list of shared services holds web -> port
#   C2  open-share: the window loaded the page through the proxy
#   C3  export: the plan ran to its last step and wrote this Mac's zone_id
#   C4  the app still runs after the plan, and nothing panicked
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "closed-stdout: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/ipvp" "$work/www" "$work/out"
echo "served with a closed stdout" > "$work/www/index.html"
list="$work/ipvp/.ipvp/desktop-shares.json"
port=18091
pid=""
www=""
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  if [ -n "$pid" ]; then
    # The app is not a child of this shell, so `wait` cannot see it end.
    kill -TERM "$pid" 2>/dev/null || true
    for _ in $(seq 1 100); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
    kill -KILL "$pid" 2>/dev/null || true
  fi
  # An app that aborted leaves its ipvp processes behind: those of this run use
  # the net key under $work.
  pkill -TERM -f -- "--net-key $work/" 2>/dev/null || true
  [ -n "$www" ] && kill -TERM "$www" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

fail=0
check() { # <name> <0|1> <what>
  if [ "$2" = 0 ]; then echo "ok   $1 $3"; else echo "FAIL $1 $3"; fail=1; fi
}
alive() { kill -0 "$pid" 2>/dev/null; }
listed() { python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1])); s=d["shares"]
sys.exit(0 if s.get("web")==int(sys.argv[2]) else 1)' "$list" "$port" 2>/dev/null; }

(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
www=$!

# The read end of the pipe is closed before the app starts, so its first line
# already meets a pipe without a reader. stderr goes to a file, for a panic.
pid="$(IPVP_DESKTOP_HOME="$work/ipvp" IPVP_DESKTOP_PORT_OFFSET=43000 \
  IPVP_DESKTOP_E2E="share $port; open-share; wait 1500; export $work/out; wait 60000" \
  python3 -I -c 'import os,subprocess,sys
r, w = os.pipe()
os.close(r)
with open(sys.argv[1], "wb") as err:
    p = subprocess.Popen(sys.argv[2:], stdin=subprocess.DEVNULL, stdout=w, stderr=err)
print(p.pid)' "$work/stderr.log" "$app")"

n=600
until [ -s "$work/out/zone" ] || ! alive; do n=$((n - 1)); [ "$n" -gt 0 ] || break; sleep 0.1; done

ok=1; listed && ok=0
check C1 $ok "share: the list of shared services holds web -> $port"
ok=1; grep -q '"GET / HTTP' "$work/www.log" && ok=0
check C2 $ok "open-share: the window loaded the page through the proxy"
ok=1; [ -s "$work/out/zone" ] && ok=0
check C3 $ok "export: the plan ran to its last step"
sleep 2
ok=1; if alive && ! grep -q 'panicked' "$work/stderr.log"; then ok=0; fi
check C4 $ok "the app still runs with its stdout a closed pipe"
grep -m3 -E 'panicked|abort' "$work/stderr.log" | sed 's/^/     /' || true
exit "$fail"
