#!/usr/bin/env bash
# scripts/open-field.sh: Open by name is a link in the heading of In this network,
# and its field shows only when it is wanted. One debug instance runs with its own
# home folder under a fresh temporary directory and its ports moved by +38000, so a
# real ipvp is not touched.
#
#   F1  at launch the field is hidden and the link is shown
#   F2  the link shows the field, with the focus in it, and hides itself
#   F3  Escape in the field hides it again and gives the focus back to the link
#   F4  a name that does not open leaves the field, and the name, on screen
#   F5  a name that opens loads its page and the field goes away
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "open-field: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a" "$work/x" "$work/www"
chmod 700 "$work/x"
echo "open-field" > "$work/www/index.html"
pids=()
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || true; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null || true; done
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

port=18099
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)

el="document.getElementById"
esc="new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true})"
hidden_state="$el('open-form').hidden&&!$el('open-toggle').hidden&&$el('open-toggle').getAttribute('aria-expanded')==='false'"
f1="'F1'&&$hidden_state"
f2="'F2'&&($el('open-toggle').click(),!$el('open-form').hidden&&$el('open-toggle').hidden&&document.activeElement.id==='open-name')"
f3="'F3'&&($el('open-name').dispatchEvent($esc),$hidden_state&&document.activeElement.id==='open-toggle')"
f4="'F4'&&(window.__f4||($el('open-toggle').click(),$el('open-name').value='nope.aaaaaaaaaaaaaaaa',$el('open-form').requestSubmit(),window.__f4=true),\
$el('notice').classList.contains('bad')&&!$el('open-form').hidden&&$el('open-name').value==='nope.aaaaaaaaaaaaaaaa')"
f5="'F5'&&$hidden_state&&$el('open-name').value===''&&!$el('notice').classList.contains('bad')"

IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=38000 \
  IPVP_DESKTOP_E2E="expect $f1; expect $f2; expect $f3; expect $f4; share $port; export $work/x; open $work/x; expect $f5; wait 60000" \
  "$app" > "$work/a.log" 2>&1 &
pids+=($!)
check F1 "$(step F1 "$work/a.log")" "at launch the field is hidden and the link is shown"
check F2 "$(step F2 "$work/a.log")" "the link shows the field, with the focus in it"
check F3 "$(step F3 "$work/a.log")" "Escape hides the field and gives the focus back to the link"
check F4 "$(step F4 "$work/a.log")" "a name that does not open leaves the field and the name on screen"
r=$(step F5 "$work/a.log")
wait_line 30 "page-finished" "$work/a.log" || r=1
check F5 "$r" "a name that opens loads its page and the field goes away"
exit "$fail"
