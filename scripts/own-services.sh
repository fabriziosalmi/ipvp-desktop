#!/usr/bin/env bash
# scripts/own-services.sh: what this Mac shares from the app is listed once, under
# Share from this Mac, not again in the network list. One debug instance runs with
# its own home folder under a fresh temporary directory and its ports moved by
# +35000, so a real ipvp is not touched.
#
#   O1  web, shared from the app, is under Share and not in the network list
#   O2  the network list says that no other device shares a service
#   O3  term, published by an ipvp expose of this Mac run outside the app, stays in
#       the network list, under This Mac
#   O4  while no other device shares, the list offers Add a device, which opens
#       Settings with the focus on Show pairing code
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
ipvp="$root/src-tauri/binaries/ipvp-aarch64-apple-darwin"
[ -x "$app" ] || { echo "own-services: build first (cd src-tauri && cargo build)" >&2; exit 1; }
[ -x "$ipvp" ] || { echo "own-services: run scripts/fetch-ipvp.sh first" >&2; exit 1; }

offset=35000
work="$(mktemp -d)"
mkdir -p "$work/a" "$work/x" "$work/www"
chmod 700 "$work/x"
echo "own" > "$work/www/index.html"
pids=()
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || true; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null || true; done
  # IPVP_E2E_KEEP=<dir> keeps the logs (never the home, which holds keys).
  if [ -n "${IPVP_E2E_KEEP:-}" ]; then mkdir -p "$IPVP_E2E_KEEP"; cp "$work"/*.log "$IPVP_E2E_KEEP"/ 2>/dev/null || true; fi
  rm -rf "${work:?}"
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
step() { # <tag> <log>: 0 when the expect step tagged <tag> came true
  wait_line 45 "e2e expect '$1'.* (done|FAILED)" "$2" || true
  if grep -Eq "e2e expect '$1'.* done" "$2"; then echo 0; else echo 1; fi
}

port=18098
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)

# The steps wait for the zone file that export writes, so they can name web.<zone>.
el="document.getElementById"
in_net="(n)=>[...document.querySelectorAll('#devices button')].some(b=>b.dataset.name===n)"
o1="'O1'&&window.__z&&$el('shares').textContent.includes('web.'+__z)&&!($in_net)('web.'+__z)"
o2="'O2'&&$el('net-empty').textContent.startsWith('No other device shares a service yet')"
o3="'O3'&&window.__z&&($in_net)('term.'+__z)&&!($in_net)('web.'+__z)&&$el('net-empty').textContent===''\
&&[...document.querySelectorAll('.device-head')].some(h=>h.dataset.zone===__z&&h.textContent.includes('This Mac'))"
o4="'O4'&&!$el('net-add-row').hidden&&($el('net-add').click(),!$el('settings-view').hidden&&document.activeElement.id==='pair-show')"
zone_js="'Z'&&(window.__z=document.querySelector('#subline .mono')?.textContent||'',__z.length===16)"

IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=$offset \
  IPVP_DESKTOP_E2E="export $work/x; expect $zone_js; share $port; expect $o1; expect $o2; expect $o3; expect $o4; wait 60000" \
  "$app" > "$work/a.log" 2>&1 &
pids+=($!)
wait_line 45 "e2e share $port (done|FAILED)" "$work/a.log" || true
check O1 "$(step O1 "$work/a.log")" "web, shared from the app, is under Share and not in the network list"
check O2 "$(step O2 "$work/a.log")" "the network list says that no other device shares a service"

# A service of this Mac that the app does not share: an ipvp expose from a terminal.
"$ipvp" expose --service term --to "127.0.0.1:$port" --mcast=false --key "$work/a/.ipvp/root.key" \
  --net-key "$work/a/.ipvp/mesh.netkey" --peers "127.0.0.1:$((7357 + offset))" > "$work/expose.log" 2>&1 &
pids+=($!)
check O3 "$(step O3 "$work/a.log")" "term, from an ipvp expose outside the app, stays in the network list under This Mac"
check O4 "$(step O4 "$work/a.log")" "with no other device, Add a device opens Settings on Show pairing code"
exit "$fail"
