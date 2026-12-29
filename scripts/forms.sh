#!/usr/bin/env bash
# scripts/forms.sh: the Share and Join forms, the Listening buttons of shared
# ports, and the window's word on a service it could not share again.
# One debug instance runs with its own home folder under a fresh temporary
# directory and its ports moved by +32000, so a real ipvp is not touched.
#
#   S1  Share cannot be pressed while the form is empty
#   J1  Join can be pressed only with a well-formed pairing link
#   L0  a port a program listens on has its button under the Share form
#   S2  after a share the form is empty and Share cannot be pressed
#   L1  the button of that port is gone once it is shared
#   S3  a name already shared is said under the form, and Share cannot be pressed
#   S4  a port outside 1 to 65535 is said under the form, and Share cannot be pressed
#   S5  a free name and a valid port can be shared
#   R1  at the next launch the window names the saved service it could not share again
#   R2  and shares again the one it could
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "forms: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a" "$work/x" "$work/www"
chmod 700 "$work/x"
echo "forms" > "$work/www/index.html"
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
# The result of the expect step tagged <tag>: 0 when it came true.
step() { # <tag> <log>
  wait_line 45 "e2e expect '$1'.* (done|FAILED)" "$2" || true
  if grep -Eq "e2e expect '$1'.* done" "$2"; then echo 0; else echo 1; fi
}

port=18097
(cd "$work/www" && exec python3 -m http.server "$port" --bind 127.0.0.1) > "$work/www.log" 2>&1 &
pids+=($!)

# Each check is one expression of the page; a step must not contain ';'.
el="document.getElementById"
input="new Event('input')"
s1="'S1'&&$el('share-submit').disabled"
j1="'J1'&&(window.__j=$el('join-uri'),__j.value='ipvp-net://short',__j.dispatchEvent($input),window.__a=$el('join-submit').disabled,\
__j.value='ipvp-net://'+'A'.repeat(43),__j.dispatchEvent($input),window.__b=!$el('join-submit').disabled,\
__j.value='',__j.dispatchEvent($input),__a&&__b&&$el('join-submit').disabled)"
l0="'L0'&&($el('share-name').focus(),document.querySelector('#listening button[data-port=\"$port\"]')!==null)"
s2="'S2'&&$el('share-name').value===''&&$el('share-port').value===''&&$el('share-submit').disabled"
l1="'L1'&&($el('share-name').focus(),document.querySelectorAll('#shares li').length===1&&document.querySelector('#listening button[data-port=\"$port\"]')===null)"
fill() { # <tag> <name> <port> <condition>
  echo "'$1'&&($el('share-name').value='$2',$el('share-name').dispatchEvent($input),\
$el('share-port').value='$3',$el('share-port').dispatchEvent($input),$4)"
}
s3="$(fill S3 web 3001 "!$el('share-hint').hidden&&$el('share-hint').textContent.includes('shared already')&&$el('share-submit').disabled")"
s4="$(fill S4 other 70000 "!$el('share-hint').hidden&&$el('share-hint').textContent.includes('1 to 65535')&&$el('share-submit').disabled")"
s5="$(fill S5 other 3001 "$el('share-hint').hidden&&!$el('share-submit').disabled")"
clear="'C'&&($el('share-name').value='',$el('share-port').value='',$el('share-name').dispatchEvent($input),true)"

IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=32000 \
  IPVP_DESKTOP_E2E="export $work/x; expect $s1; expect $j1; expect $l0; share $port; expect $s2; expect $l1; expect $s3; expect $s4; expect $s5; expect $clear; wait 60000" \
  "$app" > "$work/a.log" 2>&1 &
pids+=($!)
for t in S1 J1 L0; do
  case $t in
    S1) what="Share cannot be pressed while the form is empty" ;;
    J1) what="Join is pressed only with a well-formed pairing link" ;;
    L0) what="port $port has its Listening button" ;;
  esac
  check "$t" "$(step "$t" "$work/a.log")" "$what"
done
wait_line 45 "e2e share $port (done|FAILED)" "$work/a.log" || true
ok=1; grep -Eq "e2e share $port done" "$work/a.log" && ok=0
check S0 $ok "port $port shared as web"
check S2 "$(step S2 "$work/a.log")" "after the share the form is empty and Share cannot be pressed"
check L1 "$(step L1 "$work/a.log")" "the Listening button of port $port is gone once it is shared"
check S3 "$(step S3 "$work/a.log")" "a name already shared is said under the form"
check S4 "$(step S4 "$work/a.log")" "a port outside 1 to 65535 is said under the form"
check S5 "$(step S5 "$work/a.log")" "a free name and a valid port can be shared"
step C "$work/a.log" >/dev/null

# Quit, add a saved entry the app cannot share again, and launch once more.
kill -TERM "${pids[1]}" 2>/dev/null || true
wait "${pids[1]}" 2>/dev/null || true
saved="$work/a/.ipvp/desktop-shares.json"
python3 -I - "$saved" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["shares"]["--to"] = 3002
json.dump(d, open(p, "w"))
PY
r1="'R1'&&$el('notice').textContent.includes('was not shared again')&&$el('notice').textContent.includes('--to')"
r2="'R2'&&document.querySelectorAll('#shares li').length===1&&$el('shares').textContent.includes('web.')"
IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=32000 \
  IPVP_DESKTOP_E2E="expect $r1; expect $r2; wait 60000" "$app" > "$work/b.log" 2>&1 &
pids+=($!)
check R1 "$(step R1 "$work/b.log")" "the window names the saved service it could not share again"
check R2 "$(step R2 "$work/b.log")" "and shares web again"
grep -E "TIMING expect " "$work/a.log" "$work/b.log" | sed 's/^.*TIMING expect .*-> /expect -> /' | sort | uniq -c || true
exit "$fail"
