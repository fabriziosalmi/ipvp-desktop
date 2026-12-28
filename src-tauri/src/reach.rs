//! How this Mac is reached from other networks, set in Settings and kept across
//! launches in `<home>/.ipvp/desktop-reach.json`:
//! - `tailnet`: every share also publishes this Mac's Tailscale addresses
//!   (`ipvp expose --tailnet`), so a device of the tailnet reaches it from anywhere;
//! - `peers`: addresses of other devices of the network, such as their Tailscale
//!   addresses, that `ipvp up` keeps as peers (`--peers`) when multicast finds none.

use crate::saved;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

/// At most this many peers.
pub const MAX_PEERS: usize = 16;
/// The control port of `ipvp up`, used when a peer is given without one.
pub const DEFAULT_PORT: u16 = 7357;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Settings {
  pub tailnet: bool,
  /// `ip:port` each, as `peer` writes them.
  pub peers: Vec<String>,
}

/// `<home>/.ipvp/desktop-reach.json`.
pub fn path(dir: &Path) -> PathBuf {
  dir.join("desktop-reach.json")
}

/// One peer: an IP address, with a port or without one (then 7357). A host name
/// is refused, so nothing is looked up in DNS and only an address reaches the
/// `ipvp up` argument.
pub fn peer(s: &str) -> Result<String, String> {
  let s = s.trim();
  let addr = match s.parse::<SocketAddr>() {
    Ok(a) => a,
    Err(_) => match s.parse::<IpAddr>() {
      Ok(ip) => SocketAddr::new(ip, DEFAULT_PORT),
      Err(_) => {
        return Err(format!(
          "{s:?} is not an IP address such as 100.101.102.103 or 100.101.102.103:7357"
        ));
      }
    },
  };
  if addr.port() == 0 || addr.ip().is_unspecified() || addr.ip().is_multicast() {
    return Err(format!("{s:?} is not the address of a device"));
  }
  Ok(addr.to_string())
}

/// The peers field: addresses separated by commas, spaces or new lines. Each is
/// kept once, in the order given.
pub fn peers(s: &str) -> Result<Vec<String>, String> {
  let mut out: Vec<String> = Vec::new();
  for part in s.split([',', ' ', '\n', '\t', '\r']).filter(|p| !p.is_empty()) {
    let p = peer(part)?;
    if !out.contains(&p) {
      out.push(p);
    }
  }
  if out.len() > MAX_PEERS {
    return Err(format!("at most {MAX_PEERS} peers"));
  }
  Ok(out)
}

/// The settings kept: the defaults when there is no file or it cannot be read; a
/// peer the field would refuse is left out.
pub fn load(path: &Path) -> Settings {
  let Ok(text) = std::fs::read_to_string(path) else {
    return Settings::default();
  };
  let Ok(r) = serde_json::from_str::<Settings>(&text) else {
    return Settings::default();
  };
  let mut peers: Vec<String> = Vec::new();
  for p in r.peers.iter().filter_map(|p| peer(p).ok()) {
    if !peers.contains(&p) && peers.len() < MAX_PEERS {
      peers.push(p);
    }
  }
  Settings {
    tailnet: r.tailnet,
    peers,
  }
}

/// What new Settings ask for: nothing (None) when they are the ones in use, else
/// whether the daemon must start again (new peers) before the shares. New peers
/// are refused while the daemon was started outside the app, which cannot stop it.
pub fn plan(old: &Settings, new: &Settings, attached: bool) -> Result<Option<bool>, String> {
  if new == old {
    return Ok(None);
  }
  let new_peers = new.peers != old.peers;
  if new_peers && attached {
    return Err("ipvp up was started outside the app: stop it, then set the peers here".into());
  }
  Ok(Some(new_peers))
}

pub fn save(path: &Path, r: &Settings) -> Result<(), String> {
  saved::write_json(path, r)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_peer_is_an_address_and_gets_the_control_port_when_it_has_none() {
    assert_eq!(peer("100.101.102.103").unwrap(), "100.101.102.103:7357");
    assert_eq!(peer(" 100.101.102.103:7400 ").unwrap(), "100.101.102.103:7400");
    assert_eq!(peer("fd7a:115c:a1e0::1").unwrap(), "[fd7a:115c:a1e0::1]:7357");
    assert_eq!(peer("[fd7a:115c:a1e0::1]:7400").unwrap(), "[fd7a:115c:a1e0::1]:7400");
    for bad in [
      "mini.example",
      "mini:7357",
      "100.101.102.103:0",
      "0.0.0.0",
      "239.255.73.57",
      "--relay=x",
      "",
    ] {
      assert!(peer(bad).is_err(), "{bad:?} was accepted");
    }
  }

  #[test]
  fn the_peers_field_splits_on_commas_spaces_and_lines_and_keeps_each_once() {
    let got = peers("100.1.1.1, 100.2.2.2:7400\n100.1.1.1:7357  ").unwrap();
    assert_eq!(got, vec!["100.1.1.1:7357", "100.2.2.2:7400"]);
    assert_eq!(peers("  ").unwrap(), Vec::<String>::new());
    assert!(peers("100.1.1.1, mini.example").is_err());
    let many: Vec<String> = (1..=MAX_PEERS + 1).map(|i| format!("100.64.0.{i}")).collect();
    assert!(peers(&many.join(",")).is_err());
  }

  #[test]
  fn new_peers_start_the_daemon_again_and_are_refused_when_the_app_did_not_start_it() {
    let off = Settings::default();
    let tail = Settings {
      tailnet: true,
      peers: vec![],
    };
    let peered = Settings {
      tailnet: false,
      peers: vec!["100.1.1.1:7357".into()],
    };
    assert_eq!(plan(&off, &off, false), Ok(None));
    assert_eq!(plan(&off, &tail, false), Ok(Some(false)));
    assert_eq!(
      plan(&off, &tail, true),
      Ok(Some(false)),
      "the switch needs only the shares"
    );
    assert_eq!(plan(&off, &peered, false), Ok(Some(true)));
    assert!(plan(&off, &peered, true).unwrap_err().contains("outside the app"));
  }

  #[test]
  fn the_settings_survive_a_save_and_a_bad_file_gives_the_defaults() {
    let dir = crate::testutil::tmpdir("reach");
    let f = path(&dir);
    let _ = std::fs::remove_file(&f);
    assert_eq!(load(&f), Settings::default());
    let r = Settings {
      tailnet: true,
      peers: vec!["100.1.1.1:7357".into()],
    };
    save(&f, &r).unwrap();
    assert_eq!(load(&f), r);
    std::fs::write(&f, r#"{"tailnet":true,"peers":["100.1.1.1","mini.example"]}"#).unwrap();
    assert_eq!(load(&f).peers, vec!["100.1.1.1:7357"]);
    std::fs::write(&f, "not json").unwrap();
    assert_eq!(load(&f), Settings::default());
  }
}
