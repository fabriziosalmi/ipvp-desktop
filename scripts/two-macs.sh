#!/usr/bin/env bash
# scripts/two-macs.sh <ssh A> <ssh B>: the two-device flow on two real Macs in one
# network, driven from a third machine over ssh. Each Mac needs this repository
# at ~/Documents/git/ipvp-desktop with a debug build, and a logged-in session
# (the app opens windows). Each instance gets its own home under a fresh
# temporary folder and ports moved by +50000, so a real ipvp is not touched.
#
#   X1  before B pairs, B's proxy does not reach A's service, and B does not list it
#   X2  B joins A's network through its Join form, lists web.<zone of A> with A's
#       LAN address, and Open in its network list loads A's page
#   X3  A quits and starts again: B reaches the service again, with no step on A
#   X4  once both apps quit, nothing they started runs on either Mac
#
# The pairing link is the test network's key: it goes from A to B through this
# machine's pipes, never to a file here, and both homes are deleted at the end.
set -euo pipefail

[ $# = 2 ] || { echo "usage: $0 <ssh host A> <ssh host B>" >&2; exit 2; }
A="$1"
B="$2"
# Expanded by the remote shell, in the home of the ssh user.
# shellcheck disable=SC2088
repo='~/Documents/git/ipvp-desktop'
app="$repo/src-tauri/target/debug/ipvp-desktop"
port=18090
page="served by A across the network"
on() { ssh -o BatchMode=yes "$@"; }

wA="$(on "$A" mktemp -d)"
wB="$(on "$B" mktemp -d)"
case "$wA$wB" in *..*) exit 1 ;; esac
for w in "$wA" "$wB"; do case "$w" in /var/folders/*|/tmp/*) ;; *) echo "odd temp dir $w" >&2; exit 1 ;; esac; done

# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  for h in "$A:$wA" "$B:$wB"; do
    host="${h%%:*}"
    w="${h#*:}"
    on "$host" "for f in $w/*.pid; do [ -f \"\$f\" ] && kill -TERM \"\$(cat \"\$f\")\" 2>/dev/null; done; sleep 3; rm -rf '$w'" || true
  done
}
trap cleanup EXIT

fail=0
check() { # <name> <0|1> <what>
  if [ "$2" = 0 ]; then echo "ok   $1 $3"; else echo "FAIL $1 $3"; fail=1; fi
}
# The ssh session stays open while the app runs. Started with nohup from a
# session that then closed, two-instances.sh failed T2 and L2 3 runs out of 3 on
# a Mac mini; held open, it passed every run (the cause is not measured).
launch() { # <host> <work> <log> <e2e steps>
  on "$1" "cd $2 || exit 1; echo \$\$ > $2/app.pid; IPVP_DESKTOP_HOME=$2/home IPVP_DESKTOP_PORT_OFFSET=50000 \
    IPVP_DESKTOP_E2E='$4' exec $app < /dev/null > $2/$3.log 2>&1" &
}
wait_on() { # <host> <seconds> <shell test>
  local n=$(( $2 * 2 ))
  until on "$1" "$3" >/dev/null 2>&1; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.5; done
}
requests() { on "$A" "grep -c '\"GET' $wA/www.log || true"; }
listed() { on "$B" "curl -s -m 2 http://127.0.0.1:57358/services" | python3 -I -c 'import json,sys
d=json.load(sys.stdin); n=sys.argv[1]
print(" ".join(e for s in d["services"] if s["name"]==n for e in s["endpoints"]))' "$1"; }

on "$A" "mkdir -p $wA/home $wA/x $wA/www && chmod 700 $wA/x && echo '$page' > $wA/www/index.html"
on "$A" "cd $wA/www || exit 1; nohup python3 -m http.server $port --bind 127.0.0.1 < /dev/null > $wA/www.log 2>&1 & echo \$! > $wA/www.pid"
on "$B" "mkdir -p $wB/home $wB/y && chmod 700 $wB/y"
a_ip="$(on "$A" 'ipconfig getifaddr en0 || ipconfig getifaddr en1')"
b_ip="$(on "$B" 'ipconfig getifaddr en0 || ipconfig getifaddr en1')"
echo "--- A $A ($a_ip), B $B ($b_ip)"

# The processes of this build that run before the test are not its own.
# shellcheck disable=SC2016 # expanded by the remote shell
# ipv[p]: the remote shell's own command line holds the pattern, and must not match it.
pat='$HOME/Documents/git/ipvp-desktop/src-tauri/target/debug/ipv[p]'
procs_a="$(on "$A" "pgrep -f \"$pat\" || true")"
procs_b="$(on "$B" "pgrep -f \"$pat\" || true")"
launch "$A" "$wA" a "share $port; export $wA/x; wait 600000"
launch "$B" "$wB" b "join $wB/y; open-listed $wB/y; wait 600000"
wait_on "$A" 60 "test -s $wA/x/zone" || { on "$A" "cat $wA/a.log"; exit 1; }
wait_on "$B" 60 "curl -sf -m 1 http://127.0.0.1:57358/status" || { on "$B" "cat $wB/b.log"; exit 1; }
zone="$(on "$A" "cat $wA/x/zone")"
name="web.$zone"

code="$(on "$B" "curl -s -o /dev/null -w '%{http_code}' -m 10 -x http://127.0.0.1:57380 http://$name.ipvp/" || true)"
seen="$(listed "$name")"
ok=1; if [ "$code" = 502 ] && [ "$(requests)" = 0 ] && [ -z "$seen" ]; then ok=0; fi
check X1 $ok "before pairing: B's proxy answered $code, A's service logged $(requests) request(s), B lists ${seen:-nothing}"

# Zone first: B's join step starts on the pairing file, its Open step reads the zone.
on "$A" "cat $wA/x/zone" | on "$B" "cat > $wB/y/zone"
on "$A" "cat $wA/x/pairing" | on "$B" "umask 077; cat > $wB/y/pairing.part && mv $wB/y/pairing.part $wB/y/pairing"
wait_on "$B" 90 "grep -Eq 'e2e open-listed .* (done|FAILED)' $wB/b.log" || { on "$B" "cat $wB/b.log"; exit 1; }
seen="$(listed "$name")"
ok=1
if on "$B" "grep -Eq 'e2e open-listed .* done' $wB/b.log" && [ "$(requests)" = 1 ] \
  && [[ " $seen " == *" $a_ip:"* ]]; then ok=0; fi
check X2 $ok "after pairing: B lists $name at $seen, Open loaded it, A's service logged $(requests) request(s)"

on "$A" "kill -TERM \$(cat $wA/app.pid); while kill -0 \$(cat $wA/app.pid) 2>/dev/null; do sleep 0.1; done"
launch "$A" "$wA" a2 "wait 600000"
wait_on "$A" 60 "grep -q 'TIMING restore done=' $wA/a2.log" || { on "$A" "cat $wA/a2.log"; exit 1; }
body=""
t0=$(date +%s)
for _ in $(seq 1 60); do
  body="$(on "$B" "curl -s -m 5 -x http://127.0.0.1:57380 http://$name.ipvp/" || true)"
  [ "$body" = "$page" ] && break
  sleep 0.5
done
ok=1; [ "$body" = "$page" ] && on "$A" "grep -q 'TIMING restored $name ' $wA/a2.log" && ok=0
check X3 $ok "A quit and started again: B got A's page again $(( $(date +%s) - t0 ))s after A logged its restore, A's service logged $(requests) request(s)"

# Quit both apps the normal way; nothing they started may outlive them.
for h in "$A:$wA" "$B:$wB"; do
  on "${h%%:*}" "kill -TERM \$(cat ${h#*:}/app.pid) 2>/dev/null; while kill -0 \$(cat ${h#*:}/app.pid) 2>/dev/null; do sleep 0.1; done"
done
sleep 1
left_a="$(on "$A" "pgrep -f \"$pat\" | grep -v -x -F -f <(echo \"$procs_a\") | grep -c . || true")"
left_b="$(on "$B" "pgrep -f \"$pat\" | grep -v -x -F -f <(echo \"$procs_b\") | grep -c . || true")"
ok=1; [ "$left_a" = 0 ] && [ "$left_b" = 0 ] && ok=0
check X4 $ok "both apps quit: processes of this build left on A $left_a, on B $left_b"

echo "--- A"
on "$A" "grep -h TIMING $wA/a.log $wA/a2.log | grep -E 'ready|shared|restored|restore done'" || true
echo "--- B"
on "$B" "grep -h TIMING $wB/b.log | grep -E 'ready|join .* done|listed|reached|page-finished'" || true
exit "$fail"
