#!/usr/bin/env bash
# scripts/listening-share.sh: the Share form offers a port a program of this Mac
# listens on: its button fills the form with the port and the name it suggests,
# and Share shares it.
# One debug instance runs with its own home folder under a fresh temporary
# directory and its ports moved by +15000, so a real ipvp is not touched.
#
#   P1  the button for a local web server's port, then Share, shares it
#   P0  the button alone shares nothing
#   P2  the shared name answers through the instance's proxy with that server's page
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "listening-share: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a" "$work/x" "$work/www"
chmod 700 "$work/x"
echo "listening on this Mac" > "$work/www/index.html"
pids=()
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || true; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null || true; done
  # IPVP_E2E_KEEP=<dir> keeps the logs (never the home, which holds keys).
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

port=18088
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)
IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=15000 \
  IPVP_DESKTOP_E2E="export $work/x; listen-share $port; wait 60000" "$app" > "$work/a.log" 2>&1 &
pids+=($!)
wait_line 60 "e2e listen-share .* (done|FAILED)" "$work/a.log" || true
grep -E "TIMING listening " "$work/a.log" | sed 's/^.*TIMING //' || true
service="$(sed -n 's/^.*TIMING listen-share name "\([a-z0-9-]*\)".*$/\1/p' "$work/a.log" | head -1)"
ok=1; if grep -Eq "e2e listen-share .* done" "$work/a.log" && [ -n "$service" ]; then ok=0; fi
check P1 $ok "the Share form's button for port $port, then Share, shared it as ${service:-nothing}"
ok=1; if grep -q "TIMING listen-share press alone shared: false" "$work/a.log"; then ok=0; fi
check P0 $ok "the button alone shared nothing"

zone="$(cat "$work/x/zone" 2>/dev/null || true)"
body="$(curl -s -m 10 -x http://127.0.0.1:22380 "http://$service.$zone.ipvp/" || true)"
ok=1; [ "$body" = "listening on this Mac" ] && ok=0
check P2 $ok "$service.<zone> answers through the proxy with the server's page"
exit "$fail"
