// println! panics when stdout is a pipe whose reader has gone (a run from a
// terminal piped into `head`), and a panic in a WebKit callback aborts the app.
// Every line goes through say! instead; clippy refuses a print macro elsewhere.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr))]

/// Writes one line to stdout and drops a write error: a log line never ends the app.
macro_rules! say {
  ($($arg:tt)*) => {{
    use std::io::Write as _;
    let _ = writeln!(std::io::stdout(), $($arg)*);
  }};
}

mod cli;
mod daemon;
mod devices;
#[cfg(debug_assertions)]
mod e2e;
mod identity;
mod listening;
mod names;
mod reach;
mod saved;
#[cfg(test)]
mod testutil;
mod tray;

use daemon::{Paths, Processes, ShareInfo};
use data_encoding::BASE64;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;
use tauri::tray::TrayIconBuilder;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

struct App {
  paths: Paths,
  log: PathBuf,
  pidfile: PathBuf,
  started: Instant,
  procs: Mutex<Processes>,
  boot: Mutex<Boot>,
  /// The main page has loaded its script and can take clicks.
  ui_ready: std::sync::atomic::AtomicBool,
  /// The names this Mac gives other devices (zone_id -> name).
  device_names: Mutex<std::collections::BTreeMap<String, String>>,
  /// How many snapshots the page has asked for: it redraws after each one.
  polls: std::sync::atomic::AtomicU64,
  /// The menu bar menu, as it was last set.
  tray_items: Mutex<Vec<tray::Item>>,
  /// The last value the page reported to an e2e step (debug builds only).
  e2e_value: Mutex<Option<String>>,
}

#[derive(Default, Clone, Serialize)]
struct Boot {
  done: bool,
  created_identity: bool,
  error: Option<String>,
  zone_id: Option<String>,
  /// From `ipvp id`: read at boot and after a join, sent as Snapshot.net_id.
  #[serde(skip)]
  net_id: Option<String>,
  /// Services shared when the app last quit that this launch did not share
  /// again, each with the reason.
  not_restored: Vec<String>,
}

#[derive(Serialize)]
struct Snapshot {
  boot: Boot,
  net_id: Option<String>,
  attached: bool,
  /// Why `ipvp up` could not be started again, while it is down.
  daemon_error: Option<String>,
  status: Option<serde_json::Value>,
  /// None when the daemon has no service list (older than ipvp 0.10.0) or is down.
  network: Option<daemon::Services>,
  /// Other devices that publish a service; None without a service list.
  devices: Option<usize>,
  /// zone_id -> the name this Mac gives that device.
  device_names: std::collections::BTreeMap<String, String>,
  shares: Vec<ShareInfo>,
}

/// Prints how long a step took since launch, for the first-30-seconds measurement.
fn timing(app: &App, what: &str) {
  say!("TIMING {what} {}ms", app.started.elapsed().as_millis());
}

fn boot(app: &App) {
  let result = (|| -> Result<(bool, daemon::Identity), String> {
    let reaped = daemon::reap_orphans(&app.pidfile, &app.paths.bin);
    if reaped > 0 {
      say!("stopped {reaped} ipvp process(es) left by a previous run");
    }
    let created = daemon::ensure_identity(&app.paths)?;
    let id = daemon::identity(&app.paths)?;
    let mut procs = app.procs.lock().map_err(|e| e.to_string())?;
    procs.reach = reach::load(&reach::path(&app.paths.dir()));
    procs.start_daemon(&app.paths, &app.log)?;
    drop(procs);
    Ok((created, id))
  })();
  let mut b = app.boot.lock().expect("boot lock");
  b.done = true;
  let zone = match result {
    Ok((created, id)) => {
      b.created_identity = created;
      b.zone_id = Some(id.zone_id.clone());
      b.net_id = id.net_id;
      timing(app, "ready");
      id.zone_id
    }
    Err(e) => {
      b.error = Some(e);
      timing(app, "boot-failed");
      return;
    }
  };
  drop(b);
  // The page can draw as soon as ipvp is up; the shares follow one by one.
  let (done, failed) = saved::restore(&app.procs, &app.paths, &zone);
  for s in &done {
    timing(app, &format!("restored {}", s.name));
  }
  timing(app, &format!("restore done={} failed={}", done.len(), failed.len()));
  for f in &failed {
    say!("not restored: {f}");
  }
  if let Ok(mut b) = app.boot.lock() {
    b.not_restored = failed;
  }
  keep_daemon(app);
}

/// From boot on, every 2 s: an `ipvp up` that no longer answers (this app's, or
/// one started outside it) is started again. The shares keep running: their
/// `ipvp expose` finds the new daemon on its own (measured: served again 0.8-0.9 s
/// after the daemon, also for a share 3 s old), so they are not interrupted.
/// Ends as the app quits.
fn keep_daemon(app: &App) {
  loop {
    std::thread::sleep(std::time::Duration::from_secs(2));
    let Ok(mut procs) = app.procs.lock() else { return };
    if procs.quitting {
      return;
    }
    match procs.keep_daemon(&app.paths, &app.log, Instant::now()) {
      daemon::Kept::Started => timing(app, "daemon started again"),
      daemon::Kept::Failed => {
        let why = procs.daemon_error.clone().unwrap_or_default();
        timing(app, &format!("daemon not started again: {why}"));
      }
      daemon::Kept::Running | daemon::Kept::Waiting => {}
    }
  }
}

fn zone(app: &App) -> Result<String, String> {
  app
    .boot
    .lock()
    .map_err(|e| e.to_string())?
    .zone_id
    .clone()
    .ok_or("ipvp is still starting".into())
}

/// Whether IPVP starts at login (a LaunchAgent in ~/Library/LaunchAgents).
#[tauri::command]
fn login_item(handle: AppHandle) -> Result<bool, String> {
  use tauri_plugin_autostart::ManagerExt;
  handle.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_login_item(handle: AppHandle, on: bool) -> Result<bool, String> {
  use tauri_plugin_autostart::ManagerExt;
  let al = handle.autolaunch();
  if on { al.enable() } else { al.disable() }.map_err(|e| e.to_string())?;
  al.is_enabled().map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Versions {
  app: String,
  ipvp: String,
  /// The `ipvp` a terminal runs, when this Mac has one besides the app's.
  cli: Option<cli::Cli>,
}

/// The version of the app, the first line of the bundled `ipvp version`, and the
/// terminal's `ipvp` against it.
#[tauri::command(async)]
fn versions(app: State<'_, App>) -> Result<Versions, String> {
  let ipvp = cli::version_of(&app.paths.bin, cli::ANSWER_WITHIN)?;
  let path = std::env::var("PATH").unwrap_or_default();
  let cli = cli::describe(&path, &cli::BREW_BINS, &app.paths.bin, &ipvp, cli::ANSWER_WITHIN);
  Ok(Versions {
    app: env!("CARGO_PKG_VERSION").into(),
    ipvp,
    cli,
  })
}

/// A value of the page for an e2e step to read. A release build keeps nothing.
#[tauri::command]
fn e2e_report(app: State<'_, App>, value: String) {
  if cfg!(debug_assertions)
    && let Ok(mut v) = app.e2e_value.lock()
  {
    *v = Some(value);
  }
}

#[tauri::command]
fn ui_ready(app: State<'_, App>) {
  if !app.ui_ready.swap(true, std::sync::atomic::Ordering::SeqCst) {
    timing(&app, "ui-ready");
  }
}

// Off the main thread: it can wait for a lock that boot or another command holds.
#[tauri::command(async)]
fn snapshot(app: State<'_, App>) -> Result<Snapshot, String> {
  app.polls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
  let boot = app.boot.lock().map_err(|e| e.to_string())?.clone();
  let net_id = boot.net_id.clone();
  let mut procs = app.procs.lock().map_err(|e| e.to_string())?;
  let shares = boot.zone_id.as_deref().map(|z| procs.shares(z)).unwrap_or_default();
  let network = daemon::services(&app.paths.ports);
  let devices = network
    .as_ref()
    .zip(boot.zone_id.as_deref())
    .map(|(n, z)| n.other_devices(z));
  Ok(Snapshot {
    boot,
    net_id,
    attached: procs.attached,
    daemon_error: procs.daemon_error.clone(),
    status: daemon::status(&app.paths.ports),
    network,
    devices,
    device_names: app.device_names.lock().map_err(|e| e.to_string())?.clone(),
    shares,
  })
}

// Off the main thread: it can wait for a lock that boot or another command holds.
#[tauri::command(async)]
fn share(app: State<'_, App>, service: String, port: u32) -> Result<ShareInfo, String> {
  let service = names::label(&service)?;
  let port = names::port(port)?;
  let zone = zone(&app)?;
  if !app.paths.net_key().is_file() {
    return Err("this Mac is not in a private network: join one first".into());
  }
  let mut procs = app.procs.lock().map_err(|e| e.to_string())?;
  let info = procs.share(&app.paths, &service, port, &zone)?;
  // A share the next launch would not know about is not left running.
  if let Err(e) = saved::add(&saved::path(&app.paths.dir()), &zone, &service, port) {
    procs.unshare(&service);
    return Err(format!(
      "{service} was not shared: the list of shared services could not be saved: {e}"
    ));
  }
  timing(&app, &format!("shared {}", info.name));
  Ok(info)
}

/// The ports programs of this Mac listen on, for the Share form to offer.
// Off the main thread: lsof and ps run for about 50 ms.
#[tauri::command(async)]
fn listening() -> Result<Vec<listening::Listener>, String> {
  listening::now()
}

/// Names another device of the network, or clears its name when `name` is empty.
#[tauri::command]
fn name_device(app: State<'_, App>, zone: String, name: String) -> Result<(), String> {
  let all = devices::set(&devices::path(&app.paths.dir()), &zone, &name)?;
  *app.device_names.lock().map_err(|e| e.to_string())? = all;
  Ok(())
}

// Off the main thread: it can wait for a lock that boot or another command holds.
// The service stays on the saved list: it was never taken off it.
#[tauri::command(async)]
fn restart_share(app: State<'_, App>, service: String) -> Result<ShareInfo, String> {
  let service = names::label(&service)?;
  let zone = zone(&app)?;
  let info = app
    .procs
    .lock()
    .map_err(|e| e.to_string())?
    .restart(&app.paths, &service, &zone)?;
  timing(&app, &format!("restarted {}", info.name));
  Ok(info)
}

/// How this Mac is reached from other networks, as Settings shows it.
// Off the main thread: it can wait for a lock that boot or another command holds.
#[tauri::command(async)]
fn reach_settings(app: State<'_, App>) -> Result<reach::Settings, String> {
  Ok(app.procs.lock().map_err(|e| e.to_string())?.reach.clone())
}

#[derive(Serialize)]
struct Applied {
  #[serde(flatten)]
  reach: reach::Settings,
  /// The shares that did not start again, each as a sentence.
  failed: Vec<String>,
}

/// Saves the Settings of Tailscale and peers and applies them: the shares that
/// run start again with `--tailnet` or without it, and new peers start the
/// daemon again first. Nothing changes when the field is refused.
// Off the main thread: it starts processes and waits for them.
#[tauri::command(async)]
fn set_reach(app: State<'_, App>, tailnet: bool, peers: String) -> Result<Applied, String> {
  let new = reach::Settings {
    tailnet,
    peers: reach::peers(&peers)?,
  };
  let zone = zone(&app)?;
  let mut procs = app.procs.lock().map_err(|e| e.to_string())?;
  let Some(new_peers) = reach::plan(&procs.reach, &new, procs.attached)? else {
    return Ok(Applied {
      reach: new,
      failed: vec![],
    });
  };
  reach::save(&reach::path(&app.paths.dir()), &new)?;
  procs.reach = new.clone();
  let failed = procs.restart_running(&app.paths, &app.log, &zone, new_peers)?;
  for f in &failed {
    say!("{f}");
  }
  timing(
    &app,
    &format!("reach applied tailnet={} peers={}", new.tailnet, new.peers.len()),
  );
  Ok(Applied { reach: new, failed })
}

// Off the main thread: it can wait for a lock that boot or another command holds.
#[tauri::command(async)]
fn unshare(app: State<'_, App>, service: String) -> Result<bool, String> {
  let service = names::label(&service)?;
  let zone = zone(&app)?;
  let stopped = app.procs.lock().map_err(|e| e.to_string())?.unshare(&service);
  saved::remove(&saved::path(&app.paths.dir()), &zone, &service).map_err(|e| {
    format!("{service} is stopped, but the next launch will share it again: the list of shared services could not be saved: {e}")
  })?;
  Ok(stopped)
}

/// Opens a service in its own window, through the ipvp proxy, with browsing data
/// kept apart from the app and from every other service. The page is remote
/// content, which Tauri does not let call the app's commands, and the window
/// navigates only within its own service.
/// It opens only once the name is known to lead somewhere: otherwise the error
/// says why, in the main window, instead of a bare 502 page.
#[tauri::command]
async fn open_service(handle: AppHandle, name: String) -> Result<(), String> {
  let name = names::service_name(&name)?;
  let digest = Sha256::digest(name.as_bytes());
  let label = format!("svc-{}", data_encoding::HEXLOWER.encode(&digest[..6]));
  if let Some(w) = handle.get_webview_window(&label) {
    w.show().map_err(|e| e.to_string())?;
    return w.set_focus().map_err(|e| e.to_string());
  }
  let app = handle.state::<App>();
  let started = Instant::now();
  let ports = app.paths.ports;
  let probe = name.clone();
  let reach = tauri::async_runtime::spawn_blocking(move || daemon::reach(&ports, &probe))
    .await
    .map_err(|e| e.to_string())?;
  say!(
    "TIMING reached {name} {reach:?} {}ms after open",
    started.elapsed().as_millis()
  );
  match reach {
    daemon::Reach::Open => {}
    daemon::Reach::Unreachable(why) => return Err(why),
    daemon::Reach::NothingBehind => {
      let zone = zone(&app)?;
      let mine = app.procs.lock().map_err(|e| e.to_string())?.found_idle(&name, &zone);
      return Err(match mine {
        Some(port) => format!("nothing answers on port {port} of this Mac: start the service, then press Open again"),
        None => {
          format!("the device that shares {name} answers, but nothing answers behind it: the service there is stopped")
        }
      });
    }
  }
  // Two presses in a row: the first may have opened it while this one probed.
  if let Some(w) = handle.get_webview_window(&label) {
    return w.set_focus().map_err(|e| e.to_string());
  }
  let url: Url = format!("http://{name}.ipvp/").parse().map_err(|e| format!("{e}"))?;
  let mut store = [0u8; 16];
  store.copy_from_slice(&digest[..16]);
  let shown = name.clone();
  WebviewWindowBuilder::new(&handle, label, WebviewUrl::External(url))
    .title(&name)
    .inner_size(1000.0, 720.0)
    .proxy_url(app.paths.ports.proxy_url().parse().map_err(|e| format!("{e}"))?)
    .data_store_identifier(store)
    .on_navigation({
      let name = name.clone();
      move |url| stays_in_service(&name, url)
    })
    .on_page_load(move |_w, p| {
      let ev = match p.event() {
        PageLoadEvent::Started => "page-started",
        PageLoadEvent::Finished => "page-finished",
      };
      say!("TIMING {ev} {shown} {}ms after open", started.elapsed().as_millis());
    })
    .build()
    .map_err(|e| e.to_string())?;
  say!("TIMING window-built {}ms after open", started.elapsed().as_millis());
  Ok(())
}

#[derive(Serialize)]
struct Pairing {
  net_id: String,
  uri: String,
  qr: String,
}

// Off the main thread: it can wait for a lock that boot or another command holds.
#[tauri::command(async)]
fn pairing(app: State<'_, App>) -> Result<Pairing, String> {
  let net_id = app
    .boot
    .lock()
    .map_err(|e| e.to_string())?
    .net_id
    .clone()
    .ok_or("this Mac is in an open network: there is no pairing link")?;
  let uri = identity::pairing_uri(&app.paths.net_key())?;
  let code = qrcode::QrCode::new(uri.as_bytes()).map_err(|e| e.to_string())?;
  let svg = code
    .render::<qrcode::render::svg::Color>()
    .min_dimensions(220, 220)
    .build();
  let qr = format!("data:image/svg+xml;base64,{}", BASE64.encode(svg.as_bytes()));
  Ok(Pairing { net_id, uri, qr })
}

/// Joins the network of a pairing link: replaces this Mac's net_key, stops what
/// was shared with the old key, forgets it, and restarts the daemon with the new one.
// Off the main thread: it can wait for a lock that boot or another command holds.
#[tauri::command(async)]
fn join(app: State<'_, App>, uri: String) -> Result<String, String> {
  let uri = identity::check_pairing_uri(&uri)?;
  let mut procs = app.procs.lock().map_err(|e| e.to_string())?;
  if procs.attached {
    return Err("ipvp up was started outside the app: stop it, then join from here".into());
  }
  let out = std::process::Command::new(&app.paths.bin)
    .args(["pair", &uri, "--out", &app.paths.net_key().to_string_lossy()])
    .env("HOME", &app.paths.home)
    .env("NO_COLOR", "1")
    .output()
    .map_err(|e| e.to_string())?;
  if !out.status.success() {
    return Err(format!(
      "ipvp pair failed: {}",
      String::from_utf8_lossy(&out.stderr).trim()
    ));
  }
  procs.stop_all();
  // What was shared belongs to the old network: the new one starts with nothing.
  saved::clear(&saved::path(&app.paths.dir()))?;
  procs.start_daemon(&app.paths, &app.log)?;
  let id = daemon::identity(&app.paths)?;
  let net_id = id.net_id.ok_or("ipvp id shows no network after the join")?;
  let mut b = app.boot.lock().map_err(|e| e.to_string())?;
  // A daemon that failed at launch runs now: the window stops saying it did not start.
  b.error = None;
  b.zone_id = Some(id.zone_id);
  b.net_id = Some(net_id.clone());
  Ok(net_id)
}

/// A service window loads only its own service: http://<name>.ipvp/, any path.
/// A link or a redirect elsewhere, the app's own tauri:// pages included, is not
/// followed.
fn stays_in_service(name: &str, url: &Url) -> bool {
  url.as_str() == "about:blank" || (url.scheme() == "http" && url.host_str() == Some(&format!("{name}.ipvp")))
}

/// The menu bar icon: icons/source/tray.svg rendered at 44 px (22 pt on a Retina screen).
fn tray_icon() -> tauri::image::Image<'static> {
  tauri::include_image!("icons/tray.png")
}

const TRAY: &str = "main";

/// What a click on an entry of the menu bar menu does.
fn on_menu(h: &AppHandle, id: &str) {
  match id {
    tray::SHOW => show_main(h),
    tray::QUIT => h.exit(0),
    tray::COPY_ZONE => {
      let zone = h.state::<App>().boot.lock().ok().and_then(|b| b.zone_id.clone());
      if let Some(zone) = zone
        && let Err(e) = copy(&zone)
      {
        show_main(h);
        let _ = h.emit_to("main", "notice", format!("The zone ID was not copied: {e}"));
      }
    }
    // The window opens on the part of the page the entry names.
    tray::SHARE | tray::PAIR => {
      show_main(h);
      let _ = h.emit_to("main", "focus", id);
    }
    _ => {
      if let Some(name) = id.strip_prefix(tray::OPEN_PREFIX) {
        let (h, name) = (h.clone(), name.to_string());
        // A name that leads nowhere is said in the main window, as for its Open.
        tauri::async_runtime::spawn(async move {
          if let Err(e) = open_service(h.clone(), name).await {
            show_main(&h);
            let _ = h.emit_to("main", "notice", e);
          }
        });
      }
    }
  }
}

/// Puts text on the clipboard of this Mac. In a debug build IPVP_DESKTOP_PBCOPY
/// names another command, so a script checks the copy without the real clipboard.
fn copy(text: &str) -> Result<(), String> {
  use std::io::Write;
  #[cfg(debug_assertions)]
  let cmd = std::env::var("IPVP_DESKTOP_PBCOPY").unwrap_or_else(|_| "/usr/bin/pbcopy".into());
  #[cfg(not(debug_assertions))]
  let cmd = "/usr/bin/pbcopy";
  let mut child = std::process::Command::new(&cmd)
    .stdin(std::process::Stdio::piped())
    .spawn()
    .map_err(|e| format!("pbcopy: {e}"))?;
  child
    .stdin
    .take()
    .ok_or("pbcopy: no input")?
    .write_all(text.as_bytes())
    .map_err(|e| format!("pbcopy: {e}"))?;
  match child.wait() {
    Ok(st) if st.success() => Ok(()),
    Ok(st) => Err(format!("pbcopy: {st}")),
    Err(e) => Err(format!("pbcopy: {e}")),
  }
}

/// Sets the menu bar menu again when where this Mac stands, the services, or
/// the names of their devices have changed since it was last set.
fn refresh_tray(h: &AppHandle) {
  let app = h.state::<App>();
  let boot = app.boot.lock().map(|b| b.clone()).unwrap_or_default();
  let net = daemon::services(&app.paths.ports);
  let names = app.device_names.lock().map(|n| n.clone()).unwrap_or_default();
  let zone = boot.zone_id.as_deref();
  let state = tray::State {
    started: boot.done,
    error: boot.error.is_some(),
    up: daemon::status(&app.paths.ports).is_some(),
    zone,
    net: boot.net_id.is_some(),
    devices: net.as_ref().zip(zone).map(|(n, z)| n.other_devices(z)),
  };
  let items = tray::full(&state, net.as_ref(), &names);
  let Ok(mut last) = app.tray_items.lock() else { return };
  if *last == items {
    return;
  }
  if let Some(t) = h.tray_by_id(TRAY)
    && let Ok(m) = tray::menu(h, &items)
    && t.set_menu(Some(m)).is_ok()
  {
    *last = items;
  }
}

fn show_main(handle: &AppHandle) {
  if let Some(w) = handle.get_webview_window("main") {
    let _ = w.show();
    let _ = w.set_focus();
  }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  let started = Instant::now();
  tauri::Builder::default()
    // Started at login, IPVP opens in the menu bar only: --autostart hides the window.
    .plugin(
      tauri_plugin_autostart::Builder::new()
        .app_name("io.github.fabriziosalmi.ipvp-desktop")
        .args(["--autostart"])
        .build(),
    )
    .invoke_handler(tauri::generate_handler![
      ui_ready,
      login_item,
      set_login_item,
      snapshot,
      share,
      restart_share,
      name_device,
      listening,
      unshare,
      open_service,
      pairing,
      join,
      versions,
      reach_settings,
      set_reach,
      e2e_report
    ])
    .setup(move |a| {
      let home = std::env::var_os("IPVP_DESKTOP_HOME")
        .map(PathBuf::from)
        .or_else(|| a.path().home_dir().ok())
        .ok_or("no home directory")?;
      let bin = daemon::bundled_ipvp()?;
      // IPVP_DESKTOP_PORT_OFFSET moves every port of this instance, and gives it
      // its own logs and pid file, so a second one can run beside it.
      let offset: u16 = match std::env::var("IPVP_DESKTOP_PORT_OFFSET") {
        Ok(v) => v
          .parse()
          .map_err(|_| format!("IPVP_DESKTOP_PORT_OFFSET={v:?} is not a number"))?,
        Err(_) => 0,
      };
      let ports = daemon::Ports::with_offset(offset)?;
      let mut logs = a.path().app_log_dir()?;
      if offset > 0 {
        logs = logs.join(format!("ports+{offset}"));
      }
      std::fs::create_dir_all(&logs)?;
      let paths = Paths { home, bin, ports };
      let device_names = Mutex::new(devices::load(&devices::path(&paths.dir())));
      a.manage(App {
        paths,
        log: logs.join("ipvp-up.log"),
        pidfile: logs.join("children.pid"),
        started,
        procs: Mutex::new(Processes::with_pidfile(logs.join("children.pid"))),
        boot: Mutex::new(Boot::default()),
        ui_ready: Default::default(),
        device_names,
        polls: Default::default(),
        tray_items: Default::default(),
        e2e_value: Default::default(),
      });
      let h = a.handle().clone();
      std::thread::spawn(move || boot(&h.state::<App>()));
      // The window is created hidden; a launch at login leaves it so, in the menu bar.
      if !std::env::args().any(|arg| arg == "--autostart")
        && let Some(w) = a.get_webview_window("main")
      {
        w.show()?;
      }
      #[cfg(debug_assertions)]
      if let Ok(script) = std::env::var("IPVP_DESKTOP_E2E") {
        let h = a.handle().clone();
        std::thread::spawn(move || e2e::run(h, script));
      }

      // A TERM, INT or HUP quits the app the normal way, which stops its ipvp
      // processes; without this they would outlive it.
      let mut signals = signal_hook::iterator::Signals::new([
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
      ])?;
      let h = a.handle().clone();
      std::thread::spawn(move || {
        if signals.forever().next().is_some() {
          h.exit(0);
        }
      });

      TrayIconBuilder::with_id(TRAY)
        .menu(&tray::menu(
          a.handle(),
          &tray::full(&tray::State::default(), None, &Default::default()),
        )?)
        .tooltip("IPVP")
        // Black on transparent, drawn by macOS in the menu bar's own color.
        .icon(tray_icon())
        .icon_as_template(true)
        .on_menu_event(|h, e| on_menu(h, e.id().as_ref()))
        .build(a)?;
      let h = a.handle().clone();
      std::thread::spawn(move || {
        loop {
          refresh_tray(&h);
          std::thread::sleep(std::time::Duration::from_secs(2));
        }
      });
      Ok(())
    })
    .on_window_event(|w, e| {
      // Closing the main window keeps IPVP running in the menu bar.
      if w.label() == "main"
        && let WindowEvent::CloseRequested { api, .. } = e
      {
        api.prevent_close();
        let _ = w.hide();
      }
    })
    .build(tauri::generate_context!())
    .expect("error while building the IPVP app")
    .run(|h, e| {
      if let RunEvent::Exit = e
        && let Some(app) = h.try_state::<App>()
        && let Ok(mut p) = app.procs.lock()
      {
        // Before the processes stop: nothing may start ipvp up again after them.
        p.quitting = true;
        p.stop_all();
      }
    });
}

#[cfg(test)]
mod tests {
  #[test]
  fn a_service_window_stays_within_its_service() {
    let ok = |u: &str| super::stays_in_service("web.abcdefghijklmnop", &u.parse().unwrap());
    assert!(ok("http://web.abcdefghijklmnop.ipvp/"));
    assert!(ok("http://web.abcdefghijklmnop.ipvp/a/b?c=d#e"));
    assert!(ok("about:blank"));
    assert!(!ok("tauri://localhost/"), "the app's own page");
    assert!(!ok("http://localhost:7358/services"));
    assert!(!ok("https://web.abcdefghijklmnop.ipvp/"));
    assert!(!ok("http://api.abcdefghijklmnop.ipvp/"), "another service");
    assert!(!ok("http://web.abcdefghijklmnop.ipvp.evil.example/"));
    assert!(!ok("file:///etc/passwd"));
  }

  #[test]
  fn the_bundle_lets_service_windows_load_plain_http_under_ipvp_only() {
    // scripts/bundle-open.sh proves the effect in a built bundle; this keeps the
    // exception in place, and no wider, on every run of the unit tests.
    let plist = include_str!("../Info.plist");
    let body: String = plist[plist.find("-->").expect("the comment ends")..]
      .split_whitespace()
      .collect();
    assert!(body.contains(concat!(
      "<key>NSAppTransportSecurity</key><dict><key>NSExceptionDomains</key><dict>",
      "<key>ipvp</key><dict><key>NSIncludesSubdomains</key><true/>",
      "<key>NSExceptionAllowsInsecureHTTPLoads</key><true/></dict></dict></dict>"
    )));
    assert!(
      !body.contains("NSAllowsArbitraryLoads"),
      "no exception wider than names under ipvp"
    );
  }

  #[test]
  fn the_menu_bar_icon_is_black_on_transparent_at_44_px() {
    let i = super::tray_icon();
    assert_eq!((i.width(), i.height()), (44, 44));
    let px: Vec<&[u8]> = i.rgba().chunks(4).collect();
    assert_eq!(px[0][3], 0, "the corner is transparent");
    assert!(px.iter().any(|p| p[3] == 255), "the glyph is opaque");
    assert!(
      px.iter()
        .filter(|p| p[3] > 0)
        .all(|p| p[0] < 16 && p[1] < 16 && p[2] < 16),
      "every drawn pixel is black, as a template image is"
    );
  }
}
