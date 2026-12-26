#!/usr/bin/env bash
# scripts/fetch-ipvp.sh: download the ipvp release pinned in ipvp.lock, check each
# tarball against the hash written there, and put the binary where Tauri bundles
# it (src-tauri/binaries/ipvp-<target triple>).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
lock="$root/ipvp.lock"
version="$(awk '$1 == "version" {print $2}' "$lock")"
[ -n "$version" ] || { echo "fetch-ipvp: no version in $lock" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$root/src-tauri/binaries"

for pair in darwin-arm64:aarch64-apple-darwin darwin-amd64:x86_64-apple-darwin; do
  os_arch="${pair%%:*}"
  triple="${pair##*:}"
  tarball="ipvp-v${version}-${os_arch}.tar.gz"
  want="$(awk -v f="$tarball" '$2 == f {print $1}' "$lock")"
  [ -n "$want" ] || { echo "fetch-ipvp: no hash for $tarball in $lock" >&2; exit 1; }
  curl -fsSL -o "$work/$tarball" \
    "https://github.com/fabriziosalmi/ipvp/releases/download/v${version}/${tarball}"
  got="$(shasum -a 256 "$work/$tarball" | awk '{print $1}')"
  [ "$got" = "$want" ] || { echo "fetch-ipvp: $tarball hash $got, expected $want" >&2; exit 1; }
  mkdir "$work/$os_arch"
  tar -xzf "$work/$tarball" -C "$work/$os_arch" ipvp
  install -m 0755 "$work/$os_arch/ipvp" "$root/src-tauri/binaries/ipvp-$triple"
  echo "fetch-ipvp: ipvp $version for $triple ($got)"
done
