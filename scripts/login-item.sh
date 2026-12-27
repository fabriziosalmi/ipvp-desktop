#!/usr/bin/env bash
# scripts/login-item.sh: "Start IPVP at login", checked end to end on a debug
# build without touching this Mac's login items. The app runs with HOME set to a
# fresh temporary folder, so the LaunchAgent it writes lands there, and its ports
# are moved by +30000.
#
#   L1  started with --autostart (as launchd starts it), the window stays hidden
#   L2  ticking the box writes a valid LaunchAgent that starts this binary with
#       --autostart at login
#   L3  unticking it removes the LaunchAgent
#   L4  started by hand, the window is on screen
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
[ -x "$app" ] || { echo "login-item: build first (cd src-tauri && cargo build)" >&2; exit 1; }
label="io.github.fabriziosalmi.ipvp-desktop"

work="$(mktemp -d)"
mkdir -p "$work/home" "$work/ipvp"
pid=""
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  [ -n "$pid" ] && kill -TERM "$pid" 2>/dev/null || true
  [ -n "$pid" ] && wait "$pid" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

fail=0
check() { # <name> <0|1> <what>
  if [ "$2" = 0 ]; then echo "ok   $1 $3"; else echo "FAIL $1 $3"; fail=1; fi
}
wait_step() { # <seconds> <step> <log>: until the step has ended, either way
  local n=$(( $1 * 10 ))
  until grep -Eq "e2e $2 (done|FAILED)" "$3" 2>/dev/null; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.1; done
}
launch() { # <log> <e2e steps> [args...]
  local log="$1" steps="$2"; shift 2
  HOME="$work/home" IPVP_DESKTOP_HOME="$work/ipvp" IPVP_DESKTOP_PORT_OFFSET=30000 \
    IPVP_DESKTOP_E2E="$steps" "$app" "$@" > "$log" 2>&1 &
  pid=$!
}
stop() {
  kill -TERM "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  pid=""
}

# This Mac's own login items, before the run: the run must not change them.
real_agents() { ls -la "$HOME/Library/LaunchAgents" 2>/dev/null || true; }
agents_before="$(real_agents)"

plist="$work/home/Library/LaunchAgents/$label.plist"
launch "$work/a.log" "hidden; login-item on; wait 1500; login-item off; wait 60000" --autostart
wait_step 60 "hidden" "$work/a.log" || { cat "$work/a.log"; exit 1; }
ok=1; if grep -q "e2e hidden done" "$work/a.log"; then ok=0; fi
check L1 $ok "started with --autostart, the window is hidden"

wait_step 40 "login-item on" "$work/a.log" || { cat "$work/a.log"; exit 1; }
ok=1
if grep -q "e2e login-item on done" "$work/a.log" && plutil -lint "$plist" >/dev/null \
  && [ "$(plutil -extract Label raw "$plist")" = "$label" ] \
  && [ "$(plutil -extract ProgramArguments.0 raw "$plist")" = "$app" ] \
  && [ "$(plutil -extract ProgramArguments.1 raw "$plist")" = "--autostart" ] \
  && [ "$(plutil -extract RunAtLoad raw "$plist")" = "true" ]; then ok=0; fi
check L2 $ok "ticked, $(basename "$plist") starts $(basename "$app") --autostart at login"

wait_step 40 "login-item off" "$work/a.log" || { cat "$work/a.log"; exit 1; }
ok=1
if grep -q "e2e login-item off done" "$work/a.log" && [ ! -e "$plist" ]; then ok=0; fi
check L3 $ok "unticked, the LaunchAgent is gone"
stop

launch "$work/b.log" "hidden"
wait_step 60 "hidden" "$work/b.log" || { cat "$work/b.log"; exit 1; }
ok=1; if grep -q "e2e hidden FAILED" "$work/b.log"; then ok=0; fi
check L4 $ok "started by hand, the window is on screen"
stop

ok=1; [ "$(real_agents)" = "$agents_before" ] && ok=0
check L5 $ok "this Mac's own ~/Library/LaunchAgents is unchanged"

exit "$fail"
