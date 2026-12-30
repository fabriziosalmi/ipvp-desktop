# ipvp-desktop

A macOS menu-bar app for [ipvp](https://github.com/fabriziosalmi/ipvp). It runs the ipvp binary it ships with; the
daemon stays the same headless `ipvp up` that runs without the app.

Status: development, version 0.8.0, with ipvp 0.15.0. `scripts/release-macos.sh` builds a DMG signed with a
Developer ID and notarized by Apple; each release's DMG is on the GitHub Releases page.

## What it does

- **First launch**: creates a private identity (`ipvp init --private`) and starts `ipvp up --mcast`. If an
  `ipvp up` already answers on `127.0.0.1:7358`, the app uses it and starts nothing. The zone_id and net_id it shows
  are the ones the bundled ipvp reports (`ipvp id --json`, 3.7 ms median over 20 calls); the app derives neither.
- **Share a service**: a name and a port of this Mac; the app runs `ipvp expose --service <name> --to
  127.0.0.1:<port>`. Only devices in the same private network reach it. When nothing answers on the port at
  share time, or when Open later finds nothing behind it, the list says so next to the name until the port
  answers again; only such a port is looked at on each poll, so a live service is not connected to.
  Share can be pressed only with a name that is not shared already and a port from 1 to 65535; a name
  already shared is said under the form, and the form is emptied after a share.
- **Listening on this Mac**: under the Share form, a button for each TCP port a program of this Mac listens on
  (from `lsof` and `ps`, 51 ms on the laptop), at most 8, with the program's name and the port. A click fills
  the form with the port and a name made from the program's (`Code Helper` gives `code-helper`) and shares
  nothing: Share does, so a helper port of another app is not shared by one click. Two ports of one program
  get the port in their name (`bun-26688`, `bun-45886`), and so does a name already shared. A port is offered when `127.0.0.1` reaches it, it is below
  49152 (the range macOS hands out to programs that ask for any port), its program is not under `/System`,
  `/usr/libexec` or `/usr/sbin`, and it is not ipvp. A port already shared is left out. The list is read when
  the window loads, when the Share form gets the focus, after a share and with the reload button next to the
  title, not at every poll.
- **Shared services come back**: what is shared when the app quits is shared again at the next launch, under the
  same name. The list is `~/.ipvp/desktop-shares.json` (0600), written for one zone_id: Stop takes a service off
  it, joining another network empties it, and a list written for another identity is not shared. A service that
  cannot start again is taken off the list and named once in the window.
- **A share that stops on its own**: when its `ipvp expose` ends, the share stays in the list, marked stopped
  with the reason (the exit code or the signal, and ipvp's last error line when it exited with an error), next to
  Restart and Stop. Restart starts it again on the port it had; the list the next launch reads keeps it all along.
- **The window** shows the network first, then the Share form; a gear in the header switches to Settings
  (Add a device, Away from this network, Start at login, and the versions of the app and of the bundled ipvp)
  and is hidden there; Back or Escape returns (Escape first cancels the question before a join).
- **The terminal's ipvp** (in Settings): when this Mac has another `ipvp`, the first one on the app's PATH or else
  in `/opt/homebrew/bin` or `/usr/local/bin` (an app opened from the Finder has neither on its PATH), Settings
  shows its `ipvp version` and where it is, next to the bundled one. Another version is shown as a warning, since
  an `ipvp up` started from the terminal is the daemon the app then attaches to; an older Homebrew one comes with
  `brew upgrade fabriziosalmi/ipvp/ipvp`. One that does not answer within 5 s is named as such.
- **The header** shows the zone_id and the net_id, each with a button that copies it, and how many other devices
  of the network share a service; the number of peer addresses that
  answered in the last 2 minutes is in its tooltip. With an ipvp older than 0.10.0 it shows the peer count.
- **In this network**: the services the daemon knows (`GET /services`, ipvp 0.10.0 and later), one group per
  device (the key that publishes them), this Mac first, each with Open and Copy name. What the app shares is
  listed once, under Share from this Mac; a service of this Mac published outside the app (an `ipvp expose` run in
  a terminal) stays here, under This Mac. While no other device shares a service, the list says so and offers
  Add a device, which opens Settings on Show pairing code. Row actions (Open, Copy name,
  Stop sharing, Restart, Rename) are icons, each named in its tooltip and for VoiceOver; a copy shows a check
  mark for 1.5 s in place of its icon. A name from the network
  reaches the page only if the Open form takes it unchanged. An older ipvp gets a line that says the list needs
  0.10.0.
- **Rename a device**: gives another device of the network a name on this Mac, in place of `Device <zone_id>`.
  The name is at most 32 characters, with no control characters; an empty name removes it. Names are kept in
  `~/.ipvp/desktop-devices.json` (0600) and never leave this Mac: the other devices do not see them.
- **Open a service**: Open next to a listed service, or Open by name… in the heading of In this network (a field that shows when pressed and hides again with Escape or once the name opens), opens `<name>.<zone_id>` in a window of the app that goes through the ipvp proxy
  (`127.0.0.1:7380`). No resolver, no system proxy and no admin prompt are needed. Each service window keeps its
  browsing data apart from the app and from other services, cannot call the app's commands (Tauri refuses them
  to remote pages), and follows no link or redirect out of its own `http://<name>.ipvp/`.
  Before the window opens, the app asks the proxy for a tunnel to the name and sends nothing through it. A tunnel
  the device drops at once means nothing answers behind the name, and the app says so instead of showing the
  proxy's `502`; so it does for a name nobody publishes, a device that does not answer and a device of another
  network. The check takes 104-110 ms when the service answers.
- **Add a device** (in Settings): shows the pairing link of this Mac's network as a QR code, or joins the network
  of a link pasted from another device (`ipvp pair`).
- **Away from this network** (in Settings): for devices that also run Tailscale. The switch Publish this Mac's
  Tailscale addresses passes `--tailnet` to each `ipvp expose` (ipvp 0.12.0), so a device of the tailnet reaches
  the share from another network. Peers is a list of the Tailscale addresses of other devices of this network,
  one row each with Remove; the field under it adds one with Add or Enter (an IP address, with a port or without
  one, then 7357; no host names; at most 16), and Save passes them to `ipvp up` as
  `--peers`, so the two find each other without multicast. Save starts the running shares again with the new
  settings, and `ipvp up` first when the peers changed; a share that does not start again stays in the list,
  stopped, with why. New peers are refused while `ipvp up` was started outside the app. The settings are kept in
  `~/.ipvp/desktop-reach.json` (0600) and the next launch starts with them.
- **ipvp up is kept running**: every 2 s the app checks that a daemon answers on its ports. When none does, its
  own `ipvp up` ended or the one started outside the app was stopped, it starts its own again; the shares keep
  running, their `ipvp expose` finds the new daemon by itself and serves again (measured on a Mac mini, 4 runs:
  after a `kill -9` of `ipvp up`, the daemon answered again after 2.0-2.1 s and the share after 2.1-2.2 s). A start that fails is tried again
  every 5 s, and the window says why, with the last line `ipvp up` printed (for a port another program holds).
  Nothing starts `ipvp up` again once the app quits.
- **Start at login** (in Settings): off until its switch is turned on. On, it writes the LaunchAgent
  `~/Library/LaunchAgents/io.github.fabriziosalmi.ipvp-desktop.plist`, which starts the app with `--autostart`:
  the app then opens in the menu bar only, with its window hidden. Off, the file is removed.
- **Menu bar**: a black-on-transparent template icon, which macOS draws in the menu bar's own color. Its menu
  starts with where this Mac stands, in the words of the window's header (`This Mac is on IPVP · 1 other device
  shares services`, `IPVP is not answering`, `Starting IPVP`), and Copy zone ID. Then it lists the services of
  the network under the name of their device, this Mac first, as the window does; an entry opens the service in
  its window, and an error is said in the main window. The menu lists at most 15 services and says how many more
  the window has. Share a local service… and Add a device… open the window on that part of the page; Show IPVP
  and Quit IPVP end the menu. Every 2 seconds the app sets it again if any of it has changed.
- **Quit**: stops every ipvp process the app started, also on SIGTERM, SIGINT or SIGHUP. After a crash, the next
  launch from the same place stops the processes the previous one left behind: a pid is stopped only while its
  command line is the bundled ipvp's exact path.

## Measured

On a MacBook M4 Pro (macOS 26.3), debug build, empty home folder, `python3 -m http.server 18081` already running.
The steps were played through the app's own form and buttons (`IPVP_DESKTOP_E2E=18081`, debug builds only):

| Step | Time |
|---|---|
| Launch to ipvp ready (identity created, daemon answering) | 289 ms |
| Share pressed to `web.<zone_id>` published | 45 ms |
| Open pressed to the page loaded in the service window | 1.48 s (before Open checked the name: about 0.1 s more now) |

The service logged 1 request. The same path with the ipvp CLI took 5 commands, 244 typed characters and 3
terminals, and a browser could not open the name.

Nearly all of the 1.48 s is WebKit starting the navigation of a new window: the window exists 52 ms after Open,
and a plain `http://127.0.0.1:18084/` without any proxy takes 1.51 s to start as well. Through the ipvp proxy,
`curl` gets the page in 13 ms the first time and 2-3 ms after.

### Two devices, on one Mac

`scripts/two-instances.sh` runs two debug instances with their own home folders under a temporary directory and
their ports moved (+10000 and +20000), so nothing touches a real ipvp. A shares a web server; B pastes A's
pairing link into its Join form, confirms, and presses Open on `web.<zone of A>` in its network list. The script
exits 1 when a check fails. Ten runs in a row on the branch of PR #4 (commit `fb162c9`, merged as `92570ef`),
on the laptop, with the bundled ipvp 0.10.0, all passed:

| Check | Result (10 runs) |
|---|---|
| Before pairing, B's proxy reaches A's service | never: `502`, the service logged 0 requests |
| Before pairing, B's daemon lists A's service | never |
| After pairing, B's daemon lists A's service | every run, 53-292 ms after the join |
| After pairing, Open in B's list loads A's service | every run: 1 request from B |
| Join pressed to B's daemon running in A's network | 0.57-0.73 s |
| Open pressed to the check done (the service got no request from it) | 104-110 ms |
| Open pressed to the page loaded in B's window | 1.58-1.82 s (1.48-1.71 s before the check) |
| Default ports 7357, 7358, 7380 bound by the run | never (a real ipvp already on them is not counted) |

Two findings from the first prototype, now covered: a webview without its own data store loaded the service
through the proxy set on another webview of the app, so every service window gets its own store; and an app
stopped with SIGTERM left `ipvp up` running, so the app now handles the signal and records the pids of its
children. A later one: the app stopped reading the output of `ipvp expose` once the share had started, and
expose, which logs a line for each record the network sends it, died of SIGPIPE at its next line (exit status
13, on both shares of the test that found it). A second share, or another device's, was enough to stop it. The
output is now read to the end.

### Two real Macs, one network

`scripts/two-macs.sh <ssh A> <ssh B>` drives the same flow on two Macs over ssh, each with a debug build, a
logged-in session and its own home folder under a temporary directory (ports moved by +50000). A shares a web
server; B joins A's network through its Join form and presses Open in its network list; then A quits and starts
again, with no step on A; last, both apps quit. Ten runs on the branch of PR #9 (commit `a1460ff`), five each
way, on two Mac minis (Apple silicon, macOS 26.4.1) in one LAN, all passed:

| Check | Result (10 runs) |
|---|---|
| Before pairing, B's proxy reaches A's service, or B lists it | never: `502`, the service logged 0 requests |
| After pairing, B lists `web.<zone of A>` | every run, at A's LAN address |
| Open pressed to the check done | 109-113 ms |
| Open pressed to the page loaded in B's window | 208-239 ms |
| A started again: its share published again | every run, 258-318 ms after A's launch |
| A started again: B gets A's page again | every run, 0-1 s after A's share was back |
| Both apps quit: processes of the build left on either Mac | none |

The same ten runs on the branch of PR #6 (commit `89f0bf3`), before the checks of PR #9 existed, gave 110-114 ms,
205-221 ms and 282-315 ms.

`ipvp expose` listens on a new port at each start, so B learns the new endpoint from the record A publishes again.
On the same Mac minis, `two-instances.sh` (6 runs on the branch of PR #9, all passed, no process of the build left after
the apps quit) loaded the page in 198-232 ms, against 1.58-1.82 s on the laptop above; the difference was not
investigated.

Started with `nohup` from an ssh session that then closed, the two-instance flow failed every time (3 runs; in
the 2 whose output was kept, B never listed A's service); with the session held open it passed every run. The cause was not measured, and the
script keeps its sessions open.

### Over Tailscale only, through Peers

`scripts/tailnet-peers.sh <ssh A> <ssh B>` plays the case of a Mac on a phone hotspot, on two Macs of one LAN that
both run Tailscale. A runs the bundled ipvp from the command line with multicast off and shares a web page whose
record names first `192.0.2.1` (a documentation address nobody answers, as A's LAN address seen from a hotspot)
and then A's Tailscale address. B runs a debug build of the app: it joins A's network through its Join form, then
saves A's Tailscale address in Peers (Settings, Away from this network) and presses Open in its network list.
Everything lives in temporary folders, and the pairing link passes only through pipes. Eight runs on `e009243`
with ipvp 0.12.1, on the two Mac minis above, driven from the laptop, all passed:

| Check | Result |
|---|---|
| Before Peers, 8 s after joining, B lists A's service | never (8 runs) |
| Save in Peers to A's service in B's list | 1519-2560 ms (5 runs) |
| Open pressed to the check done | 435-443 ms (6 runs) |
| Open pressed to the page loaded in B's window | 954-956 ms (5 runs) |
| Processes of the run left on either Mac | none (8 runs) |

With Peers left empty in the same script, B never listed A's service and its proxy never reached A's page (H1
and H2 failed, exit code 1). Against the LAN runs above (an older build, `a1460ff`), the check takes 322-334 ms more and the page
715-748 ms more; the share of the dead address (by the code, at most the 200 ms between two dial attempts) and of
Tailscale in that time was not separated. The two Macs reach each other directly over Tailscale: a phone network,
with its delay and Tailscale's relays, is not part of the run.

### Shared services after a restart

`scripts/relaunch.sh` shares a web server from a debug build, quits, starts again, checks the name through the
proxy, presses Stop, and starts once more. Three runs on a Mac mini, and three more on the branch of PR #9, all passed: the quit stopped the share and
kept it on the list, the next launch published it again under the same name (8 and 9 ms after ipvp was ready,
in the run whose timings were kept) and the proxy served the local page, Stop took it off the list, and the
launch after Stop shared nothing.

### A share that stops on its own

`scripts/stopped-share.sh` shares a web server from a debug build, kills its `ipvp expose` with `kill -9` from
outside the app, presses Restart in the window and checks the name through the proxy (S1-S4). On the branch of
PR #12 (commit `fada30b`), one run on the laptop and three on a Mac mini passed: the window showed `ipvp expose was
killed (signal 9)`, Restart started a new `ipvp expose` on the same port, and the proxy served the local page.

### A closed stdout

The app writes its log lines through one macro that drops a write error, and clippy refuses `println!` and
`eprintln!` in the app's code. `println!` panics when stdout is a pipe whose reader has gone, as in a run from a
terminal piped into `head`, and a panic in a WebKit callback aborts the app: a run of the 0.4.1 DMG's binary piped
into `head -1` ended that way. `scripts/closed-stdout.sh` starts a debug build with its stdout a pipe already
closed, shares a web server, opens it and exports the zone_id (C1-C4), and requires the app to still run afterwards.

### Device names

`scripts/device-names.sh` gives another device a name in the window of a second debug instance, quits it,
starts it again and clears the name (N1-N4). On commit `5e2e4ca`, two runs on the laptop and three on a Mac mini
passed. The step that saves waits until the page has asked for two more snapshots, so it has redrawn with the
form open: with a fixed 1.5 s pause instead, the Mac mini saw no redraw, and the check that a redraw leaves the
form alone (B53) passed with the guard removed.

### Start at login

`scripts/login-item.sh` runs a debug build with `HOME` set to a temporary folder, so the LaunchAgent it writes
never reaches this Mac's login items, and presses the box through the page; since PR #9 it also checks that this
Mac's own `~/Library/LaunchAgents` is unchanged (passed on a Mac mini, on the branch of PR #9). Ten runs in a row, all passed:

| Check | Result (10 runs) |
|---|---|
| Started with `--autostart`, the window is on screen | no |
| On: the LaunchAgent passes `plutil -lint` and starts this binary with `--autostart`, `RunAtLoad` true | yes |
| Off: the LaunchAgent is gone | yes |
| Started by hand, the window is on screen | yes |

### Open in the app bundle

macOS applies App Transport Security only to an app inside a bundle, and it refuses plain HTTP to a name that
is not localhost. Every check above drives the bare debug binary, so none of them saw that in the 0.2.0 release
Open showed a blank window: the window was built, and no request left the app. `src-tauri/Info.plist` now
allows plain HTTP for names under `ipvp` only, the leg from the window to ipvp's proxy on 127.0.0.1.
`scripts/bundle-open.sh` builds a debug bundle, which keeps the e2e driver, and presses Open there; the page it
serves fetches an image and runs a script, so the check sees the page read, not only requested. On the laptop,
with the code of 0.2.0 (`ef00bf2`) and then this fix:

| Build | Runs | Page requested | Page script ran |
|---|---|---|---|
| Bare binary: debug, release, release with Tauri's `custom-protocol` | 1 each | every run | every run |
| App bundle, no exception (as released in 0.2.0) | 3 | never | never |
| App bundle, exception for names under `ipvp` | 3 | every run | every run |
| `bundle-open.sh` with the exception turned off | 1 | never | never |

## Build

```bash
scripts/fetch-ipvp.sh                 # the ipvp release pinned in ipvp.lock, hash-checked
cd src-tauri && cargo build && ./target/debug/ipvp-desktop
```

`IPVP_DESKTOP_HOME=<dir>` runs the app on another home folder (its `.ipvp` holds the identity), and
`IPVP_DESKTOP_PORT_OFFSET=<n>` moves all its ports, so a second instance can run beside the first.

## Checks

```bash
(cd src-tauri && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked --lib)
python3 scripts/breaktest.py          # disables each check in turn; its test must fail
(cd src-tauri && cargo build)         # the debug build the scripts below drive
scripts/login-item.sh                 # start at login, end to end, in a temporary HOME
scripts/relaunch.sh                   # shared services after a restart
scripts/stopped-share.sh              # a share whose ipvp expose ends, and Restart
scripts/device-names.sh               # Rename a device, kept after a restart
scripts/tray-menu.sh                  # the menu bar menu: its first line, a service, Copy zone ID, Share…, Add a device…
scripts/listening-share.sh            # a listening port: its button fills the form, Share shares it
scripts/forms.sh                      # Share and Join enabled only when valid, a shared port leaves Listening, a service not shared again is named
scripts/settings-nav.sh               # one way into Settings and one out: the gear, Back and Escape
scripts/own-services.sh               # what the app shares is listed once, under Share; a terminal expose stays in the list; Add a device while alone
scripts/switches.sh                   # the on/off settings are macOS switches named by their rows
scripts/peers-list.sh                 # Peers as a list: Add, Enter, Remove, Save, kept after Settings close
scripts/open-field.sh                 # Open by name: a heading link, a field shown on demand, Escape, kept on an error
scripts/reach.sh                      # Away from this network: --tailnet and --peers, applied and kept after a restart
scripts/closed-stdout.sh              # the app keeps running when its stdout is a pipe without a reader
scripts/daemon-restart.sh             # ipvp up crashed, stopped outside the app, or its port taken: started again
scripts/cli-version.sh                # Settings: the terminal's ipvp next to the bundled one, a warning when older
scripts/two-instances.sh              # two devices on one Mac, and a join that empties the shared services
scripts/bundle-open.sh                # Open in a built app bundle (needs tauri-cli)
python3 scripts/breaktest.py --gui    # also the cases guarded by those scripts (they open windows)
scripts/two-macs.sh <ssh A> <ssh B>   # two real Macs, from a third machine
scripts/tailnet-peers.sh <ssh A> <ssh B>  # B reaches A only over Tailscale, through Peers
```

Over ssh, keep the session open while a script runs (see the two-Mac section).

## Not done yet

- Devices that publish nothing are not counted: the header counts the other devices that share at least one
  service (from `GET /services`). The peer count, in the header's tooltip, is a count of addresses that answered
  in the last 2 minutes, this Mac's own `ipvp expose` processes included, not of devices. `ipvp up` gives the
  app only that count, so counting devices needs a change in ipvp first.
- Two Macs in different networks, behind NAT: not measured. `scripts/tailnet-peers.sh` plays the hotspot case
  on two Macs of one LAN (B knows A only through Peers, A's record names a dead address first). A share published
  by the app with its Tailscale switch on was measured once, by hand: an iPhone on a mobile network, with this
  Mac in its Peers, listed it over Tailscale. Opening it from the phone was not measured.
- The menu bar menu is checked through the code a click on it runs: a script cannot click a menu bar menu
  without the Accessibility and Automation permissions a person grants, so `scripts/tray-menu.sh` does not see
  the menu macOS draws. It checks that Copy zone ID hands the zone_id to the clipboard command through a
  stand-in for `pbcopy`, not the real `pbcopy`.

## License and security

MIT, see [LICENSE](LICENSE). To report a vulnerability, see [SECURITY.md](SECURITY.md).
