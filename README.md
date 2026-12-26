# ipvp-desktop

A macOS menu-bar app for [ipvp](https://github.com/fabriziosalmi/ipvp). It runs the ipvp binary it ships with; the
daemon stays the same headless `ipvp up` that runs without the app.

Status: development. `scripts/release-macos.sh` builds a DMG signed with a Developer ID and notarized by Apple;
none is published yet.

## What it does

- **First launch**: creates a private identity (`ipvp init --private`) and starts `ipvp up --mcast`. If an
  `ipvp up` already answers on `127.0.0.1:7358`, the app uses it and starts nothing. The zone_id and net_id it shows
  are the ones the bundled ipvp reports (`ipvp id --json`, 3.7 ms median over 20 calls); the app derives neither.
- **Share a service**: a name and a port of this Mac; the app runs `ipvp expose --service <name> --to
  127.0.0.1:<port>`. Only devices in the same private network reach it. While nothing answers on the port, the
  list says so next to the name; only such a port is looked at again on each poll, so a live service is not.
- **In this network**: the services the daemon knows (`GET /services`, ipvp 0.10.0 and later), one group per
  device (the key that publishes them), this Mac first, each with Open and Copy name. A name from the network
  reaches the page only if the Open form takes it unchanged. An older ipvp gets a line that says the list needs
  0.10.0.
- **Open a service**: opens `<name>.<zone_id>` in a window of the app that goes through the ipvp proxy
  (`127.0.0.1:7380`). No resolver, no system proxy and no admin prompt are needed. Each service window keeps its
  browsing data apart from the app and from other services, and has no access to the app's commands.
  Before the window opens, the app asks the proxy for a tunnel to the name and sends nothing through it. A tunnel
  the device drops at once means nothing answers behind the name, and the app says so instead of showing the
  proxy's `502`; so it does for a name nobody publishes, a device that does not answer and a device of another
  network. The check takes 104-110 ms when the service answers.
- **Add a device**: shows the pairing link of this Mac's network as a QR code, or joins the network of a link
  pasted from another device (`ipvp pair`).
- **Start at login**: off until the box is ticked. Ticked, it writes the LaunchAgent
  `~/Library/LaunchAgents/io.github.fabriziosalmi.ipvp-desktop.plist`, which starts the app with `--autostart`:
  the app then opens in the menu bar only, with its window hidden. Unticked, the file is removed.
- **Quit**: stops every ipvp process the app started, also on SIGTERM, SIGINT or SIGHUP. After a crash, the next
  launch stops the processes the previous one left behind.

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
exits 1 when a check fails. Ten runs in a row on commit `fb162c9`, with the bundled ipvp 0.10.0, all passed:

| Check | Result (10 runs) |
|---|---|
| Before pairing, B's proxy reaches A's service | never: `502`, the service logged 0 requests |
| Before pairing, B's daemon lists A's service | never |
| After pairing, B's daemon lists A's service | every run, once, 53-292 ms after the join |
| After pairing, Open in B's list loads A's service | every run: 1 request from B |
| Join pressed to B's daemon running in A's network | 0.57-0.73 s |
| Open pressed to the check done (the service got no request from it) | 104-110 ms |
| Open pressed to the page loaded in B's window | 1.58-1.82 s (1.48-1.71 s before the check) |
| Default ports 7357, 7358, 7380 bound by the run | never (a real ipvp already on them is not counted) |
| ipvp processes left after the run | none |

Two findings from the first prototype, now covered: a webview without its own data store loaded the service
through the proxy set on another webview of the app, so every service window gets its own store; and an app
stopped with SIGTERM left `ipvp up` running, so the app now handles the signal and records the pids of its
children. A later one: the app stopped reading the output of `ipvp expose` once the share had started, and
expose, which logs a line for each record the network sends it, died of SIGPIPE at its next line (exit status
13, on both shares of the test that found it). A second share, or another device's, was enough to stop it. The
output is now read to the end.

### Start at login

`scripts/login-item.sh` runs a debug build with `HOME` set to a temporary folder, so the LaunchAgent it writes
never reaches this Mac's login items, and presses the box through the page. Ten runs in a row, all passed:

| Check | Result (10 runs) |
|---|---|
| Started with `--autostart`, the window is on screen | no |
| Ticked: the LaunchAgent passes `plutil -lint` and starts this binary with `--autostart`, `RunAtLoad` true | yes |
| Unticked: the LaunchAgent is gone | yes |
| Started by hand, the window is on screen | yes |
| Files in the real `~/Library/LaunchAgents` changed by the run | none |

## Build

```bash
scripts/fetch-ipvp.sh                 # the ipvp release pinned in ipvp.lock, hash-checked
cd src-tauri && cargo build && ./target/debug/ipvp-desktop
```

`IPVP_DESKTOP_HOME=<dir>` runs the app on another home folder (its `.ipvp` holds the identity), and
`IPVP_DESKTOP_PORT_OFFSET=<n>` moves all its ports, so a second instance can run beside the first.

## Checks

```bash
cd src-tauri
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --lib
python3 scripts/breaktest.py          # disables each check in turn; its test must fail
cargo build && scripts/login-item.sh  # start at login, end to end, in a temporary HOME
python3 scripts/breaktest.py --gui    # also the cases guarded by login-item.sh (they open windows)
```

## Not done yet

- Publishing the DMG.
- Devices that publish nothing: the daemon knows them only as peer addresses, so the list shows only their count.
- Measuring the two-device flow on two real Macs, across a real network.
