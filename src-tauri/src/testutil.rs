//! Helpers shared by the unit tests that run the bundled ipvp.

use std::path::{Path, PathBuf};

/// The ipvp binary the app ships (src-tauri/binaries), or IPVP_BIN.
pub fn ipvp_bin() -> PathBuf {
  if let Ok(p) = std::env::var("IPVP_BIN") {
    return p.into();
  }
  let triple = if cfg!(target_arch = "aarch64") {
    "aarch64-apple-darwin"
  } else {
    "x86_64-apple-darwin"
  };
  Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("binaries/ipvp-{triple}"))
}

pub fn tmpdir(tag: &str) -> PathBuf {
  let d = std::env::temp_dir().join(format!("ipvp-desktop-test-{tag}-{}", std::process::id()));
  std::fs::create_dir_all(&d).unwrap();
  d
}

/// Runs `ipvp init --private` in `home` and returns what it printed.
pub fn ipvp_init(home: &Path) -> String {
  let out = std::process::Command::new(ipvp_bin())
    .args(["init", "--private"])
    .env("HOME", home)
    .env("NO_COLOR", "1")
    .output()
    .expect("run the bundled ipvp: fetch it with scripts/fetch-ipvp.sh");
  assert!(
    out.status.success(),
    "ipvp init failed: {}",
    String::from_utf8_lossy(&out.stderr)
  );
  String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The text of `out` between `marker` and the next `end`.
pub fn after<'a>(out: &'a str, marker: &str, end: char) -> &'a str {
  let start = out
    .find(marker)
    .unwrap_or_else(|| panic!("{marker:?} not in ipvp init output"))
    + marker.len();
  let rest = &out[start..];
  &rest[..rest.find(end).unwrap_or(rest.len())]
}
