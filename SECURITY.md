# Security Policy

## Reporting a Vulnerability

Do not open public GitHub issues for security vulnerabilities.

Use GitHub Private Vulnerability Reporting on this repository (Security tab -> Report a vulnerability) to disclose issues privately. Include:

- A clear description of the vulnerability and impact.
- Minimal steps or a failing test to reproduce the issue.
- The affected commit or release version.

## Scope

In scope:

- Names and ports the app accepts from its window before they reach an `ipvp` argument or a window URL (`names.rs`)
- Pairing links and key files: parsing, sizes, and what the app writes to disk (`identity.rs`, `e2e.rs` writes the link only in debug builds)
- Service windows: each one goes through the ipvp proxy, keeps its own browsing data, follows no navigation out of its own service, and cannot call the app's commands, which Tauri refuses to remote pages (`lib.rs`, `capabilities/default.json`)
- The list of shared services kept across launches, and what a launch shares again from it (`saved.rs`)
- The processes the app starts and stops, including the ones a crashed run left behind (`daemon.rs`)
- The bundled ipvp binary, fetched from a pinned release and checked against the hashes in `ipvp.lock` (`scripts/fetch-ipvp.sh`)

Out of scope here: the ipvp protocol and daemon. Report those to [ipvp](https://github.com/fabriziosalmi/ipvp/security).

## Disclosure Process

Reports are acknowledged as soon as practical, verified with a reproduction test, fixed with a regression test, and published after a patched release is available.
