//! The names this Mac gives the other devices of its network, by zone_id. They
//! are labels for the window and the menu only: a device is still told apart by
//! the key that publishes its services, and no name leaves this Mac.

use crate::names;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A name is at most this many characters.
const MAX_NAME: usize = 32;

#[derive(Serialize, Deserialize, Default)]
struct File {
  /// zone_id -> name
  names: BTreeMap<String, String>,
}

/// `<home>/.ipvp/desktop-devices.json`.
pub fn path(dir: &Path) -> PathBuf {
  dir.join("desktop-devices.json")
}

/// A name as it is kept: trimmed, at most 32 characters, no control characters.
/// An empty name means no name.
pub fn name(s: &str) -> Result<String, String> {
  let s = s.trim();
  if s.chars().count() > MAX_NAME {
    return Err(format!("a device name has at most {MAX_NAME} characters"));
  }
  if s.chars().any(char::is_control) {
    return Err("a device name cannot hold control characters".into());
  }
  Ok(s.to_string())
}

/// The names kept for each zone_id. A missing or unreadable file gives none; an
/// entry the Rename form would refuse is left out.
pub fn load(path: &Path) -> BTreeMap<String, String> {
  let Ok(text) = std::fs::read_to_string(path) else {
    return BTreeMap::new();
  };
  let Ok(f) = serde_json::from_str::<File>(&text) else {
    return BTreeMap::new();
  };
  f.names
    .into_iter()
    .filter(|(z, n)| names::zone(z) && name(n).is_ok_and(|ok| ok == *n && !ok.is_empty()))
    .collect()
}

/// Names the device `zone`, or forgets its name when `new` is empty, and returns
/// every name kept.
pub fn set(path: &Path, zone: &str, new: &str) -> Result<BTreeMap<String, String>, String> {
  if !names::zone(zone) {
    return Err(format!("{zone:?} is not a zone_id"));
  }
  let new = name(new)?;
  let mut all = load(path);
  if new.is_empty() {
    all.remove(zone);
  } else {
    all.insert(zone.to_string(), new);
  }
  crate::saved::write_json(path, &File { names: all.clone() })?;
  Ok(all)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::os::unix::fs::PermissionsExt;

  const B: &str = "bbbbbbbbbbbbbbbb";
  const C: &str = "cccccccccccccccc";

  #[test]
  fn a_device_keeps_its_name_until_it_is_cleared() {
    let dir = crate::testutil::tmpdir("devnames");
    let p = path(&dir);
    assert!(load(&p).is_empty());
    set(&p, B, "  mini2 ").unwrap();
    set(&p, C, "NAS in the attic").unwrap();
    let all = load(&p);
    assert_eq!(
      all.get(B).map(String::as_str),
      Some("mini2"),
      "the name is kept trimmed"
    );
    assert_eq!(all.len(), 2);
    assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
    let all = set(&p, B, "").unwrap();
    assert_eq!((all.get(B), all.len()), (None, 1), "an empty name clears it");
    let _ = std::fs::remove_dir_all(dir);
  }

  #[test]
  fn names_the_form_would_refuse_are_not_kept() {
    let dir = crate::testutil::tmpdir("devbad");
    let p = path(&dir);
    assert!(
      set(&p, "not-a-zone", "x").is_err(),
      "a name for something that is not a zone_id"
    );
    assert!(set(&p, B, &"x".repeat(33)).is_err(), "33 characters");
    assert!(set(&p, B, &"è".repeat(32)).is_ok(), "32 characters, not 32 bytes");
    assert!(set(&p, B, "mini\n2").is_err(), "a control character");
    // A file edited by hand: bad entries are left out, good ones kept.
    std::fs::write(
      &p,
      format!(r#"{{"names":{{"{B}":"ok","{C}":"bad\u0007","short":"x"}}}}"#),
    )
    .unwrap();
    let all = load(&p);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all.get(B).map(String::as_str), Some("ok"));
    std::fs::write(&p, "not json").unwrap();
    assert!(load(&p).is_empty());
    let _ = std::fs::remove_dir_all(dir);
  }
}
