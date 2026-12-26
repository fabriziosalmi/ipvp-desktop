//! The pairing link of this machine's network, and the check a pasted link must
//! pass. The zone_id and the net_id come from the bundled ipvp itself (`ipvp id
//! --json`, see `daemon::identity`). `ipvp id` does not print the pairing link on
//! purpose, so it is built here exactly as netkey.go PairingURI builds it; the
//! test compares it with what `ipvp init` printed for the same key.

use data_encoding::BASE64URL_NOPAD;
use std::path::Path;

const NET_KEY_SIZE: usize = 32;

fn read_hex(path: &Path, size: usize) -> Result<Vec<u8>, String> {
  let text = std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
  let raw = hex_decode(text.trim()).ok_or_else(|| format!("{} is not hex", path.display()))?;
  if raw.len() != size {
    return Err(format!("{} holds {} bytes, expected {size}", path.display(), raw.len()));
  }
  Ok(raw)
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
  if !s.len().is_multiple_of(2) {
    return None;
  }
  (0..s.len())
    .step_by(2)
    .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
    .collect()
}

/// `ipvp-net://` and the net_key in base64url: the link that carries the key.
pub fn pairing_uri(net_key: &Path) -> Result<String, String> {
  let key = read_hex(net_key, NET_KEY_SIZE)?;
  Ok(format!("ipvp-net://{}", BASE64URL_NOPAD.encode(&key)))
}

/// Accepts only a well-formed pairing URI (`ipvp-net://` and 32 key bytes), so
/// nothing else is ever handed to `ipvp pair`.
pub fn check_pairing_uri(uri: &str) -> Result<String, String> {
  let uri = uri.trim();
  let body = uri
    .strip_prefix("ipvp-net://")
    .ok_or("a pairing link starts with ipvp-net://")?;
  match BASE64URL_NOPAD.decode(body.as_bytes()) {
    Ok(k) if k.len() == NET_KEY_SIZE => Ok(uri.to_string()),
    _ => Err("this pairing link is damaged: copy it again".into()),
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::testutil::{after, ipvp_init, tmpdir};

  fn write(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
  }

  // The bundled ipvp creates the key and prints its link: ours must agree.
  #[test]
  fn the_pairing_link_is_the_one_ipvp_init_prints() {
    let home = tmpdir("init");
    let text = ipvp_init(&home);
    let link = pairing_uri(&home.join(".ipvp/mesh.netkey")).unwrap();
    assert_eq!(link, after(&text, "pairing URI:", '\n').trim());
    std::fs::remove_dir_all(&home).unwrap();
  }

  #[test]
  fn malformed_key_files_are_refused() {
    let d = tmpdir("bad");
    assert!(pairing_uri(&write(&d, "short", "abcd\n")).is_err());
    assert!(pairing_uri(&write(&d, "nothex", &"zz".repeat(32))).is_err());
    assert!(pairing_uri(&write(&d, "net", &"00".repeat(31))).is_err());
    assert!(pairing_uri(&write(&d, "long", &"00".repeat(33))).is_err());
    assert!(pairing_uri(&d.join("missing")).is_err());
    std::fs::remove_dir_all(&d).unwrap();
  }

  #[test]
  fn only_well_formed_pairing_links_pass() {
    let good = format!("ipvp-net://{}", BASE64URL_NOPAD.encode(&[7u8; 32]));
    assert_eq!(check_pairing_uri(&format!("  {good}\n")).unwrap(), good);
    for bad in [
      "".to_string(),
      "https://example.com".to_string(),
      format!("ipvp-net://{}", BASE64URL_NOPAD.encode(&[7u8; 31])),
      "ipvp-net://not base64!".to_string(),
      format!("--out=/etc/x ipvp-net://{}", BASE64URL_NOPAD.encode(&[7u8; 32])),
    ] {
      assert!(check_pairing_uri(&bad).is_err(), "{bad:?} passed");
    }
  }
}
