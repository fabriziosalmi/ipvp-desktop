//! What the app shows about this machine's ipvp identity: zone_id, net_id and
//! the pairing URI. The values are derived exactly as the ipvp core derives
//! them (wire.go ZoneID, netkey.go NetID and PairingURI); the tests compare
//! them with what `ipvp init` printed for the same files.

use data_encoding::{BASE32_NOPAD, BASE64URL_NOPAD};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};
use std::path::Path;

const PRIVATE_KEY_SIZE: usize = 64;
const PUBLIC_KEY_SIZE: usize = 32;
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

/// zone_id of the key in `root.key`: base32(sha256(pub)[:10]), lowercase. Only
/// the public half of the key file is used.
pub fn zone_id(root_key: &Path) -> Result<String, String> {
  let raw = read_hex(root_key, PRIVATE_KEY_SIZE)?;
  let public = &raw[PRIVATE_KEY_SIZE - PUBLIC_KEY_SIZE..];
  let sum = Sha256::digest(public);
  Ok(BASE32_NOPAD.encode(&sum[..10]).to_lowercase())
}

/// A private network: its net_id and the pairing URI that carries the key.
pub struct Network {
  pub net_id: String,
  pub pairing_uri: String,
}

pub fn network(net_key: &Path) -> Result<Network, String> {
  let key = read_hex(net_key, NET_KEY_SIZE)?;
  let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&key).map_err(|e| e.to_string())?;
  mac.update(b"ipvp-net-id-v1");
  let sum = mac.finalize().into_bytes();
  Ok(Network {
    net_id: BASE32_NOPAD.encode(&sum[..10]).to_lowercase(),
    pairing_uri: format!("ipvp-net://{}", BASE64URL_NOPAD.encode(&key)),
  })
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

  fn write(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
  }

  fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ipvp-desktop-test-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
  }

  /// The ipvp binary the app ships (src-tauri/binaries), or IPVP_BIN.
  fn ipvp_bin() -> std::path::PathBuf {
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

  fn after<'a>(out: &'a str, marker: &str, end: char) -> &'a str {
    let start = out
      .find(marker)
      .unwrap_or_else(|| panic!("{marker:?} not in ipvp init output"))
      + marker.len();
    let rest = &out[start..];
    &rest[..rest.find(end).unwrap_or(rest.len())]
  }

  // The bundled ipvp creates the files and prints the ids: ours must agree.
  #[test]
  fn ids_match_what_ipvp_init_prints() {
    let home = tmpdir("init");
    let out = std::process::Command::new(ipvp_bin())
      .args(["init", "--private"])
      .env("HOME", &home)
      .env("NO_COLOR", "1")
      .output()
      .expect("run the bundled ipvp: fetch it with scripts/fetch-ipvp.sh");
    assert!(
      out.status.success(),
      "ipvp init failed: {}",
      String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let dir = home.join(".ipvp");
    assert_eq!(zone_id(&dir.join("root.key")).unwrap(), after(&text, "zone_id=", ')'));
    let n = network(&dir.join("mesh.netkey")).unwrap();
    assert_eq!(n.net_id, after(&text, "net_id=", ')'));
    assert_eq!(n.pairing_uri, after(&text, "pairing URI:", '\n').trim());
    std::fs::remove_dir_all(&home).unwrap();
  }

  #[test]
  fn malformed_key_files_are_refused() {
    let d = tmpdir("bad");
    assert!(zone_id(&write(&d, "short.key", "abcd\n")).is_err());
    assert!(zone_id(&write(&d, "nothex.key", &"zz".repeat(64))).is_err());
    assert!(network(&write(&d, "net", &"00".repeat(31))).is_err());
    assert!(network(&write(&d, "long", &"00".repeat(33))).is_err());
    assert!(zone_id(&d.join("missing")).is_err());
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
