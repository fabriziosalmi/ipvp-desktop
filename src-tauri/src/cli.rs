//! The `ipvp` a terminal on this Mac runs, next to the one the app bundles.
//!
//! A daemon started from the terminal is one the app attaches to, so a terminal
//! `ipvp` of another version is worth a line in Settings.

use serde::Serialize;
use std::cmp::Ordering;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where Homebrew links its commands. An app opened from the Finder gets a PATH
/// that holds neither, so they are looked at after the PATH it has.
pub const BREW_BINS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// How to bring a Homebrew `ipvp` to the app's version.
const BREW_UPGRADE: &str = "brew upgrade fabriziosalmi/ipvp/ipvp";

/// How long Settings waits for an `ipvp version`: the first run of a program macOS
/// has not seen yet waits for its check (0.2-0.4 s measured for a new script, more
/// under load).
pub const ANSWER_WITHIN: Duration = Duration::from_secs(5);

#[derive(Serialize, Debug, PartialEq)]
pub struct Cli {
  /// Where it was found, as found (a Homebrew link, not its target).
  pub path: String,
  /// The first line of its `ipvp version`, or empty when it did not answer.
  pub version: String,
  /// Its version against the app's, in words.
  pub note: String,
  /// Whether it is the app's version.
  pub same: bool,
}

/// The first executable `ipvp` in the absolute folders of `path_var`, then in
/// `extra`, that is not the `bundled` binary itself.
pub fn find(path_var: &str, extra: &[&str], bundled: &Path) -> Option<PathBuf> {
  let bundled = bundled.canonicalize().ok();
  path_var
    .split(':')
    // A relative folder names a different place in each folder the app runs from.
    .filter(|d| d.starts_with('/'))
    .chain(extra.iter().copied())
    .map(|d| Path::new(d).join("ipvp"))
    .find(|p| executable(p) && (bundled.is_none() || p.canonicalize().ok() != bundled))
}

fn executable(p: &Path) -> bool {
  p.metadata()
    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The first line `bin version` prints, waited for at most `within`: the app passes
/// [`ANSWER_WITHIN`].
pub fn version_of(bin: &Path, within: Duration) -> Result<String, String> {
  let mut c = Command::new(bin)
    .arg("version")
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .map_err(|e| format!("ipvp version: {e}"))?;
  let deadline = Instant::now() + within;
  let status = loop {
    match c.try_wait() {
      Ok(Some(st)) => break st,
      Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
      _ => {
        let _ = c.kill();
        let _ = c.wait();
        return Err(format!("ipvp version did not answer within {} s", within.as_secs()));
      }
    }
  };
  let mut out = String::new();
  if let Some(mut so) = c.stdout.take() {
    let _ = so.read_to_string(&mut out);
  }
  let line = out.lines().next().unwrap_or("").trim().to_string();
  if !status.success() || line.is_empty() {
    return Err(format!("ipvp version: {status}"));
  }
  Ok(line)
}

/// The x.y.z of a line such as "ipvp 0.12.1 (0728678)".
fn number(line: &str) -> Option<(u64, u64, u64)> {
  let v = line.split_whitespace().nth(1)?;
  let v = v.strip_prefix('v').unwrap_or(v);
  let mut parts = v.split('.').map(|p| {
    let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u64>().ok()
  });
  let n = (parts.next()??, parts.next()??, parts.next()??);
  Some(n)
}

/// The terminal's `ipvp`, if there is one, against the app's `ipvp version` line,
/// its answer waited for at most `within`.
pub fn describe(path_var: &str, extra: &[&str], bundled: &Path, app_line: &str, within: Duration) -> Option<Cli> {
  let found = find(path_var, extra, bundled)?;
  let path = found.to_string_lossy().into_owned();
  let line = match version_of(&found, within) {
    Ok(l) => l,
    Err(e) => {
      return Some(Cli {
        path,
        version: String::new(),
        note: format!("it did not answer: {e}"),
        same: false,
      });
    }
  };
  let app = number(app_line);
  let brew = found
    .canonicalize()
    .is_ok_and(|p| p.to_string_lossy().contains("/Cellar/"));
  let (same, note) = match (number(&line), app) {
    (Some(c), Some(a)) => match c.cmp(&a) {
      Ordering::Equal => (true, "the app's version".to_string()),
      Ordering::Less if brew => (false, format!("older than the app's {}: {BREW_UPGRADE}", dotted(a))),
      Ordering::Less => (false, format!("older than the app's {}", dotted(a))),
      Ordering::Greater => (false, format!("newer than the app's {}", dotted(a))),
    },
    _ => (false, format!("not a version the app can compare with its {app_line}")),
  };
  Some(Cli {
    path,
    version: line,
    note,
    same,
  })
}

fn dotted((a, b, c): (u64, u64, u64)) -> String {
  format!("{a}.{b}.{c}")
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  /// A folder `<dir>/<name>` holding an `ipvp` that prints `line` for `ipvp version`.
  fn fake(dir: &Path, name: &str, line: &str) -> PathBuf {
    let d = dir.join(name);
    fs::create_dir_all(&d).unwrap();
    let bin = d.join("ipvp");
    fs::write(&bin, format!("#!/bin/sh\n[ \"$1\" = version ] && echo '{line}'\n")).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    d
  }

  fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ipvp-cli-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
  }

  const APP: &str = "ipvp 0.12.1 (0728678)";

  /// The wait for a fake `ipvp` that answers: only a guard against a hang, since
  /// these tests are not about time. Each test writes new scripts, and the first run
  /// of each waits for macOS to check it: past 5 s, and whole runs of 35-50 s, with
  /// nine runs of these tests at once. [`ANSWER_WITHIN`] is kept for the one that hangs.
  const ANSWERS: Duration = Duration::from_secs(300);

  #[test]
  fn the_first_ipvp_on_the_path_is_found_then_homebrews() {
    let t = tmp("find");
    let a = fake(&t, "a", APP);
    let b = fake(&t, "b", APP);
    fs::create_dir_all(t.join("empty")).unwrap();
    let path = format!("relative:{}:{}:{}", t.join("empty").display(), a.display(), b.display());
    let bundled = t.join("bundled");
    assert_eq!(find(&path, &[], &bundled), Some(a.join("ipvp")));
    // A GUI app's PATH holds no Homebrew folder: the extra ones are looked at.
    let extra = [b.to_str().unwrap()];
    assert_eq!(find("/usr/bin:/bin", &extra, &bundled), Some(b.join("ipvp")));
    assert_eq!(find("/usr/bin:/bin", &[], &bundled), None);
    let _ = fs::remove_dir_all(&t);
  }

  #[test]
  fn the_bundled_binary_and_files_that_do_not_run_are_skipped() {
    let t = tmp("skip");
    let a = fake(&t, "a", APP);
    let b = fake(&t, "b", APP);
    let c = t.join("c");
    fs::create_dir_all(&c).unwrap();
    fs::write(c.join("ipvp"), "not a program").unwrap();
    let path = format!("{}:{}:{}", c.display(), a.display(), b.display());
    // The app's own binary on the PATH is not the terminal's.
    assert_eq!(find(&path, &[], &a.join("ipvp")), Some(b.join("ipvp")));
    let _ = fs::remove_dir_all(&t);
  }

  #[test]
  fn versions_are_compared_by_their_numbers() {
    let t = tmp("cmp");
    let bundled = t.join("bundled");
    let same = fake(&t, "same", "ipvp 0.12.1 (abcdef0)");
    let got = describe(same.to_str().unwrap(), &[], &bundled, APP, ANSWERS).unwrap();
    assert!(got.same, "{got:?}");
    assert_eq!(got.version, "ipvp 0.12.1 (abcdef0)");
    assert_eq!(got.note, "the app's version");

    let old = fake(&t, "old", "ipvp 0.9.12 (1111111)");
    let got = describe(old.to_str().unwrap(), &[], &bundled, APP, ANSWERS).unwrap();
    assert!(!got.same);
    // 0.9.12 is older than 0.12.1: numbers, not text, are compared.
    assert_eq!(got.note, "older than the app's 0.12.1");

    let new = fake(&t, "new", "ipvp 0.13.0 (2222222)");
    let got = describe(new.to_str().unwrap(), &[], &bundled, APP, ANSWERS).unwrap();
    assert_eq!((got.same, got.note.as_str()), (false, "newer than the app's 0.12.1"));

    let odd = fake(&t, "odd", "ipvp dev");
    let got = describe(odd.to_str().unwrap(), &[], &bundled, APP, ANSWERS).unwrap();
    assert!(!got.same);
    assert!(
      got.note.starts_with("not a version the app can compare"),
      "{}",
      got.note
    );
    let _ = fs::remove_dir_all(&t);
  }

  #[test]
  fn an_older_homebrew_ipvp_is_told_how_to_upgrade() {
    let t = tmp("brew");
    let cellar = fake(&t, "Cellar/ipvp/0.12.0/bin", "ipvp 0.12.0 (3333333)");
    let bin = t.join("bin");
    fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(cellar.join("ipvp"), bin.join("ipvp")).unwrap();
    let got = describe(bin.to_str().unwrap(), &[], &t.join("bundled"), APP, ANSWERS).unwrap();
    assert_eq!(got.path, bin.join("ipvp").to_string_lossy());
    assert_eq!(got.note, format!("older than the app's 0.12.1: {BREW_UPGRADE}"));
    let _ = fs::remove_dir_all(&t);
  }

  #[test]
  fn an_ipvp_that_does_not_answer_is_said_so_within_5_s() {
    let t = tmp("hang");
    let d = t.join("hang");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("ipvp"), "#!/bin/sh\nexec sleep 30\n").unwrap();
    fs::set_permissions(d.join("ipvp"), fs::Permissions::from_mode(0o755)).unwrap();
    let t0 = Instant::now();
    let got = describe(d.to_str().unwrap(), &[], &t.join("bundled"), APP, ANSWER_WITHIN).unwrap();
    assert!(
      t0.elapsed() < ANSWER_WITHIN + Duration::from_secs(1),
      "{:?}",
      t0.elapsed()
    );
    assert!(!got.same);
    assert_eq!(got.note, "it did not answer: ipvp version did not answer within 5 s");
    let _ = fs::remove_dir_all(&t);
  }
}
