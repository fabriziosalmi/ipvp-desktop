#!/usr/bin/env bash
# scripts/peers-list.sh: Peers in Settings is a list, one row per device, with Add
# and Remove. One debug instance runs with its own home folder under a fresh
# temporary directory and its ports moved by +37000, so a real ipvp is not
# touched. The peers are documentation addresses (192.0.2.0/24): nothing answers.
#
#   P1  Add puts each address of the field in its own row (a pasted "a, b" gives two)
#       and empties the field
#   P2  Enter in the field adds the address and does not save
#   P3  Remove takes its row out of the list
#   P4  Save keeps the list, in order and with the control port, in desktop-reach.json
#   P5  Settings opened again show the saved list, one row per peer
#   P6  while Settings read the saved values, the peer field, Add and Save take nothing
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "peers-list: build first (cd src-tauri && cargo build)" >&2; exit 1; }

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

el="document.getElementById"
rows="[...document.querySelectorAll('#peer-list li .name')].map(n=>n.textContent).join(' ')"
field="$el('reach-peers')"
# Settings read the saved values first; until then the form takes nothing.
open="($el('settings-view').hidden&&$el('settings-open').click(),true)&&!$el('peer-add').disabled"
enter="new KeyboardEvent('keydown',{key:'Enter',bubbles:true,cancelable:true})"
# Each step starts from the state the one before left; a retried step finds it done.
p1="'P1'&&$open&&(window.__p1||($field.value='192.0.2.10, 192.0.2.11',$el('peer-add').click(),window.__p1=true),\
$rows==='192.0.2.10 192.0.2.11'&&$field.value==='')"
# A script's Enter never submits a form: the step asks that the app cancelled it,
# which is what keeps a real Enter from submitting the form.
p2="'P2'&&(window.__p2!==undefined||($field.value='192.0.2.12',window.__p2=!$field.dispatchEvent($enter)),\
__p2&&$rows==='192.0.2.10 192.0.2.11 192.0.2.12'&&!$el('notice').textContent.startsWith('Saved'))"
p3="'P3'&&(window.__p3||([...document.querySelectorAll('#peer-list li')][1].querySelector('button').click(),window.__p3=true),\
$rows==='192.0.2.10 192.0.2.12')"
p4="'P4'&&(window.__p4||($el('reach-form').requestSubmit(),window.__p4=true),\
$el('notice').textContent.startsWith('Saved')&&$rows==='192.0.2.10:7357 192.0.2.12:7357')"
p5="'P5'&&(window.__p5||($el('settings-back').click(),window.__p5=true),$open&&$rows==='192.0.2.10:7357 192.0.2.12:7357'&&$field.value==='')"
p6="'P6'&&(window.__p6!==undefined||($el('settings-back').click(),$el('settings-open').click(),window.__p6=['reach-peers','peer-add','reach-save'].every(i=>$el(i).disabled)),!$el('peer-add').disabled&&__p6)"

IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=37000 \
  IPVP_DESKTOP_E2E="expect $p1; expect $p2; expect $p3; expect $p4; expect $p5; expect $p6; wait 60000" \
  "$app" > "$work/a.log" 2>&1 &
pids+=($!)
check P1 "$(step P1 "$work/a.log")" "Add puts each address of the field in its own row and empties the field"
saved="$work/a/.ipvp/desktop-reach.json"
before=1; [ -e "$saved" ] || before=0
r=$(step P2 "$work/a.log"); [ "$before" = 0 ] && [ ! -e "$saved" ] || r=1
check P2 "$r" "Enter in the field adds the address and does not save"
check P3 "$(step P3 "$work/a.log")" "Remove takes its row out of the list"
r=$(step P4 "$work/a.log")
python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1]))
sys.exit(0 if d.get("peers")==["192.0.2.10:7357","192.0.2.12:7357"] else 1)' "$saved" 2>/dev/null || r=1
check P4 "$r" "Save keeps 192.0.2.10:7357 and 192.0.2.12:7357, in order, in desktop-reach.json"
check P5 "$(step P5 "$work/a.log")" "Settings opened again show the saved list"
check P6 "$(step P6 "$work/a.log")" "while Settings read the saved values, the peer field, Add and Save take nothing"
exit "$fail"
