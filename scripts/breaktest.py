#!/usr/bin/env python3
"""Disable each guarded check in turn and require its test to fail.

Each case names a file, an exact snippet and the snippet that disables the check,
and the test that guards it. The script refuses a dirty work tree, runs every
guarding test on the intact tree first, then applies one mutation at a time,
runs the test and restores the file with git.

Usage: python3 scripts/breaktest.py [--list] [CASE ...]
"""

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = ROOT / "src-tauri"

CASES = [
    ("B1", "a service label cannot start with '-'",
     "src-tauri/src/names.rs", "    && !s.starts_with('-')\n", "",
     "names::tests::labels_follow_the_core_rules"),
    ("B2", "a name to open must end in a zone_id",
     "src-tauri/src/names.rs", "|| !zone(z) ", "",
     "names::tests::names_to_open_end_in_a_zone_id"),
    ("B3", "a name has at most 5 labels before the zone_id",
     "src-tauri/src/names.rs", "labels.len() > 5", "labels.len() > 6",
     "names::tests::names_to_open_end_in_a_zone_id"),
    ("B4", "zone_id hashes the public half of the key",
     "src-tauri/src/identity.rs", "&raw[PRIVATE_KEY_SIZE - PUBLIC_KEY_SIZE..]", "&raw[..PUBLIC_KEY_SIZE]",
     "identity::tests::ids_match_what_ipvp_init_prints"),
    ("B5", "net_id uses the core's HMAC label",
     "src-tauri/src/identity.rs", 'b"ipvp-net-id-v1"', 'b"ipvp-net-id-v2"',
     "identity::tests::ids_match_what_ipvp_init_prints"),
    ("B6", "a pairing link must carry 32 key bytes",
     "src-tauri/src/identity.rs", "Ok(k) if k.len() == NET_KEY_SIZE =>", "Ok(_) =>",
     "identity::tests::only_well_formed_pairing_links_pass"),
    ("B7", "key files of the wrong size are refused",
     "src-tauri/src/identity.rs", "  if raw.len() != size {\n", "  if raw.len() < size {\n",
     "identity::tests::malformed_key_files_are_refused"),
    ("B8", "a run after a crash stops what the last one left",
     "src-tauri/src/daemon.rs", '      let _ = Command::new("kill").args(["-TERM", &pid.to_string()]).status();\n', "",
     "daemon::tests::a_run_after_a_crash_stops_the_ipvp_it_left_behind"),
    ("B9", "only a pid that runs our binary is stopped",
     "src-tauri/src/daemon.rs", "    if runs(pid, bin) {\n", "    if true {\n",
     "daemon::tests::a_pid_that_runs_another_program_is_left_alone"),
]


def cargo_test(name: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["cargo", "test", "-j", "6", "--lib", "--", "--exact", name],
        cwd=CRATE, capture_output=True, text=True, check=False,
    )


def failed_line(out: str) -> str:
    for line in out.splitlines():
        if "panicked at" in line or "assertion" in line:
            return line.strip()
    return "(no assertion line)"


def main(argv: list[str]) -> int:
    if "--list" in argv:
        for c in CASES:
            print(f"{c[0]:4} {c[1]}")
        return 0
    wanted = [a for a in argv if not a.startswith("-")]
    cases = [c for c in CASES if not wanted or c[0] in wanted]
    dirty = subprocess.run(["git", "status", "--porcelain"], cwd=ROOT, capture_output=True, text=True, check=True)
    if dirty.stdout.strip():
        print("breaktest: the work tree is not clean: commit or stash first")
        return 2
    for test in sorted({c[5] for c in cases}):
        r = cargo_test(test)
        if r.returncode != 0 or "1 passed" not in r.stdout:
            print(f"breaktest: {test} does not pass on the intact tree")
            return 2
    failures = 0
    for cid, what, rel, old, new, test in cases:
        path = ROOT / rel
        text = path.read_text()
        if text.count(old) != 1:
            print(f"{cid:4} {what}: PATCH NOT APPLICABLE")
            failures += 1
            continue
        path.write_text(text.replace(old, new))
        try:
            r = cargo_test(test)
            out = r.stdout + r.stderr
            if "could not compile" in out:
                print(f"{cid:4} {what}: MUTATION DOES NOT COMPILE")
                failures += 1
            elif r.returncode != 0 and "FAILED" in out:
                print(f"{cid:4} {what}: fails as required: {failed_line(out)}")
            else:
                print(f"{cid:4} {what}: STILL PASSES")
                failures += 1
        finally:
            subprocess.run(["git", "checkout", "--", rel], cwd=ROOT, check=True)
    print(f"{len(cases) - failures}/{len(cases)} break-tests failed as required; work tree restored")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
