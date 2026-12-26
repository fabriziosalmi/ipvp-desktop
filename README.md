# ipvp-desktop

A macOS menu-bar app for [ipvp](https://github.com/fabriziosalmi/ipvp). It runs the ipvp binary it ships with; the
daemon stays the same headless `ipvp up` that runs without the app.

Status: development build, not signed or notarized yet.

## What it does

- **First launch**: creates a private identity (`ipvp init --private`) and starts `ipvp up --mcast`. If an
  `ipvp up` already answers on `127.0.0.1:7358`, the app uses it and starts nothing.
- **Share a service**: a name and a port of this Mac; the app runs `ipvp expose --service <name> --to
  127.0.0.1:<port>`. Only devices in the same private network reach it.
- **Open a service**: opens `<name>.<zone_id>` in a window of the app that goes through the ipvp proxy
  (`127.0.0.1:7380`). No resolver, no system proxy and no admin prompt are needed. Each service window keeps its
  browsing data apart from the app and from other services, and has no access to the app's commands.
- **Add a device**: shows the pairing link of this Mac's network as a QR code, or joins the network of a link
  pasted from another device (`ipvp pair`).
- **Quit**: stops every ipvp process the app started, also on SIGTERM, SIGINT or SIGHUP. After a crash, the next
  launch stops the processes the previous one left behind.

## Measured

On a MacBook M4 Pro (macOS 26.3), debug build, empty home folder, `python3 -m http.server 18081` already running.
The steps were played through the app's own form and buttons (`IPVP_DESKTOP_E2E=18081`, debug builds only):

| Step | Time |
|---|---|
| Launch to ipvp ready (identity created, daemon answering) | 289 ms |
| Share pressed to `web.<zone_id>` published | 45 ms |
| Open pressed to the page loaded in the service window | 1.48 s |

The service logged 1 request. The same path with the ipvp CLI took 5 commands, 244 typed characters and 3
terminals, and a browser could not open the name.

Of the 1.48 s, about 1.5 s is WebKit starting the navigation of a new window: the window exists 52 ms after Open,
and a plain `http://127.0.0.1:18084/` without any proxy takes 1.51 s to start as well. Through the ipvp proxy,
`curl` gets the page in 13 ms the first time and 2-3 ms after.

### Two devices, on one Mac

`scripts/two-instances.sh` runs two debug instances with their own home folders under a temporary directory and
their ports moved (+10000 and +20000), so nothing touches a real ipvp. A shares a web server; B pastes A's
pairing link into its Join form, confirms, and opens `web.<zone of A>`. Ten runs in a row, all passed:

| Check | Result (10 runs) |
|---|---|
| Before pairing, B's proxy reaches A's service | never: `502`, the service logged 0 requests |
| After pairing, B's window loads A's service | every run: 1 request from B |
| Join pressed to B's daemon running in A's network | 0.86-1.09 s |
| Open pressed to the page loaded in B's window | 1.49-1.67 s |
| Default ports 7357, 7358, 7380 bound during the run | never |
| ipvp processes left after the run | none |

Two findings from the first prototype, now covered: a webview without its own data store loaded the service
through the proxy set on another webview of the app, so every service window gets its own store; and an app
stopped with SIGTERM left `ipvp up` running, so the app now handles the signal and records the pids of its
children.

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
```

## Not done yet

- Signing, notarization and a DMG.
- A list of the services and devices in the network: ipvp has no API for it yet.
- Starting at login.
- Measuring the two-device flow on two real Macs, across a real network.
