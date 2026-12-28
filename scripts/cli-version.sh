#!/usr/bin/env bash
# scripts/cli-version.sh: Settings shows the ipvp a terminal runs next to the one
# the app bundles, and warns when their versions differ. A debug build runs with a
# fake ipvp first on its PATH, its own home folder under a fresh temporary
# directory and its ports moved by +47000, so a real ipvp on this Mac is not touched.
#
#   V1  a Homebrew ipvp older than the app's: Settings says so, in the warning
#       colour, with where it is and the brew command that upgrades it
#   V2  an ipvp of the app's version: Settings says it is the app's version, muted,
#       with where it is
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/src-tauri/target/debug/ipvp-desktop"
ipvp="$root/src-tauri/binaries/ipvp-aarch64-apple-darwin"
[ -x "$app" ] || { echo "cli-version: build first (cd src-tauri && cargo build)" >&2; exit 1; }

work="$(mktemp -d)"
pid=""
# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  if [ -n "$pid" ]; then kill -TERM "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  if [ -n "${IPVP_E2E_KEEP:-}" ]; then mkdir -p "$IPVP_E2E_KEEP"; cp "$work"/*.log "$IPVP_E2E_KEEP"/ 2>/dev/null || true; fi
  pkill -TERM -f -- "--net-key $work/" 2>/dev/null || true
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
fake() { # <folder> <version line>: an ipvp there that prints the line for "ipvp version"
  mkdir -p "$1"
  # shellcheck disable=SC2016 # $1 is the fake's own argument
  printf '#!/bin/sh\n[ "$1" = version ] && echo "%s"\n' "$2" > "$1/ipvp"
  chmod 755 "$1/ipvp"
}
run() { # <name> <PATH folder> <js>: the app with that folder first on its PATH, until <js> holds
  mkdir -p "$work/$1"
  PATH="$2:$PATH" IPVP_DESKTOP_HOME="$work/$1" IPVP_DESKTOP_PORT_OFFSET=47000 \
    IPVP_DESKTOP_E2E="expect $3; wait 60000" "$app" > "$work/$1.log" 2>&1 &
  pid=$!
  wait_line 60 "e2e expect .* (done|FAILED)" "$work/$1.log" || true
  local rc=0
  grep -Eq "e2e expect .* done" "$work/$1.log" || rc=1
  kill -TERM "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; pid=""
  return "$rc"
}
line='document.getElementById("cli-version")'

# V1: as Homebrew installs it, a link in bin to the Cellar.
fake "$work/Cellar/ipvp/0.0.1/bin" "ipvp 0.0.1 (fake)"
mkdir -p "$work/bin"
ln -s "$work/Cellar/ipvp/0.0.1/bin/ipvp" "$work/bin/ipvp"
ok=1
run old "$work/bin" "(showSettings(true), !$line.hidden && $line.classList.contains(\"warn\") && $line.textContent.includes(\"ipvp 0.0.1 (fake) at $work/bin/ipvp, older than the app\") && $line.textContent.includes(\"brew upgrade fabriziosalmi/ipvp/ipvp\"))" && ok=0
check V1 $ok "an older Homebrew ipvp: $(grep -Eo -- '-> (true|false)' "$work/old.log" | tail -1)"

# V2: the app's own version.
same="$("$ipvp" version | head -1)"
fake "$work/same" "$same"
ok=1
run same "$work/same" "(showSettings(true), !$line.hidden && $line.classList.contains(\"muted\") && $line.textContent.includes(\"$same at $work/same/ipvp, the app's version\"))" && ok=0
check V2 $ok "an ipvp of the app's version ($same): $(grep -Eo -- '-> (true|false)' "$work/same.log" | tail -1)"
exit "$fail"
