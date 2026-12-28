//! The services this Mac shares, kept across launches: Share adds one, Stop
//! removes it, and the next launch shares each again. Quitting the app keeps
//! the list; joining another network empties it. The file names the zone_id it
//! was written for, so a new identity does not publish an old list.

use crate::daemon::{Paths, Processes, ShareInfo};
use crate::names;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Default)]
struct File {
  zone_id: String,
  /// service label -> local port
  shares: BTreeMap<String, u16>,
}

/// `<home>/.ipvp/desktop-shares.json`: next to the identity it belongs to.
pub fn path(dir: &Path) -> PathBuf {
  dir.join("desktop-shares.json")
}

fn read(path: &Path) -> Result<Option<File>, String> {
  match std::fs::read_to_string(path) {
    Ok(text) => serde_json::from_str(&text)
      .map(Some)
      .map_err(|e| format!("{}: {e}", path.display())),
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
    Err(e) => Err(format!("{}: {e}", path.display())),
  }
}

/// Writes the whole file under a temporary name, then renames it over the old
/// one, so a crash leaves either the old list or the new one.
fn write(path: &Path, f: &File) -> Result<(), String> {
  write_json(path, f)
}

/// Writes `value` as JSON to `path` (0600) under a temporary name, then renames it
/// over the old file.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
  let tmp = path.with_extension("json.tmp");
  let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
  let _ = std::fs::remove_file(&tmp);
  std::fs::OpenOptions::new()
    .write(true)
    .create_new(true)
    .mode(0o600)
    .open(&tmp)
    .and_then(|mut w| w.write_all(text.as_bytes()).and_then(|_| w.sync_all()))
    .map_err(|e| format!("{}: {e}", tmp.display()))?;
  std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The shares to start again for `zone`: none when there is no file or it was
/// written for another zone_id. An entry the Share form would refuse is left
/// out and named in the second list, since its label becomes a command argument.
pub fn load(path: &Path, zone: &str) -> Result<(BTreeMap<String, u16>, Vec<String>), String> {
  let Some(f) = read(path)? else {
    return Ok(Default::default());
  };
  if f.zone_id != zone {
    return Ok(Default::default());
  }
  let mut ok = BTreeMap::new();
  let mut refused = Vec::new();
  for (service, port) in f.shares {
    match (names::label(&service), names::port(u32::from(port))) {
      (Ok(l), Ok(p)) if l == service => {
        ok.insert(l, p);
      }
      _ => refused.push(format!("{service:?} (port {port})")),
    }
  }
  Ok((ok, refused))
}

fn update(path: &Path, zone: &str, change: impl FnOnce(&mut BTreeMap<String, u16>)) -> Result<(), String> {
  let mut f = match read(path) {
    Ok(Some(f)) if f.zone_id == zone => f,
    // A list for another zone_id, or one that no longer parses, is replaced.
    _ => File {
      zone_id: zone.into(),
      ..Default::default()
    },
  };
  change(&mut f.shares);
  write(path, &f)
}

pub fn add(path: &Path, zone: &str, service: &str, port: u16) -> Result<(), String> {
  update(path, zone, |s| {
    s.insert(service.into(), port);
  })
}

pub fn remove(path: &Path, zone: &str, service: &str) -> Result<(), String> {
  update(path, zone, |s| {
    s.remove(service);
  })
}

pub fn clear(path: &Path) -> Result<(), String> {
  match std::fs::remove_file(path) {
    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
    _ => Ok(()),
  }
}

/// Shares again what was shared when the app last quit. A share that cannot
/// start is taken off the list, and each one that is not shared again comes
/// back as a sentence for the window, so nothing is left out in silence.
/// The lock is taken for one share at a time, so the window's polls and the
/// user's commands are served between them.
pub fn restore(procs: &Mutex<Processes>, p: &Paths, zone: &str) -> (Vec<ShareInfo>, Vec<String>) {
  let file = path(&p.dir());
  if !p.net_key().is_file() {
    return Default::default();
  }
  let (wanted, refused) = match load(&file, zone) {
    Ok(l) => l,
    Err(e) => {
      return (
        vec![],
        vec![format!("the list of shared services could not be read: {e}")],
      );
    }
  };
  let mut done = Vec::new();
  let mut failed: Vec<String> = refused
    .iter()
    .map(|r| format!("{r} was not shared again: the name or the port is not valid"))
    .collect();
  let mut drop: Vec<String> = Vec::new();
  for (service, port) in &wanted {
    let started = match procs.lock() {
      Ok(mut procs) => procs.share(p, service, *port, zone),
      Err(e) => Err(e.to_string()),
    };
    match started {
      Ok(info) => done.push(info),
      Err(e) => {
        failed.push(format!("{service} (port {port}) was not shared again: {e}"));
        drop.push(service.clone());
      }
    }
  }
  if !drop.is_empty() || !refused.is_empty() {
    let r = update(&file, zone, |s| {
      for d in &drop {
        s.remove(d);
      }
      s.retain(|k, v| wanted.get(k) == Some(v));
    });
    if let Err(e) = r {
      failed.push(format!("the list of shared services could not be updated: {e}"));
    }
  }
  (done, failed)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::testutil::tmpdir;

  /// A home with a stand-in for ipvp expose: "bad" fails as expose does, any
  /// other service says it is exposing and stays up.
  fn fake(tag: &str, with_net_key: bool) -> (Paths, Mutex<Processes>) {
    use std::os::unix::fs::PermissionsExt;
    let home = tmpdir(tag);
    std::fs::create_dir_all(home.join(".ipvp")).unwrap();
    if with_net_key {
      std::fs::write(home.join(".ipvp/mesh.netkey"), "stand-in").unwrap();
    }
    let bin = home.join("fake-ipvp");
    std::fs::write(
      &bin,
      "#!/bin/sh\n[ \"$3\" = bad ] && { echo 'ipvp-expose: listen: address already in use' >&2; exit 1; }\n\
       echo \"✓ exposing ipvp://$3.x -> $5\"\nexec sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    let p = Paths {
      home,
      bin,
      ports: crate::daemon::Ports::with_offset(34000).unwrap(),
    };
    (p, Mutex::new(Processes::default()))
  }

  #[test]
  fn a_launch_shares_again_what_was_shared_and_says_what_it_could_not() {
    let (p, procs) = fake("restore", true);
    let f = path(&p.dir());
    std::fs::write(&f, r#"{"zone_id":"x","shares":{"web":3000,"bad":3001,"--to":3002}}"#).unwrap();
    let (done, failed) = restore(&procs, &p, "x");
    let names: Vec<_> = done.iter().map(|s| s.name.as_str()).collect();
    let mut procs = procs.into_inner().unwrap();
    let listed = procs.shares("x").len();
    procs.stop_all();
    assert_eq!(names, ["web.x"]);
    assert_eq!(listed, 1);
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(
      failed
        .iter()
        .any(|m| m.starts_with("bad (port 3001) was not shared again: ipvp-expose: listen")),
      "{failed:?}"
    );
    assert!(failed.iter().any(|m| m.contains("\"--to\"")), "{failed:?}");
    // What failed is off the list; what started stays on it, also after a quit.
    assert_eq!(load(&f, "x").unwrap(), (BTreeMap::from([("web".into(), 3000)]), vec![]));
    std::fs::remove_dir_all(p.home).unwrap();
  }

  #[test]
  fn without_a_private_network_nothing_is_shared_again() {
    let (p, procs) = fake("restore-open", false);
    add(&path(&p.dir()), "x", "web", 3000).unwrap();
    let (done, failed) = restore(&procs, &p, "x");
    let mut procs = procs.into_inner().unwrap();
    let listed = procs.shares("x").len();
    procs.stop_all();
    assert!(done.is_empty() && failed.is_empty() && listed == 0);
    std::fs::remove_dir_all(p.home).unwrap();
  }

  #[test]
  fn shares_come_back_until_they_are_stopped() {
    let d = tmpdir("saved");
    let f = path(&d);
    assert!(load(&f, "z1").unwrap().0.is_empty(), "no file, nothing to share");
    add(&f, "z1", "web", 3000).unwrap();
    add(&f, "z1", "api", 8080).unwrap();
    let (got, refused) = load(&f, "z1").unwrap();
    assert_eq!(got, BTreeMap::from([("api".into(), 8080), ("web".into(), 3000)]));
    assert!(refused.is_empty());
    remove(&f, "z1", "web").unwrap();
    assert_eq!(load(&f, "z1").unwrap().0, BTreeMap::from([("api".into(), 8080)]));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    clear(&f).unwrap();
    assert!(load(&f, "z1").unwrap().0.is_empty(), "a join empties the list");
    clear(&f).unwrap();
    std::fs::remove_dir_all(d).unwrap();
  }

  #[test]
  fn a_list_written_for_another_zone_is_not_shared() {
    let d = tmpdir("saved-zone");
    let f = path(&d);
    add(&f, "old", "web", 3000).unwrap();
    assert!(load(&f, "new").unwrap().0.is_empty());
    // The first share under the new zone_id replaces the old list.
    add(&f, "new", "api", 8080).unwrap();
    assert!(load(&f, "old").unwrap().0.is_empty());
    assert_eq!(load(&f, "new").unwrap().0, BTreeMap::from([("api".into(), 8080)]));
    std::fs::remove_dir_all(d).unwrap();
  }

  #[test]
  fn an_entry_the_share_form_would_refuse_is_not_shared() {
    let d = tmpdir("saved-bad");
    let f = path(&d);
    std::fs::write(&f, r#"{"zone_id":"z1","shares":{"--to":80,"Web":81,"ok":82,"nul":0}}"#).unwrap();
    let (got, refused) = load(&f, "z1").unwrap();
    assert_eq!(got, BTreeMap::from([("ok".into(), 82)]));
    assert_eq!(refused.len(), 3, "{refused:?}");
    std::fs::write(&f, "not json").unwrap();
    assert!(load(&f, "z1").is_err(), "a broken file is reported, not taken as empty");
    std::fs::remove_dir_all(d).unwrap();
  }
}
