#!/usr/bin/env bash
# scripts/switches.sh: the settings that are on or off are macOS switches. One
# debug instance runs with its own home folder under a fresh temporary directory
# and its ports moved by +36000, so a real ipvp is not touched.
#
#   W1  Publish this Mac's Tailscale addresses and Start IPVP at login are switches
#       (WebKit's switch control), each named by the text of its row
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "switches: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a"
pids=()
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || true; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null || true; done
  if [ -n "${IPVP_E2E_KEEP:-}" ]; then mkdir -p "$IPVP_E2E_KEEP"; cp "$work"/*.log "$IPVP_E2E_KEEP"/ 2>/dev/null || true; fi
  rm -rf "${work:?}"
}
trap cleanup EXIT

wait_line() { # <seconds> <ERE> <log>
  local n=$(( $1 * 10 ))
  until grep -Eq "$2" "$3" 2>/dev/null; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.1; done
}

# A switch: the input has WebKit's switch property set, and its label names it.
el="document.getElementById"
sw="(i,t)=>i.type==='checkbox'&&i.switch===true&&i.labels[0].textContent.trim()===t"
w1="'W1'&&($sw)($el('reach-tailnet'),\"Publish this Mac's Tailscale addresses with each share\")&&($sw)($el('login-item'),'Start IPVP at login, in the menu bar')"

IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=36000 \
  IPVP_DESKTOP_E2E="expect $w1; wait 60000" "$app" > "$work/a.log" 2>&1 &
pids+=($!)
wait_line 45 "e2e expect 'W1'.* (done|FAILED)" "$work/a.log" || true
if grep -Eq "e2e expect 'W1'.* done" "$work/a.log"; then
  echo "ok   W1 the two on/off settings are switches named by their rows"; exit 0
fi
echo "FAIL W1 the two on/off settings are switches named by their rows"; exit 1
