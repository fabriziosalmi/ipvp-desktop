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

Two findings from the first prototype, now covered: a webview without its own data store loaded the service
through the proxy set on another webview of the app, so every service window gets its own store; and an app
stopped with SIGTERM left `ipvp up` running, so the app now handles the signal and records the pids of its
children.

## Build

```bash
scripts/fetch-ipvp.sh                 # the ipvp release pinned in ipvp.lock, hash-checked
cd src-tauri && cargo build && ./target/debug/ipvp-desktop
```

`IPVP_DESKTOP_HOME=<dir>` runs the app on another home folder (its `.ipvp` holds the identity).

## Checks

```bash
cd src-tauri
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --lib
python3 scripts/breaktest.py          # disables each check in turn; its test must fail
```

## Not done yet

- Signing, notarization and a DMG.
- A second profile on the same Mac: the ports are fixed, so two instances cannot run at once.
- A list of the services and devices in the network: ipvp has no API for it yet.
- Starting at login.
- Measuring the two-Mac flow (pair, share on one, open on the other).
