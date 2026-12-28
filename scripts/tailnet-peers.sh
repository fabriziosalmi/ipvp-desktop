#!/usr/bin/env bash
# scripts/tailnet-peers.sh <ssh A> <ssh B>: a device that reaches this network only
# over Tailscale, as from a phone hotspot, run on two Macs of one LAN and driven
# from a third machine. Both Macs need Tailscale, a logged-in session, and a
# debug build of this checkout in ~/Documents/git/ipvp-desktop
# (scripts/fetch-ipvp.sh, then cd src-tauri && cargo build).
#
# A runs the bundled ipvp from the command line, with multicast off, and shares a
# web page whose record names first 192.0.2.1 (a documentation address nobody
# answers, as A's LAN address seen from a hotspot) and then A's Tailscale
# address. B runs the app: it joins A's network through Add a device, then saves
# A's Tailscale address in Peers (Settings, Away from this network). Everything
# lives in temporary folders, and the pairing link passes only through pipes.
#
#   H0  before Peers, B does not list A's service: A sends no multicast
#   H1  after Peers is saved, B lists A's service within 30 s
#   H2  Open in B loads A's page through the proxy within 1.5 s of the press
#   H3  nothing of this run is left on either Mac
set -euo pipefail

[ $# = 2 ] || { echo "usage: $0 <ssh host A> <ssh host B>" >&2; exit 2; }
A="$1"
B="$2"
# Expanded by the remote shell, in the home of the ssh user.
# shellcheck disable=SC2088
repo='~/Documents/git/ipvp-desktop'
ipvp="$repo/src-tauri/binaries/ipvp-aarch64-apple-darwin"
app="$repo/src-tauri/target/debug/ipvp-desktop"
up_flags="--mcast=false --ctrl :47357 --dns= --proxy 127.0.0.1:47380 --metrics 127.0.0.1:47358"
offset=32000 # B: ctrl 39357, metrics 39358, proxy 39380
port=18101
page="served by A over the tailnet only"
on() { ssh -o BatchMode=yes "$@"; }

ta="$(on "$A" '/Applications/Tailscale.app/Contents/MacOS/Tailscale ip -4 2>/dev/null || tailscale ip -4' 2>/dev/null | head -1)"
case "$ta" in 100.*) ;; *) echo "tailnet-peers: A has no Tailscale IPv4 address" >&2; exit 1 ;; esac

wA="$(on "$A" mktemp -d)"
wB="$(on "$B" mktemp -d)"
case "$wA$wB" in *..*) exit 1 ;; esac
for w in "$wA" "$wB"; do case "$w" in /var/folders/*|/tmp/*) ;; *) echo "odd temp dir $w" >&2; exit 1 ;; esac; done

# shellcheck disable=SC2329 # run by the EXIT trap
cleanup() {
  on "$B" "if [ -f $wB/app.pid ]; then p=\$(cat $wB/app.pid); kill -TERM \$p 2>/dev/null; \
    for _ in \$(seq 1 100); do kill -0 \$p 2>/dev/null || break; sleep 0.1; done; fi; \
    pkill -TERM -f -- '--net-key $wB/' 2>/dev/null; sleep 1; rm -rf '$wB'" || true
  on "$A" "for p in \$(cat $wA/pids 2>/dev/null); do kill -TERM \$p 2>/dev/null; done; sleep 1; rm -rf '$wA'" || true
}
trap cleanup EXIT

fail=0
check() { # <name> <0|1> <what>
  if [ "$2" = 0 ]; then echo "ok   $1 $3"; else echo "FAIL $1 $3"; fail=1; fi
}
wait_on() { # <host> <seconds> <shell test>
  local n=$(( $2 * 2 ))
  until on "$1" "$3" >/dev/null 2>&1; do n=$((n - 1)); [ "$n" -gt 0 ] || return 1; sleep 0.5; done
}
ms_of() { # <ERE> <log text>: the milliseconds of the first TIMING line that matches
  { grep -E "$1" <<<"$2" || true; } | head -1 | { grep -Eo '[0-9]+ms' || true; } | tail -1 | tr -d ms
}

# --- A: identity and network, the page, ipvp up and ipvp expose
out="$(on "$A" "bash -s" <<EOF
set -u
H=$wA; bin=$ipvp
HOME=\$H \$bin init --private > \$H/init.txt 2>&1
mkdir -p \$H/www; echo '$page' > \$H/www/index.html
nohup python3 -m http.server $port --bind 127.0.0.1 --directory \$H/www < /dev/null > \$H/www.log 2>&1 & echo \$! >> \$H/pids
cd \$H
HOME=\$H nohup \$bin up $up_flags --net-key \$H/.ipvp/mesh.netkey --state \$H/.ipvp/state.bin --hosts \$H/.ipvp/hosts < /dev/null > \$H/up.log 2>&1 & echo \$! >> \$H/pids
sleep 1
HOME=\$H nohup \$bin expose --service web --to 127.0.0.1:$port --listen :47390 --endpoints 192.0.2.1:47390,$ta:47390 --peers 127.0.0.1:47357 --mcast=false --key \$H/.ipvp/root.key --net-key \$H/.ipvp/mesh.netkey < /dev/null > \$H/expose.log 2>&1 & echo \$! >> \$H/pids
sleep 2
echo "ZONE=\$(HOME=\$H \$bin id --json | python3 -c 'import json,sys;print(json.load(sys.stdin)["zone_id"])')"
echo "URI=\$(grep -o 'ipvp-net://[^ ]*' \$H/init.txt)"
rm -f \$H/init.txt
echo "EXPOSING \$(grep -c exposing \$H/expose.log)"
EOF
)"
zone="$(sed -n 's/^ZONE=//p' <<<"$out")"
if [ -z "$zone" ] || ! grep -q '^URI=ipvp-net://' <<<"$out" || ! grep -q '^EXPOSING 1' <<<"$out"; then
  echo "tailnet-peers: A did not start"; grep -v '^URI=' <<<"$out"; exit 1
fi
name="web.$zone"

# --- B: the pairing link and A's zone_id go into B's temporary folder (0600)
sed -n 's/^URI=//p' <<<"$out" | on "$B" "umask 077; mkdir -p $wB/a $wB/home; cat > $wB/a/pairing; echo $zone > $wB/a/zone"
out=""
# The ssh session stays open while the app runs (see two-macs.sh).
on "$B" "cd $wB || exit 1; echo \$\$ > $wB/app.pid; IPVP_DESKTOP_HOME=$wB/home IPVP_DESKTOP_PORT_OFFSET=$offset \
  IPVP_DESKTOP_E2E='join $wB/a; wait 12000; reach off $ta:47357; open-listed $wB/a; wait 600000' \
  exec $app < /dev/null > $wB/b.log 2>&1" &

listed() { on "$B" "curl -s -m 2 http://127.0.0.1:39358/services" | python3 -I -c 'import json,sys
d=json.load(sys.stdin)
print(sum(1 for s in d["services"] if s["name"]==sys.argv[1]))' "$name" 2>/dev/null || echo 0; }

wait_on "$B" 60 "grep -q 'e2e join .* done' $wB/b.log" || { echo "tailnet-peers: B did not join"; on "$B" "grep TIMING $wB/b.log | tail -5"; exit 1; }
sleep 8
n="$(listed)"
ok=1; [ "$n" = 0 ] && ok=0
check H0 $ok "before Peers, 8 s after joining, B lists A's service $n time(s)"

wait_on "$B" 60 "grep -Eq 'e2e open-listed .* (done|FAILED)' $wB/b.log" || true
sleep 3
log="$(on "$B" "grep TIMING $wB/b.log" | sed -E "s/web\.[a-z2-7]{16}/web.<zone>/g; s#$wB#<tmp>#g; s/[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+/<ip>/g")"
saved="$(ms_of '^TIMING e2e reach off [^ ]+ [0-9]+ms' "$log")"
seen="$(ms_of '^TIMING listed web' "$log")"
# open-listed logs "listed" also when its wait runs out: ask B's list as well.
n="$(listed)"
ok=1; [ "$n" -ge 1 ] && [ -n "$saved" ] && [ -n "$seen" ] && [ $((seen - saved)) -lt 30000 ] && ok=0
if [ "$n" -ge 1 ]; then what="B listed A's service $(( ${seen:-0} - ${saved:-0} )) ms after Save in Peers"
else what="B does not list A's service, $(( ${seen:-0} - ${saved:-0} )) ms after Save in Peers"; fi
check H1 $ok "$what"

gets="$(on "$A" "grep -c '\"GET / HTTP' $wA/www.log || true")"
loaded="$(ms_of '^TIMING page-finished web' "$log")"
ok=1; [ "${gets:-0}" -ge 1 ] && [ -n "$loaded" ] && [ "$loaded" -lt 1500 ] && ok=0
check H2 $ok "Open in B: A's page served $gets time(s), loaded ${loaded:-never} ms after the press"

cleanup
trap - EXIT
sleep 1
# [/]var: the pattern does not match the command line of the shell that runs pgrep.
la="$(on "$A" "pgrep -f -- '[/]${wA#/}' | grep -c . || true")"
lb="$(on "$B" "pgrep -f -- '[/]${wB#/}' | grep -c . || true")"
ok=1; [ "$la" = 0 ] && [ "$lb" = 0 ] && ok=0
check H3 $ok "processes of this run left: A $la, B $lb"

echo "--- B, ms since launch"
grep -E 'TIMING (e2e join|e2e reach|listed|reached|page-finished|e2e open-listed)' <<<"$log" | sed 's/^/     /' || true
exit "$fail"
