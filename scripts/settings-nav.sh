#!/usr/bin/env bash
# scripts/settings-nav.sh: one way in and one way out of Settings. One debug
# instance runs with its own home folder under a fresh temporary directory and
# its ports moved by +34000, so a real ipvp is not touched.
#
#   N1  the gear opens Settings, is hidden while they are shown, and Back has the focus
#   N2  Back closes Settings, the gear is shown again and has the focus
#   N3  Escape in Settings closes them
#   N4  Escape while the join question is asked cancels the question and stays in Settings
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "settings-nav: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
mkdir -p "$work/a" "$work/x"
chmod 700 "$work/x"
pids=()
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || true; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null || true; done
  # IPVP_E2E_KEEP=<dir> keeps the log (never the home, which holds keys).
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

# Each check is one expression of the page; a step must not contain ';'.
el="document.getElementById"
esc="new KeyboardEvent('keydown',{key:'Escape',bubbles:true})"
shown="!$el('settings-view').hidden&&$el('main-view').hidden"
closed="$el('settings-view').hidden&&!$el('main-view').hidden&&!$el('settings-open').hidden&&document.activeElement.id==='settings-open'"
n1="'N1'&&($el('settings-open').click(),$shown&&$el('settings-open').hidden&&document.activeElement.id==='settings-back')"
n2="'N2'&&($el('settings-back').click(),$closed)"
n3="'N3'&&($el('settings-open').click(),$el('reach-peers').focus(),$el('reach-peers').dispatchEvent($esc),$closed)"
n4="'N4'&&($el('settings-open').click(),window.__j=$el('join-uri'),__j.value='ipvp-net://'+'A'.repeat(43),\
__j.dispatchEvent(new Event('input')),$el('join-form').requestSubmit(),window.__q=!$el('join-confirm').hidden,\
$el('join-yes').dispatchEvent($esc),__q&&$el('join-confirm').hidden&&$shown)"

IPVP_DESKTOP_HOME="$work/a" IPVP_DESKTOP_PORT_OFFSET=34000 \
  IPVP_DESKTOP_E2E="export $work/x; expect $n1; expect $n2; expect $n3; expect $n4; wait 60000" \
  "$app" > "$work/a.log" 2>&1 &
pids+=($!)
check N1 "$(step N1 "$work/a.log")" "the gear opens Settings, is hidden there, and Back has the focus"
check N2 "$(step N2 "$work/a.log")" "Back closes Settings and the gear has the focus again"
check N3 "$(step N3 "$work/a.log")" "Escape in Settings closes them"
check N4 "$(step N4 "$work/a.log")" "Escape cancels the join question and stays in Settings"
exit "$fail"
