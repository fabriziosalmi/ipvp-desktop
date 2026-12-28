//! The TCP ports a program of this Mac listens on, for the Share form to offer.
//! A port is offered when `ipvp expose --to 127.0.0.1:<port>` can reach it, it is
//! below the ephemeral range, and its program is not part of macOS or ipvp.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// macOS hands out ports from here up to programs that ask for any port, so
/// a port there is not a service someone started on purpose.
const EPHEMERAL: u16 = 49152;

/// Programs under these folders are part of macOS (AirPlay on 5000 and 7000).
const SYSTEM: [&str; 3] = ["/System/", "/usr/libexec/", "/usr/sbin/"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Listener {
  pub port: u16,
  /// The program's name, as lsof gives it.
  pub program: String,
  /// The service name the Share form suggests for it.
  pub name: String,
}

/// A service name made from a program's name: `Code Helper` gives `code-helper`.
pub fn suggest(program: &str) -> String {
  let mut s = String::new();
  for c in program.to_lowercase().chars() {
    if c.is_ascii_lowercase() || c.is_ascii_digit() {
      s.push(c);
    } else if !s.is_empty() && !s.ends_with('-') {
      s.push('-');
    }
  }
  s.truncate(63);
  let s = s.trim_matches('-');
  if s.is_empty() { "app".into() } else { s.into() }
}

/// The listeners in `lsof -F pcn` output: pid, name and address per socket.
/// Returns (pid, program, port) for each port reachable at 127.0.0.1, once.
pub fn parse(lsof: &str) -> Vec<(u32, String, u16)> {
  let (mut pid, mut program) = (0, String::new());
  let mut seen = BTreeSet::new();
  let mut out = vec![];
  for line in lsof.lines() {
    let (tag, val) = line.split_at(line.len().min(1));
    match tag {
      "p" => pid = val.parse().unwrap_or(0),
      "c" => program = val.to_string(),
      "n" => {
        let Some((addr, port)) = val.rsplit_once(':') else {
          continue;
        };
        let Ok(port) = port.parse::<u16>() else { continue };
        if (addr == "127.0.0.1" || addr == "*") && port < EPHEMERAL && seen.insert(port) {
          out.push((pid, program.clone(), port));
        }
      }
      _ => {}
    }
  }
  out
}

/// The listeners to offer, from `parse` and the path of each pid's program.
pub fn offer(found: Vec<(u32, String, u16)>, paths: &BTreeMap<u32, String>) -> Vec<Listener> {
  let mut out: Vec<Listener> = found
    .into_iter()
    .filter(|(pid, program, _)| {
      program != "ipvp" && paths.get(pid).is_some_and(|p| !SYSTEM.iter().any(|s| p.starts_with(s)))
    })
    .map(|(_, program, port)| Listener {
      port,
      name: suggest(&program),
      program,
    })
    .collect();
  out.sort_by_key(|l| l.port);
  // Two ports of one program would get the same name, and the second share
  // would be refused: each of them carries its port instead.
  let mut count = BTreeMap::new();
  for l in &out {
    *count.entry(l.name.clone()).or_insert(0) += 1;
  }
  for l in &mut out {
    if count[&l.name] > 1 {
      let port = format!("-{}", l.port);
      l.name.truncate(63 - port.len());
      l.name = format!("{}{port}", l.name.trim_end_matches('-'));
    }
  }
  out
}

/// The listeners of this Mac now: lsof, then ps for the paths of their programs.
pub fn now() -> Result<Vec<Listener>, String> {
  let run = |cmd: &str, args: &[&str]| {
    Command::new(cmd)
      .args(args)
      .output()
      .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
      .map_err(|e| format!("{cmd}: {e}"))
  };
  // lsof exits 1 when nothing listens: its output decides, not its status.
  let found = parse(&run("/usr/sbin/lsof", &["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpcn"])?);
  if found.is_empty() {
    return Ok(vec![]);
  }
  let pids: BTreeSet<String> = found.iter().map(|(p, _, _)| p.to_string()).collect();
  let list = pids.into_iter().collect::<Vec<_>>().join(",");
  let ps = run("/bin/ps", &["-o", "pid=,comm=", "-p", &list])?;
  let paths = ps
    .lines()
    .filter_map(|l| {
      let (pid, path) = l.trim_start().split_once(' ')?;
      Some((pid.parse().ok()?, path.trim().to_string()))
    })
    .collect();
  Ok(offer(found, &paths))
}

#[cfg(test)]
mod tests {
  use super::*;

  const LSOF: &str = "p650\ncrapportd\nf10\nn*:52470\np684\ncControlCenter\nf9\nn*:7000\nf10\nn*:7000\nf11\nn[::]:7000\n\
p900\ncnode\nf20\nn127.0.0.1:3000\nf21\nn[::1]:3000\np901\ncCode Helper (Plugin)\nf5\nn127.0.0.1:19896\n\
p902\ncipvp\nf3\nn127.0.0.1:7358\np903\ncpython3.12\nf4\nn192.168.1.5:8000\nf6\nn[::1]:8001\nf7\nn*:8002\n";

  #[test]
  fn a_port_is_offered_once_when_127_0_0_1_reaches_it_below_the_ephemeral_range() {
    let found = parse(LSOF);
    let ports: Vec<u16> = found.iter().map(|(_, _, p)| *p).collect();
    assert_eq!(ports, vec![7000, 3000, 19896, 7358, 8002]);
    assert_eq!(found[1], (900, "node".to_string(), 3000));
  }

  #[test]
  fn programs_of_macos_and_ipvp_are_not_offered() {
    let paths = BTreeMap::from([
      (
        684,
        "/System/Library/CoreServices/ControlCenter.app/Contents/MacOS/ControlCenter".to_string(),
      ),
      (900, "/opt/homebrew/bin/node".to_string()),
      (
        901,
        "/Applications/Visual Studio Code.app/Contents/MacOS/Code Helper (Plugin)".to_string(),
      ),
      (902, "/Applications/IPVP.app/Contents/MacOS/ipvp".to_string()),
    ]);
    let names: Vec<(u16, String)> = offer(parse(LSOF), &paths)
      .into_iter()
      .map(|l| (l.port, l.name))
      .collect();
    // 8002's pid has no path: a program ps did not find is not offered either.
    assert_eq!(names, vec![(3000, "node".into()), (19896, "code-helper-plugin".into())]);
  }

  #[test]
  fn two_ports_of_one_program_are_offered_under_two_names() {
    let lsof = "p1\ncbun\nf1\nn127.0.0.1:26688\np2\ncbun\nf1\nn127.0.0.1:45886\np3\ncnode\nf1\nn127.0.0.1:3000\n";
    let long = "x".repeat(70);
    let lsof = format!("{lsof}p4\nc{long}\nf1\nn127.0.0.1:4000\np5\nc{long}\nf1\nn127.0.0.1:4001\n");
    let paths = (1..=5).map(|p| (p, format!("/opt/bin/p{p}"))).collect();
    let names: Vec<String> = offer(parse(&lsof), &paths).into_iter().map(|l| l.name).collect();
    let x = "x".repeat(58);
    assert_eq!(
      names,
      [
        "node".into(),
        format!("{x}-4000"),
        format!("{x}-4001"),
        "bun-26688".into(),
        "bun-45886".into()
      ]
    );
    for n in &names {
      assert_eq!(crate::names::label(n).as_deref(), Ok(n.as_str()));
    }
  }

  #[test]
  fn a_suggested_name_is_one_the_share_form_takes() {
    for (program, want) in [
      ("node", "node"),
      ("Code Helper (Plugin)", "code-helper-plugin"),
      ("python3.12", "python3-12"),
      ("--", "app"),
      ("über", "ber"),
    ] {
      assert_eq!(suggest(program), want);
      assert_eq!(crate::names::label(want).as_deref(), Ok(want));
    }
    assert_eq!(suggest(&"a".repeat(80)).len(), 63);
  }
}
