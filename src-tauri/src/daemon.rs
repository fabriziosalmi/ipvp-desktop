//! The ipvp processes the app runs: `ipvp up` (unless one already answers on the
//! metrics port) and one `ipvp expose` per shared service. Every process is a
//! child of the app, started with an argument vector and never through a shell,
//! and is stopped when the app quits.

use serde::Serialize;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// The local ports of `ipvp up`: its defaults, or all of them moved by one
/// offset so a second instance can run on the same Mac.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ports {
  pub ctrl: u16,
  pub dns: u16,
  pub proxy: u16,
  pub metrics: u16,
}

impl Ports {
  pub fn with_offset(offset: u16) -> Result<Ports, String> {
    let moved = |p: u16| {
      p.checked_add(offset)
        .ok_or(format!("port offset {offset} is too large"))
    };
    Ok(Ports {
      ctrl: moved(7357)?,
      dns: moved(5354)?,
      proxy: moved(7380)?,
      metrics: moved(7358)?,
    })
  }
  pub fn proxy_url(&self) -> String {
    format!("http://127.0.0.1:{}", self.proxy)
  }
}

/// Where ipvp keeps its files for this app: `$HOME/.ipvp`, or the folder named by
/// IPVP_DESKTOP_HOME (a second profile on the same Mac).
#[derive(Clone)]
pub struct Paths {
  pub home: PathBuf,
  pub bin: PathBuf,
  pub ports: Ports,
}

impl Paths {
  pub fn dir(&self) -> PathBuf {
    self.home.join(".ipvp")
  }
  pub fn root_key(&self) -> PathBuf {
    self.dir().join("root.key")
  }
  pub fn net_key(&self) -> PathBuf {
    self.dir().join("mesh.netkey")
  }

  fn command(&self, args: &[&str]) -> Command {
    let mut c = Command::new(&self.bin);
    c.args(args).env("HOME", &self.home).env("NO_COLOR", "1");
    c
  }
}

/// The ipvp binary bundled next to the app executable (Tauri puts sidecars in
/// Contents/MacOS), or IPVP_BIN.
pub fn bundled_ipvp() -> Result<PathBuf, String> {
  if let Ok(p) = std::env::var("IPVP_BIN") {
    return Ok(p.into());
  }
  let exe = std::env::current_exe().map_err(|e| e.to_string())?;
  let p = exe.parent().ok_or("no executable directory")?.join("ipvp");
  if p.is_file() {
    Ok(p)
  } else {
    Err(format!("the bundled ipvp is missing at {}", p.display()))
  }
}

/// Creates a private identity on first launch; leaves an existing one alone.
pub fn ensure_identity(p: &Paths) -> Result<bool, String> {
  if p.root_key().is_file() {
    return Ok(false);
  }
  let out = p.command(&["init", "--private"]).output().map_err(|e| e.to_string())?;
  if !out.status.success() {
    return Err(format!(
      "ipvp init failed: {}",
      String::from_utf8_lossy(&out.stderr).trim()
    ));
  }
  Ok(true)
}

/// This machine's ids as the bundled ipvp computes them (`ipvp id --json`, ipvp
/// 0.9.1 and later), so the app never derives a zone_id or a net_id itself.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct Identity {
  pub zone_id: String,
  /// None in an open network.
  pub net_id: Option<String>,
}

pub fn identity(p: &Paths) -> Result<Identity, String> {
  let key = p.root_key().to_string_lossy().into_owned();
  // An empty --net-key is an open network: pass the file only when it exists.
  let nk = p.net_key();
  let nk = if nk.is_file() {
    nk.to_string_lossy().into_owned()
  } else {
    String::new()
  };
  let out = p
    .command(&["id", "--json", "--key", &key, "--net-key", &nk])
    .output()
    .map_err(|e| e.to_string())?;
  if !out.status.success() {
    return Err(format!(
      "ipvp id failed: {}",
      String::from_utf8_lossy(&out.stderr).trim()
    ));
  }
  serde_json::from_slice(&out.stdout).map_err(|e| format!("ipvp id printed no identity: {e}"))
}

/// GET /status from the daemon's metrics listener, as JSON. None when nothing
/// answers there.
pub fn status(ports: &Ports) -> Option<serde_json::Value> {
  get_json(ports, "/status")
}

/// One service of the network, as the daemon's GET /services lists it.
#[derive(Clone, Debug, serde::Deserialize, Serialize)]
pub struct Service {
  pub name: String,
  /// The zone_id of the key that publishes it: the device.
  pub root_zone: String,
  pub proto: String,
  pub endpoints: Vec<String>,
}

#[derive(Clone, Debug, serde::Deserialize, Serialize)]
pub struct Services {
  pub peers: u32,
  pub services: Vec<Service>,
}

impl Services {
  /// The devices other than this Mac (`zone`) that publish at least one service.
  /// A device that publishes nothing is not in the list, so it is not counted.
  pub fn other_devices(&self, zone: &str) -> usize {
    let devices: std::collections::BTreeSet<&str> = self
      .services
      .iter()
      .map(|s| s.root_zone.as_str())
      .filter(|z| *z != zone)
      .collect();
    devices.len()
  }
}

/// The services the daemon knows (ipvp 0.10.0 and later). None when it does not
/// answer or is older. Names come from other devices of the network: only those
/// the app would accept in its Open form reach the page.
pub fn services(ports: &Ports) -> Option<Services> {
  Some(accepted(serde_json::from_value(get_json(ports, "/services")?).ok()?))
}

/// Keeps the services whose name the Open form takes unchanged.
fn accepted(mut s: Services) -> Services {
  s.services
    .retain(|x| crate::names::service_name(&x.name).is_ok_and(|n| n == x.name));
  s
}

/// GET <path> from the daemon's metrics listener, as JSON. None when nothing
/// answers on the port, the reply is not a 200, or the body is not JSON.
fn get_json(ports: &Ports, path: &str) -> Option<serde_json::Value> {
  let addr = SocketAddr::from(([127, 0, 0, 1], ports.metrics));
  let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok()?;
  s.set_read_timeout(Some(Duration::from_millis(800))).ok()?;
  s.write_all(format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
    .ok()?;
  let mut buf = Vec::new();
  s.take(1 << 20).read_to_end(&mut buf).ok()?;
  let text = String::from_utf8_lossy(&buf);
  let (head, body) = text.split_once("\r\n\r\n")?;
  if !head.starts_with("HTTP/1.") || !head.split_whitespace().nth(1).is_some_and(|c| c == "200") {
    return None;
  }
  serde_json::from_str(body).ok()
}

/// Something accepts a TCP connection on 127.0.0.1:<port> (a refused port
/// answers at once).
pub fn answers(port: u16) -> bool {
  let addr = SocketAddr::from(([127, 0, 0, 1], port));
  TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

/// What Open would meet behind a name, found before a window opens.
#[derive(Debug, PartialEq)]
pub enum Reach {
  /// The tunnel stayed open: something answers behind the name (or the device
  /// closed it too late to tell, and the page will say so).
  Open,
  /// The device took the connection and closed it at once: nothing answers on
  /// the port behind the name.
  NothingBehind,
  /// The proxy could not reach the device, with the reason in plain words.
  Unreachable(String),
}

/// Asks this Mac's proxy for a tunnel to <name>.ipvp and sends nothing through
/// it, so the service gets no request. The proxy resolves the name, dials the
/// device with its pinned key and proves the net_key; the device then dials its
/// own port and drops the tunnel at once when nothing answers there. A tunnel
/// still open after as long again as it took to set up (100 ms to 1 s) is open.
pub fn reach(ports: &Ports, name: &str) -> Reach {
  let addr = SocketAddr::from(([127, 0, 0, 1], ports.proxy));
  let started = Instant::now();
  let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
    return Reach::Unreachable("ipvp is not running on this Mac".into());
  };
  let target = format!("{name}.ipvp:80");
  let asked = s.set_read_timeout(Some(Duration::from_secs(20))).and_then(|_| {
    s.write_all(format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nConnection: close\r\n\r\n").as_bytes())
  });
  if asked.is_err() {
    return Reach::Unreachable("ipvp on this Mac did not take the request".into());
  }
  let mut buf = Vec::new();
  let mut chunk = [0u8; 1024];
  let head_end = loop {
    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
      break i + 4;
    }
    match s.read(&mut chunk) {
      Ok(n) if n > 0 && buf.len() < 8192 => buf.extend_from_slice(&chunk[..n]),
      _ => return Reach::Unreachable("ipvp on this Mac gave no answer".into()),
    }
  };
  let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
  let code = head.split_whitespace().nth(1).unwrap_or("");
  if code != "200" {
    // The handler answers and closes (Connection: close): the body is its reason.
    let mut body = buf[head_end..].to_vec();
    let _ = (&mut s).take(4096).read_to_end(&mut body);
    return Reach::Unreachable(unreachable_why(name, &String::from_utf8_lossy(&body)));
  }
  let window = started
    .elapsed()
    .clamp(Duration::from_millis(100), Duration::from_secs(1));
  let _ = s.set_read_timeout(Some(window));
  match s.read(&mut chunk) {
    Ok(0) => Reach::NothingBehind,
    Ok(_) => Reach::Open,
    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Reach::Open,
    Err(_) => Reach::NothingBehind,
  }
}

/// The proxy's reason (ipvp proxy.go, pinned by ipvp.lock), in a user's words.
fn unreachable_why(name: &str, body: &str) -> String {
  if body.contains("resolve failed") {
    format!(
      "{name} is not in this network: the device that shares it is off or out of reach, or this Mac is in another network"
    )
  } else if body.contains("pinned dial failed") {
    format!("the device that shares {name} does not answer: it may be asleep or on another network")
  } else if body.contains("expose greeting failed") {
    format!("the device that shares {name} refused this Mac: the two are not in the same private network")
  } else {
    format!("ipvp could not reach {name}: {}", body.trim())
  }
}

pub struct Share {
  pub port: u16,
  child: Child,
  /// Nothing answered on the port the last time the app looked.
  idle: bool,
  /// The last line ipvp expose wrote to stderr: its error, when it fails.
  last: Arc<Mutex<String>>,
  /// Why the process ended: the share stays on the list, stopped, until it is
  /// restarted or stopped by hand.
  ended: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ShareInfo {
  pub service: String,
  pub port: u16,
  pub name: String,
  /// Nothing answers on 127.0.0.1:<port>: the name is published, but Open finds
  /// nothing behind it.
  pub idle: bool,
  /// ipvp expose ended on its own: why, with the last line it printed.
  pub stopped: Option<String>,
}

#[derive(Default)]
pub struct Processes {
  daemon: Option<Child>,
  pub attached: bool,
  shares: BTreeMap<String, Share>,
  /// Lists the pids of our children, so a launch after a crash can stop them.
  pidfile: Option<PathBuf>,
  /// The Settings that change the arguments of `ipvp up` and `ipvp expose`.
  pub reach: crate::reach::Settings,
  /// Set as the app quits: from then on nothing starts `ipvp up` again.
  pub quitting: bool,
  /// Why the last start of `ipvp up` again failed, for the window.
  pub daemon_error: Option<String>,
  /// No new start of `ipvp up` before this, after one failed.
  retry_at: Option<Instant>,
}

/// What `keep_daemon` found.
#[derive(Debug, PartialEq)]
pub enum Kept {
  /// A daemon answers, or ours still runs.
  Running,
  /// None answered; a new one was started and answers.
  Started,
  /// None answered and the new one did not start; the reason is in `daemon_error`.
  Failed,
  /// None answers, and the last start failed less than `RETRY` ago.
  Waiting,
}

/// The pause after a start of `ipvp up` that failed, before the next one.
pub const RETRY: Duration = Duration::from_secs(5);

/// The arguments of `ipvp up`: this app's ports, multicast, the net_key once
/// there is one, and the peers of Settings.
fn up_args(p: &Paths, reach: &crate::reach::Settings) -> Vec<String> {
  let mut args: Vec<String> = vec![
    "up".into(),
    "--mcast".into(),
    "--ctrl".into(),
    format!(":{}", p.ports.ctrl),
    "--dns".into(),
    format!("127.0.0.1:{}", p.ports.dns),
    "--proxy".into(),
    format!("127.0.0.1:{}", p.ports.proxy),
    "--metrics".into(),
    format!("127.0.0.1:{}", p.ports.metrics),
  ];
  let nk = p.net_key();
  if nk.is_file() {
    args.extend(["--net-key".into(), nk.to_string_lossy().into_owned()]);
  }
  if !reach.peers.is_empty() {
    args.extend(["--peers".into(), reach.peers.join(",")]);
  }
  args
}

/// The arguments of `ipvp expose` for 127.0.0.1:<port>: the record goes straight
/// to this Mac's daemon, whatever its ports, and with the Tailscale switch on it
/// also names this Mac's Tailscale addresses.
fn expose_args(p: &Paths, reach: &crate::reach::Settings, service: &str, port: u16) -> Vec<String> {
  let mut args: Vec<String> = vec![
    "expose".into(),
    "--service".into(),
    service.into(),
    "--to".into(),
    format!("127.0.0.1:{port}"),
    "--net-key".into(),
    p.net_key().to_string_lossy().into_owned(),
    "--peers".into(),
    format!("127.0.0.1:{}", p.ports.ctrl),
  ];
  if reach.tailnet {
    args.push("--tailnet".into());
  }
  args
}

/// Stops the ipvp processes a previous run of the app left behind (it crashed or
/// was killed before it could stop them). A pid is stopped only while it still
/// runs our ipvp binary, so a reused pid is left alone.
pub fn reap_orphans(pidfile: &Path, bin: &Path) -> usize {
  let Ok(text) = std::fs::read_to_string(pidfile) else {
    return 0;
  };
  let mut stopped = Vec::new();
  for pid in text.lines().filter_map(|l| l.trim().parse::<u32>().ok()) {
    if runs(pid, bin) {
      let _ = Command::new("/bin/kill").args(["-TERM", &pid.to_string()]).status();
      stopped.push(pid);
    }
  }
  let _ = std::fs::remove_file(pidfile);
  // Wait until they are gone, not until a port closes: `ipvp up` closes its
  // metrics port before it releases the control port and saves its state.
  let deadline = Instant::now() + Duration::from_secs(3);
  while stopped.iter().any(|&p| runs(p, bin)) && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(50));
  }
  for &pid in stopped.iter().filter(|&&p| runs(p, bin)) {
    let _ = Command::new("/bin/kill").args(["-KILL", &pid.to_string()]).status();
  }
  stopped.len()
}

/// Whether `pid` is alive and runs our ipvp binary: its command line is that
/// path, alone or followed by arguments. A path that only starts with it, such
/// as the app's own `.../MacOS/ipvp-desktop`, is another program, and this
/// process is never one of its own orphans.
fn runs(pid: u32, bin: &Path) -> bool {
  if pid == std::process::id() {
    return false;
  }
  let bin = bin.to_string_lossy();
  Command::new("/bin/ps")
    .args(["-p", &pid.to_string(), "-o", "command="])
    .output()
    .is_ok_and(|o| {
      let cmd = String::from_utf8_lossy(&o.stdout);
      let cmd = cmd.trim_end();
      cmd == bin || cmd.strip_prefix(&*bin).is_some_and(|rest| rest.starts_with(' '))
    })
}

impl Processes {
  pub fn with_pidfile(pidfile: PathBuf) -> Self {
    Processes {
      pidfile: Some(pidfile),
      ..Default::default()
    }
  }

  fn save_pids(&self) {
    let Some(f) = &self.pidfile else { return };
    let pids: Vec<String> = self
      .daemon
      .iter()
      .chain(self.shares.values().filter(|s| s.ended.is_none()).map(|s| &s.child))
      .map(|c| c.id().to_string())
      .collect();
    let _ = std::fs::write(f, pids.join("\n") + "\n");
  }

  /// Runs `ipvp up` unless a daemon already answers; waits until /status does.
  pub fn start_daemon(&mut self, p: &Paths, log: &Path) -> Result<(), String> {
    if self.daemon.is_some() {
      return Ok(());
    }
    if status(&p.ports).is_some() {
      self.attached = true;
      return Ok(());
    }
    let args = up_args(p, &self.reach);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // Where this start begins in the log, for its last line if it fails.
    let from = std::fs::metadata(log).map(|m| m.len()).unwrap_or(0);
    // Append: a process from a previous run may still hold the file open.
    let logf = std::fs::OpenOptions::new()
      .create(true)
      .append(true)
      .open(log)
      .map_err(|e| format!("log {}: {e}", log.display()))?;
    let errf = logf.try_clone().map_err(|e| e.to_string())?;
    let child = p
      .command(&args)
      .stdin(Stdio::null())
      .stdout(logf)
      .stderr(errf)
      .spawn()
      .map_err(|e| format!("start ipvp up: {e}"))?;
    self.daemon = Some(child);
    self.save_pids();
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
      if status(&p.ports).is_some() {
        return Ok(());
      }
      if let Some(c) = self.daemon.as_mut()
        && let Ok(Some(code)) = c.try_wait()
      {
        self.daemon = None;
        let why = last_line_since(log, from).unwrap_or_else(|| format!("see {}", log.display()));
        return Err(format!("ipvp up exited ({code}): {why}"));
      }
      std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
      "ipvp up did not answer on 127.0.0.1:{} within 8s: see {}",
      p.ports.metrics,
      log.display()
    ))
  }

  /// Starts `ipvp up` again once nothing answers on this app's ports: its own
  /// daemon ended, or the one started outside the app was stopped. Ours, while it
  /// runs, is left alone. A failed start is tried again after `RETRY`.
  pub fn keep_daemon(&mut self, p: &Paths, log: &Path, now: Instant) -> Kept {
    if self.quitting {
      return Kept::Running;
    }
    if let Some(c) = self.daemon.as_mut() {
      if let Ok(None) = c.try_wait() {
        return Kept::Running;
      }
      self.daemon = None;
      self.save_pids();
    }
    if status(&p.ports).is_some() {
      // Ours ended and another daemon answers: the app now uses that one.
      self.attached = true;
      return Kept::Running;
    }
    if self.retry_at.is_some_and(|t| now < t) {
      return Kept::Waiting;
    }
    self.attached = false;
    match self.start_daemon(p, log) {
      Ok(()) => {
        self.retry_at = None;
        self.daemon_error = None;
        Kept::Started
      }
      Err(e) => {
        // A daemon that started but did not answer in time is stopped, so the next try starts clean.
        self.stop_daemon();
        self.retry_at = Some(now + RETRY);
        self.daemon_error = Some(e);
        Kept::Failed
      }
    }
  }

  pub fn stop_daemon(&mut self) {
    if let Some(mut c) = self.daemon.take() {
      stop(&mut c);
    }
    self.save_pids();
  }

  /// Publishes 127.0.0.1:<port> as <service>.<zone_id>. Returns once ipvp says
  /// it is exposing, or with its error message.
  pub fn share(&mut self, p: &Paths, service: &str, port: u16, zone: &str) -> Result<ShareInfo, String> {
    if self.shares.contains_key(service) {
      return Err(format!("{service} is already shared"));
    }
    let args = expose_args(p, &self.reach, service, port);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut child = p
      .command(&args)
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .map_err(|e| format!("start ipvp expose: {e}"))?;
    let (tx, rx) = mpsc::channel::<String>();
    let last = Arc::new(Mutex::new(String::new()));
    for (pipe, last) in [
      (child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), None),
      (
        child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
        Some(last.clone()),
      ),
    ]
    .into_iter()
    .filter_map(|(p, l)| Some((p?, l)))
    {
      let tx = tx.clone();
      std::thread::spawn(move || {
        // Read to the end, also once share() has returned and nobody receives:
        // ipvp expose is a node of the network and logs a line for each record
        // it is sent, and a write to a closed pipe kills it (SIGPIPE).
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
          if !line.trim().is_empty()
            && let Some(Ok(mut l)) = last.as_ref().map(|l| l.lock())
          {
            l.clone_from(&line);
          }
          let _ = tx.send(line);
        }
      });
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
      match rx.recv_timeout(left) {
        Ok(line) if line.contains(" exposing ipvp://") => {
          let idle = !answers(port);
          let info = ShareInfo {
            service: service.into(),
            port,
            name: format!("{service}.{zone}"),
            idle,
            stopped: None,
          };
          let share = Share {
            port,
            child,
            idle,
            last,
            ended: None,
          };
          self.shares.insert(service.into(), share);
          self.save_pids();
          return Ok(info);
        }
        Ok(line) => seen.push(line),
        Err(_) => break,
      }
    }
    stop(&mut child);
    let why = seen
      .iter()
      .rev()
      .find(|l| !l.trim().is_empty())
      .cloned()
      .unwrap_or_default();
    Err(if why.is_empty() {
      "ipvp expose did not start".into()
    } else {
      why
    })
  }

  pub fn unshare(&mut self, service: &str) -> bool {
    match self.shares.remove(service) {
      Some(mut s) => {
        // A process that ended was reaped by try_wait: its pid may now be another
        // program's, so it gets no signal.
        if s.ended.is_none() {
          stop(&mut s.child);
        }
        self.save_pids();
        true
      }
      None => false,
    }
  }

  pub fn shares(&mut self, zone: &str) -> Vec<ShareInfo> {
    // A share whose process ended stays on the list, stopped, with the reason.
    let mut ended_now = false;
    for s in self.shares.values_mut().filter(|s| s.ended.is_none()) {
      let (why, failed) = match s.child.try_wait() {
        Ok(None) => continue,
        Ok(Some(st)) => (ended(st), st.code().is_some_and(|c| c != 0)),
        Err(e) => (format!("ipvp expose: {e}"), false),
      };
      // Only a process that failed says why on its last stderr line; after a
      // signal or a clean exit that line is ordinary log output.
      let last = s.last.lock().map(|l| l.trim().to_string()).unwrap_or_default();
      s.ended = Some(if failed && !last.is_empty() {
        format!("{why}: {last}")
      } else {
        why
      });
      ended_now = true;
    }
    if ended_now {
      self.save_pids();
    }
    // Only a port that was idle is looked at again: a service that answers is
    // not connected to on every poll of the page.
    for s in self.shares.values_mut().filter(|s| s.idle && s.ended.is_none()) {
      s.idle = !answers(s.port);
    }
    self
      .shares
      .iter()
      .map(|(k, s)| ShareInfo {
        service: k.clone(),
        port: s.port,
        name: format!("{k}.{zone}"),
        idle: s.idle,
        stopped: s.ended.clone(),
      })
      .collect()
  }

  /// Shares a stopped service again, on the port it had. A service still running
  /// is left alone; if it cannot start, it stays on the list, stopped, with why.
  pub fn restart(&mut self, p: &Paths, service: &str, zone: &str) -> Result<ShareInfo, String> {
    self.shares(zone);
    let Some(old) = self.shares.remove(service) else {
      return Err(format!("{service} is not shared"));
    };
    if old.ended.is_none() {
      self.shares.insert(service.into(), old);
      return Err(format!("{service} is running"));
    }
    match self.share(p, service, old.port, zone) {
      Ok(info) => Ok(info),
      Err(e) => {
        let ended = Some(format!("restart failed: {e}"));
        self.shares.insert(service.into(), Share { ended, ..old });
        Err(e)
      }
    }
  }

  /// Starts again, with the current Settings, every share that runs, and with
  /// `daemon` the daemon before them. A share that does not start again stays on
  /// the list, stopped, with why; each comes back as a sentence for the window.
  pub fn restart_running(&mut self, p: &Paths, log: &Path, zone: &str, daemon: bool) -> Result<Vec<String>, String> {
    self.shares(zone);
    let running: Vec<String> = self
      .shares
      .iter()
      .filter(|(_, s)| s.ended.is_none())
      .map(|(k, _)| k.clone())
      .collect();
    for k in &running {
      if let Some(s) = self.shares.get_mut(k) {
        stop(&mut s.child);
        s.ended = Some("stopped to apply the new settings".into());
      }
    }
    self.save_pids();
    if daemon {
      self.stop_daemon();
      self.start_daemon(p, log)?;
    }
    let mut failed = Vec::new();
    for k in &running {
      if let Err(e) = self.restart(p, k, zone) {
        failed.push(format!("{k} was not shared again: {e}"));
      }
    }
    Ok(failed)
  }

  /// The share published as `name`, marked idle: Open found nothing behind it.
  pub fn found_idle(&mut self, name: &str, zone: &str) -> Option<u16> {
    let (_, s) = self.shares.iter_mut().find(|(k, _)| format!("{k}.{zone}") == name)?;
    s.idle = true;
    Some(s.port)
  }

  pub fn stop_all(&mut self) {
    let names: Vec<String> = self.shares.keys().cloned().collect();
    for n in names {
      self.unshare(&n);
    }
    self.stop_daemon();
  }
}

/// How a process ended, in words.
fn ended(st: ExitStatus) -> String {
  match (st.code(), st.signal()) {
    (Some(c), _) => format!("ipvp expose exited (code {c})"),
    (None, Some(sig)) => format!("ipvp expose was killed (signal {sig})"),
    _ => "ipvp expose ended".into(),
  }
}

/// The last line written to `log` past its first `from` bytes, without the time
/// stamp Go's log package puts in front ("2006/01/02 15:04:05 ").
fn last_line_since(log: &Path, from: u64) -> Option<String> {
  use std::io::{Read, Seek, SeekFrom};
  let mut f = std::fs::File::open(log).ok()?;
  f.seek(SeekFrom::Start(from)).ok()?;
  let mut tail = Vec::new();
  f.take(64 * 1024).read_to_end(&mut tail).ok()?;
  let tail = String::from_utf8_lossy(&tail);
  let line = tail.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
  let b = line.as_bytes();
  let stamped = b.len() > 20 && b[4] == b'/' && b[7] == b'/' && b[13] == b':' && b[19] == b' ';
  Some(if stamped { &line[20..] } else { line }.to_string())
}

/// SIGTERM first, so ipvp can say goodbye on the network; SIGKILL after 2s.
fn stop(c: &mut Child) {
  // The pid is our own child, still unreaped, so it cannot name another process.
  let _ = Command::new("/bin/kill").arg("-TERM").arg(c.id().to_string()).status();
  let deadline = Instant::now() + Duration::from_secs(2);
  while Instant::now() < deadline {
    if let Ok(Some(_)) = c.try_wait() {
      return;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  let _ = c.kill();
  let _ = c.wait();
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_identity_is_the_one_ipvp_init_printed() {
    use crate::testutil::{after, ipvp_bin, ipvp_init, tmpdir};
    let home = tmpdir("id");
    let text = ipvp_init(&home);
    let p = Paths {
      home: home.clone(),
      bin: ipvp_bin(),
      ports: Ports::with_offset(0).unwrap(),
    };
    let id = identity(&p).unwrap();
    assert_eq!(id.zone_id, after(&text, "zone_id=", ')'));
    assert_eq!(id.net_id.as_deref(), Some(after(&text, "net_id=", ')')));
    // Without its net_key file the machine is in an open network.
    std::fs::remove_file(p.net_key()).unwrap();
    assert_eq!(identity(&p).unwrap().net_id, None);
    // Without root.key there is no identity, and the error says so.
    std::fs::remove_file(p.root_key()).unwrap();
    assert!(identity(&p).unwrap_err().contains("no identity"));
    std::fs::remove_dir_all(&home).unwrap();
  }

  /// A port that refuses connections: bound, read, released.
  fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
      .unwrap()
      .local_addr()
      .unwrap()
      .port()
  }

  /// Waits until the daemon lists `name`, as the page does before Open is pressed.
  fn listed(p: &Paths, name: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !services(&p.ports).is_some_and(|s| s.services.iter().any(|x| x.name == name)) {
      if Instant::now() >= deadline {
        let log = std::fs::read_to_string(p.home.join("up.log")).unwrap_or_default();
        panic!("{name} was never listed: {:?}\n{log}", get_json(&p.ports, "/services"));
      }
      std::thread::sleep(Duration::from_millis(50));
    }
  }

  /// Stops what a test started and removes its home, also when an assert fails:
  /// a daemon left running would be attached to by the next run.
  struct Cleanup(Processes, PathBuf);
  impl Drop for Cleanup {
    fn drop(&mut self) {
      self.0.stop_all();
      // Also what the app lost track of (a break-test can make it): every ipvp of this home.
      let _ = Command::new("pkill")
        .args(["-TERM", "-f", "--", &format!("--net-key {}/", self.1.display())])
        .status();
      let _ = std::fs::remove_dir_all(&self.1);
    }
  }

  #[test]
  fn open_tells_a_live_service_from_one_with_nothing_behind() {
    use crate::testutil::{ipvp_bin, ipvp_init, tmpdir};
    let home = tmpdir("reach");
    ipvp_init(&home);
    // Moved ports: the probe never meets a real ipvp running on this Mac.
    let p = Paths {
      home: home.clone(),
      bin: ipvp_bin(),
      ports: Ports::with_offset(32000).unwrap(),
    };
    let zone = identity(&p).unwrap().zone_id;
    let mut c = Cleanup(Processes::default(), home.clone());
    let procs = &mut c.0;
    procs.start_daemon(&p, &home.join("up.log")).unwrap();
    assert!(!procs.attached, "a daemon from elsewhere answers on the test ports");

    // Nothing behind: shared idle, and Open finds the tunnel dropped at once.
    let dead = free_port();
    let web = procs.share(&p, "web", dead, &zone).unwrap();
    assert!(web.idle, "a port with nothing on it is shared as idle");
    listed(&p, &web.name);
    assert_eq!(reach(&p.ports, &web.name), Reach::NothingBehind);
    // The service starts: the next poll of the page no longer marks it.
    let started = std::net::TcpListener::bind(("127.0.0.1", dead)).unwrap();
    assert!(procs.shares(&zone).iter().any(|s| s.service == "web" && !s.idle));
    drop(started);

    // A live service: Open goes ahead, and the service got no byte from the probe.
    let live = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = procs
      .share(&p, "api", live.local_addr().unwrap().port(), &zone)
      .unwrap();
    assert!(!api.idle);
    listed(&p, &api.name);
    // Each expose has now been sent the other's record and logged it: both live.
    std::thread::sleep(Duration::from_millis(500));
    let alive = procs.shares(&zone).len();
    assert_eq!(alive, 2, "a shared service stopped by itself");
    let t = Instant::now();
    assert_eq!(reach(&p.ports, &api.name), Reach::Open);
    let took = t.elapsed();
    live.set_nonblocking(false).unwrap();
    let (mut conn, _) = live.accept().unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut got = Vec::new();
    let _ = conn.read_to_end(&mut got);
    assert!(got.is_empty(), "the probe sent {} byte(s) to the service", got.len());
    println!("reach on a live service took {}ms", took.as_millis());

    // Open finding nothing behind one of this Mac's names marks it idle again.
    drop(conn);
    drop(live);
    assert!(procs.shares(&zone).iter().any(|s| s.service == "api" && !s.idle));
    assert!(procs.found_idle(&api.name, &zone).is_some());
    assert!(procs.shares(&zone).iter().any(|s| s.service == "api" && s.idle));

    // A name nobody publishes is said to be outside the network.
    let Reach::Unreachable(why) = reach(&p.ports, &format!("nope.{zone}")) else {
      panic!("an unknown name was reachable")
    };
    assert!(why.contains("is not in this network"), "{why}");
  }

  #[test]
  fn a_share_outlives_the_lines_ipvp_expose_prints_after_it_started() {
    use std::os::unix::fs::PermissionsExt;
    let home = crate::testutil::tmpdir("lines");
    // A stand-in for ipvp expose: it says it is exposing, then prints a line
    // every 200 ms, as expose does for each record the network sends it. A write
    // to a pipe nobody reads any more kills it (SIGPIPE).
    let bin = home.join("fake-ipvp");
    std::fs::write(
      &bin,
      "#!/bin/sh\necho '✓ exposing ipvp://web.x -> 127.0.0.1:1'\n\
       for i in 1 2 3 4 5; do sleep 0.2; echo \"stored record $i\"; done\nexec sleep 30\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    let p = Paths {
      home: home.clone(),
      bin,
      ports: Ports::with_offset(33000).unwrap(),
    };
    let mut c = Cleanup(Processes::default(), home);
    let procs = &mut c.0;
    procs.share(&p, "web", free_port(), "x").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let shares = procs.shares("x");
    assert_eq!(shares.len(), 1);
    assert_eq!(
      shares[0].stopped, None,
      "the share died at a line it printed after it started"
    );
  }

  /// A stand-in for ipvp in `home`, from a shell script body.
  fn fake_ipvp(home: &Path, body: &str) -> Paths {
    use std::os::unix::fs::PermissionsExt;
    let bin = home.join("fake-ipvp");
    std::fs::write(&bin, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    Paths {
      home: home.to_path_buf(),
      bin,
      ports: Ports::with_offset(33000).unwrap(),
    }
  }

  fn wait_stopped(procs: &mut Processes, zone: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
      if let Some(why) = procs.shares(zone).first().and_then(|s| s.stopped.clone()) {
        return why;
      }
      std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the share never showed as stopped");
  }

  #[test]
  fn a_share_whose_expose_ends_stays_listed_as_stopped_with_why() {
    let home = crate::testutil::tmpdir("ended");
    let p = fake_ipvp(
      &home,
      "echo '✓ exposing ipvp://web.x -> 127.0.0.1:1'\nsleep 0.3\n\
       echo 'net key refused by the daemon' >&2\nsleep 0.2\necho 'open it: curl -x ...'\nsleep 0.2\nexit 3\n",
    );
    let pidfile = home.join("children.pid");
    let mut c = Cleanup(Processes::with_pidfile(pidfile.clone()), home);
    let procs = &mut c.0;
    let info = procs.share(&p, "web", free_port(), "x").unwrap();
    assert!(!std::fs::read_to_string(&pidfile).unwrap().trim().is_empty());
    let why = wait_stopped(procs, "x");
    assert!(why.contains("code 3"), "{why}");
    assert!(why.contains("net key refused by the daemon"), "{why}");
    assert!(
      !why.contains("open it"),
      "a line on stdout was shown as the reason: {why}"
    );
    let shares = procs.shares("x");
    assert_eq!(shares.len(), 1, "a share that ended left the list");
    assert_eq!((shares[0].service.as_str(), shares[0].port), ("web", info.port));
    assert_eq!(
      std::fs::read_to_string(&pidfile).unwrap().trim(),
      "",
      "the pid of a process that ended is still listed for the next launch to stop"
    );
    assert!(procs.unshare("web"));
    assert!(procs.shares("x").is_empty());
  }

  #[test]
  fn a_share_killed_by_a_signal_says_so_without_its_last_log_line() {
    let home = crate::testutil::tmpdir("killed");
    let p = fake_ipvp(
      &home,
      "echo '✓ exposing ipvp://web.x -> 127.0.0.1:1'\nsleep 0.3\n\
       echo 'stored record 1' >&2\nsleep 0.2\nkill -9 $$\n",
    );
    let mut c = Cleanup(Processes::default(), home);
    let procs = &mut c.0;
    procs.share(&p, "web", free_port(), "x").unwrap();
    let why = wait_stopped(procs, "x");
    assert_eq!(why, "ipvp expose was killed (signal 9)");
  }

  #[test]
  fn restart_shares_a_stopped_service_again_on_its_port() {
    let home = crate::testutil::tmpdir("restart");
    // Run 1 exposes and ends; run 2 cannot start; run 3 exposes and stays.
    let p = fake_ipvp(
      &home,
      "n=$(cat \"$HOME/runs\" 2>/dev/null || echo 0); n=$((n+1)); echo $n > \"$HOME/runs\"\n\
       case $n in\n\
       1) echo '✓ exposing ipvp://web.x -> 127.0.0.1:1'; sleep 0.2; exit 1;;\n\
       2) echo 'port 7357 refused the record' >&2; exit 2;;\n\
       *) echo '✓ exposing ipvp://web.x -> 127.0.0.1:1'; exec sleep 30;;\n\
       esac\n",
    );
    let mut c = Cleanup(Processes::default(), home);
    let procs = &mut c.0;
    let port = procs.share(&p, "web", free_port(), "x").unwrap().port;
    wait_stopped(procs, "x");
    let e = procs.restart(&p, "web", "x").unwrap_err();
    assert!(e.contains("port 7357 refused the record"), "{e}");
    let why = procs.shares("x")[0].stopped.clone().unwrap_or_default();
    assert!(why.starts_with("restart failed"), "a failed restart left: {why:?}");
    let info = procs.restart(&p, "web", "x").unwrap();
    assert_eq!(info.port, port, "the restart moved the service to another port");
    let shares = procs.shares("x");
    assert_eq!((shares.len(), shares[0].stopped.clone()), (1, None));
    assert!(procs.restart(&p, "web", "x").unwrap_err().contains("is running"));
    assert!(procs.restart(&p, "api", "x").unwrap_err().contains("is not shared"));
  }

  #[test]
  fn the_daemon_gets_the_peers_of_settings_and_each_share_the_tailscale_switch() {
    let home = crate::testutil::tmpdir("args");
    let p = fake_ipvp(&home, "exit 0\n");
    let mut r = crate::reach::Settings::default();
    let up = up_args(&p, &r);
    assert!(!up.contains(&"--peers".to_string()), "no peers set, yet: {up:?}");
    assert!(!expose_args(&p, &r, "web", 3000).contains(&"--tailnet".to_string()));
    r.tailnet = true;
    r.peers = vec!["100.1.1.1:7357".into(), "[fd7a:115c:a1e0::1]:7357".into()];
    let up = up_args(&p, &r);
    let at = up.iter().position(|a| a == "--peers").expect("--peers missing");
    assert_eq!(up[at + 1], "100.1.1.1:7357,[fd7a:115c:a1e0::1]:7357");
    let ex = expose_args(&p, &r, "web", 3000);
    assert!(ex.contains(&"--tailnet".to_string()), "{ex:?}");
    // The record still goes to this Mac's daemon first.
    let at = ex.iter().position(|a| a == "--peers").unwrap();
    assert_eq!(ex[at + 1], format!("127.0.0.1:{}", p.ports.ctrl));
    let _ = std::fs::remove_dir_all(&home);
  }

  #[test]
  fn new_settings_start_every_running_share_again_and_leave_a_stopped_one_stopped() {
    let home = crate::testutil::tmpdir("reshare");
    let p = fake_ipvp(
      &home,
      "echo \"$*\" >> \"$HOME/args\"\n\
       echo '✓ exposing ipvp://x -> 127.0.0.1:1'\n\
       case \"$*\" in *'--service old '*) sleep 0.2; exit 1;; esac\n\
       exec sleep 30\n",
    );
    let mut c = Cleanup(Processes::default(), home.clone());
    let procs = &mut c.0;
    for s in ["web", "api", "old"] {
      procs.share(&p, s, free_port(), "x").unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while !procs
      .shares("x")
      .iter()
      .any(|s| s.service == "old" && s.stopped.is_some())
    {
      assert!(Instant::now() < deadline, "old never showed as stopped");
      std::thread::sleep(Duration::from_millis(50));
    }
    let pid = |procs: &Processes, k: &str| procs.shares[k].child.id();
    let before = (pid(procs, "web"), pid(procs, "api"));
    procs.reach.tailnet = true;
    let failed = procs.restart_running(&p, &home.join("up.log"), "x", false).unwrap();
    assert!(failed.is_empty(), "{failed:?}");
    assert_ne!(
      (pid(procs, "web"), pid(procs, "api")),
      before,
      "the running shares were not started again"
    );
    let args = std::fs::read_to_string(home.join("args")).unwrap();
    let again: Vec<&str> = args.lines().skip(3).collect();
    assert_eq!(again.len(), 2, "started again: {again:?}");
    assert!(again.iter().all(|a| a.contains("--tailnet")), "{again:?}");
    let shares = procs.shares("x");
    let old = shares.iter().find(|s| s.service == "old").unwrap();
    assert!(old.stopped.is_some(), "the stopped share was started again");
    assert!(
      shares
        .iter()
        .filter(|s| s.service != "old")
        .all(|s| s.stopped.is_none())
    );
  }

  #[test]
  fn devices_are_counted_once_each_and_this_mac_is_not_one_of_them() {
    let svc = |name: &str, root: &str| Service {
      name: name.into(),
      root_zone: root.into(),
      proto: "http".into(),
      endpoints: vec![],
    };
    let mine = "aaaaaaaaaaaaaaaa";
    let list = Services {
      peers: 12,
      services: vec![
        svc("web.aaaaaaaaaaaaaaaa", mine),
        svc("api.aaaaaaaaaaaaaaaa", mine),
        svc("web.bbbbbbbbbbbbbbbb", "bbbbbbbbbbbbbbbb"),
        svc("cam.dev.bbbbbbbbbbbbbbbb", "bbbbbbbbbbbbbbbb"),
        svc("nas.cccccccccccccccc", "cccccccccccccccc"),
      ],
    };
    assert_eq!(list.other_devices(mine), 2);
    assert_eq!(
      Services {
        peers: 3,
        services: vec![]
      }
      .other_devices(mine),
      0
    );
  }

  #[test]
  fn only_names_the_open_form_accepts_reach_the_page() {
    let zone = "abcdefghijklmnop";
    let list = serde_json::json!({"peers": 1, "services": [
      {"name": format!("web.{zone}"), "root_zone": zone, "proto": "tls-tcp", "endpoints": ["192.168.1.5:443"]},
      {"name": format!("WEB.{zone}"), "root_zone": zone, "proto": "tls-tcp", "endpoints": []},
      {"name": format!("<img src=x>.{zone}"), "root_zone": zone, "proto": "tls-tcp", "endpoints": []},
      {"name": "web.not-a-zone", "root_zone": zone, "proto": "tls-tcp", "endpoints": []},
      {"name": format!("web.{zone}.ipvp"), "root_zone": zone, "proto": "tls-tcp", "endpoints": []}
    ]});
    let s = accepted(serde_json::from_value(list).unwrap());
    let names: Vec<_> = s.services.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, [format!("web.{zone}")]);
  }

  #[test]
  fn an_offset_moves_every_port_and_refuses_to_wrap() {
    assert_eq!(
      Ports::with_offset(0).unwrap(),
      Ports {
        ctrl: 7357,
        dns: 5354,
        proxy: 7380,
        metrics: 7358
      }
    );
    assert_eq!(
      Ports::with_offset(10000).unwrap(),
      Ports {
        ctrl: 17357,
        dns: 15354,
        proxy: 17380,
        metrics: 17358
      }
    );
    assert_eq!(Ports::with_offset(10000).unwrap().proxy_url(), "http://127.0.0.1:17380");
    assert!(Ports::with_offset(60000).is_err());
  }

  fn sleeper() -> Child {
    Command::new("/bin/sleep").arg("30").spawn().unwrap()
  }

  fn alive(c: &mut Child) -> bool {
    matches!(c.try_wait(), Ok(None))
  }

  #[test]
  fn a_run_after_a_crash_stops_the_ipvp_it_left_behind() {
    let mut c = sleeper();
    let pidfile = std::env::temp_dir().join(format!("ipvp-desktop-reap-{}", std::process::id()));
    std::fs::write(&pidfile, format!("{}\n", c.id())).unwrap();
    assert_eq!(reap_orphans(&pidfile, Path::new("/bin/sleep")), 1);
    let deadline = Instant::now() + Duration::from_secs(3);
    while alive(&mut c) && Instant::now() < deadline {
      std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(&mut c), "the left-behind process still runs");
    assert!(!pidfile.exists(), "the pid file was not removed");
  }

  #[test]
  fn a_program_whose_path_only_starts_with_ipvp_is_left_alone() {
    // The app's own executable, .../MacOS/ipvp-desktop, next to .../MacOS/ipvp.
    let d = crate::testutil::tmpdir("reap-prefix");
    // /bin/sleep runs from its own path, with that executable's path as argv[0], so
    // ps shows the same command. A copy of /bin/sleep would not do: macOS 26.4 kills
    // a system binary started from another path at once (exit 137).
    let mut c = Command::new("/bin/bash")
      .args(["-c", "exec -a \"$0\" /bin/sleep 30"])
      .arg(d.join("ipvp-desktop"))
      .spawn()
      .unwrap();
    // Until bash has exec'd, ps shows bash, which no rule would reap anyway.
    let want = format!("{} 30", d.join("ipvp-desktop").display());
    let shown = (0..100).any(|_| {
      let o = Command::new("/bin/ps")
        .args(["-p", &c.id().to_string(), "-o", "command="])
        .output()
        .unwrap();
      String::from_utf8_lossy(&o.stdout).trim_end() == want || {
        std::thread::sleep(Duration::from_millis(20));
        false
      }
    });
    assert!(shown, "ps never showed {want}");
    let pidfile = d.join("children.pid");
    std::fs::write(&pidfile, format!("{}\n", c.id())).unwrap();
    let stopped = reap_orphans(&pidfile, &d.join("ipvp"));
    std::thread::sleep(Duration::from_millis(200));
    let still = alive(&mut c);
    let _ = c.kill();
    let _ = c.wait();
    std::fs::remove_dir_all(d).unwrap();
    assert_eq!(stopped, 0);
    assert!(still, "the app was taken for one of its ipvp children");
  }

  #[test]
  fn a_pid_that_runs_another_program_is_left_alone() {
    let mut c = sleeper();
    let pidfile = std::env::temp_dir().join(format!("ipvp-desktop-keep-{}", std::process::id()));
    std::fs::write(&pidfile, format!("{}\n", c.id())).unwrap();
    assert_eq!(reap_orphans(&pidfile, Path::new("/usr/bin/true")), 0);
    std::thread::sleep(Duration::from_millis(200));
    assert!(alive(&mut c), "a process that is not ours was stopped");
    let _ = c.kill();
    let _ = c.wait();
  }

  /// A home with an identity and this test's own ports, and a fresh Processes.
  fn kept(tag: &str, offset: u16) -> (Paths, PathBuf, Cleanup) {
    use crate::testutil::{ipvp_bin, ipvp_init, tmpdir};
    let home = tmpdir(tag);
    ipvp_init(&home);
    let p = Paths {
      home: home.clone(),
      bin: ipvp_bin(),
      ports: Ports::with_offset(offset).unwrap(),
    };
    let log = home.join("up.log");
    (p, log, Cleanup(Processes::default(), home))
  }

  /// Waits up to 5 s for /status to answer (want) or to stop answering.
  fn answers(p: &Paths, want: bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while status(&p.ports).is_some() != want {
      if Instant::now() >= deadline {
        return false;
      }
      std::thread::sleep(Duration::from_millis(50));
    }
    true
  }

  #[test]
  fn a_daemon_that_crashed_is_started_again() {
    let (p, log, mut c) = kept("keep-own", 35000);
    let procs = &mut c.0;
    procs.start_daemon(&p, &log).unwrap();
    assert_eq!(procs.keep_daemon(&p, &log, Instant::now()), Kept::Running);
    let old = procs.daemon.as_ref().unwrap().id();
    // SIGKILL, as a crash: ipvp cannot say goodbye. Its sockets close a moment
    // before it can be reaped, so wait for its end; the app's next check is 2 s later.
    let d = procs.daemon.as_mut().unwrap();
    d.kill().unwrap();
    let _ = d.wait();
    assert!(answers(&p, false), "the killed daemon still answers");
    assert_eq!(procs.keep_daemon(&p, &log, Instant::now()), Kept::Started);
    assert!(status(&p.ports).is_some(), "the new daemon does not answer");
    assert_ne!(
      procs.daemon.as_ref().map(Child::id),
      Some(old),
      "the dead daemon was kept"
    );
    assert!(!procs.attached && procs.daemon_error.is_none());
  }

  #[test]
  fn an_outside_daemon_that_stops_is_replaced_by_one_of_ours() {
    let (p, log, mut c) = kept("keep-outside", 36000);
    let args = up_args(&p, &crate::reach::Settings::default());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut outside = p
      .command(&args)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .spawn()
      .unwrap();
    assert!(answers(&p, true), "the outside ipvp up never answered");
    let procs = &mut c.0;
    procs.start_daemon(&p, &log).unwrap();
    assert!(
      procs.attached && procs.daemon.is_none(),
      "the app did not use the outside daemon"
    );
    assert_eq!(procs.keep_daemon(&p, &log, Instant::now()), Kept::Running);
    stop(&mut outside);
    assert!(answers(&p, false), "the outside daemon still answers");
    assert_eq!(procs.keep_daemon(&p, &log, Instant::now()), Kept::Started);
    assert!(
      !procs.attached && procs.daemon.is_some(),
      "the app did not start its own daemon"
    );
    assert!(status(&p.ports).is_some());
  }

  #[test]
  fn a_start_that_fails_is_tried_again_only_after_a_pause() {
    let (p, log, mut c) = kept("keep-retry", 37000);
    // Another program holds the control port on every address, as ipvp would.
    let held = std::net::UdpSocket::bind(("::", p.ports.ctrl)).unwrap();
    let procs = &mut c.0;
    let t0 = Instant::now();
    assert_eq!(procs.keep_daemon(&p, &log, t0), Kept::Failed);
    let why = procs.daemon_error.clone().unwrap_or_default();
    // The reason ipvp gave (0.13.0 names a port another program holds), without its
    // time stamp, and not the log's path.
    let taken = format!("): :{} is taken by another program", p.ports.ctrl);
    assert!(
      why.contains("ipvp up exited") && why.contains(&taken) && why.contains("lsof -nP -iUDP:"),
      "{why}"
    );
    assert!(procs.daemon.is_none());
    let tries = || {
      std::fs::read_to_string(&log)
        .unwrap_or_default()
        .matches("is taken by another program")
        .count()
    };
    assert_eq!(tries(), 1);
    assert_eq!(procs.keep_daemon(&p, &log, t0 + Duration::from_secs(1)), Kept::Waiting);
    assert_eq!(tries(), 1, "ipvp up was started again before the pause ended");
    drop(held);
    assert_eq!(procs.keep_daemon(&p, &log, t0 + RETRY), Kept::Started);
    assert!(procs.daemon_error.is_none() && status(&p.ports).is_some());
  }

  #[test]
  fn nothing_starts_ipvp_up_again_once_the_app_quits() {
    let (p, log, mut c) = kept("keep-quit", 38000);
    let procs = &mut c.0;
    procs.start_daemon(&p, &log).unwrap();
    procs.quitting = true;
    procs.stop_daemon();
    assert!(answers(&p, false));
    assert_eq!(procs.keep_daemon(&p, &log, Instant::now()), Kept::Running);
    assert!(
      procs.daemon.is_none() && status(&p.ports).is_none(),
      "ipvp up was started while the app quits"
    );
  }
}
