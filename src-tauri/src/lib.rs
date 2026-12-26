mod daemon;
mod identity;
mod names;

use daemon::{Paths, Processes, ShareInfo};
use data_encoding::BASE64;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, RunEvent, State, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

struct App {
  paths: Paths,
  log: PathBuf,
  pidfile: PathBuf,
  started: Instant,
  procs: Mutex<Processes>,
  boot: Mutex<Boot>,
}

#[derive(Default, Clone, Serialize)]
struct Boot {
  done: bool,
  created_identity: bool,
  error: Option<String>,
  zone_id: Option<String>,
}

#[derive(Serialize)]
struct Snapshot {
  boot: Boot,
  net_id: Option<String>,
  attached: bool,
  status: Option<serde_json::Value>,
  shares: Vec<ShareInfo>,
}

/// Prints how long a step took since launch, for the first-30-seconds measurement.
fn timing(app: &App, what: &str) {
  println!("TIMING {what} {}ms", app.started.elapsed().as_millis());
}

fn boot(app: &App) {
  let result = (|| -> Result<(bool, String), String> {
    let reaped = daemon::reap_orphans(&app.pidfile, &app.paths.bin);
    if reaped > 0 {
      println!("stopped {reaped} ipvp process(es) left by a previous run");
    }
    let created = daemon::ensure_identity(&app.paths)?;
    let zone = identity::zone_id(&app.paths.root_key())?;
    app
      .procs
      .lock()
      .map_err(|e| e.to_string())?
      .start_daemon(&app.paths, &app.log)?;
    Ok((created, zone))
  })();
  let mut b = app.boot.lock().expect("boot lock");
  b.done = true;
  match result {
    Ok((created, zone)) => {
      b.created_identity = created;
      b.zone_id = Some(zone);
      timing(app, "ready");
    }
    Err(e) => {
      b.error = Some(e);
      timing(app, "boot-failed");
    }
  }
}

/// Debug builds only: IPVP_DESKTOP_E2E=<port> plays a user in the main window,
/// through the page's own form and buttons: share the service on <port> as
/// "web", then press its Open button. The TIMING lines measure each step.
#[cfg(debug_assertions)]
fn autopilot(h: AppHandle, port: u16) {
  let wait = |cond: &dyn Fn() -> bool| {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !cond() && Instant::now() < deadline {
      std::thread::sleep(Duration::from_millis(50));
    }
  };
  let app = h.state::<App>();
  wait(&|| app.boot.lock().is_ok_and(|b| b.done));
  let Some(w) = h.get_webview_window("main") else { return };
  timing(&app, "e2e-share-click");
  let _ = w.eval(format!(
    "document.getElementById('share-port').value='{port}';document.getElementById('share-form').requestSubmit();"
  ));
  wait(&|| app.procs.lock().is_ok_and(|mut p| !p.shares("").is_empty()));
  // The list is drawn by the next snapshot poll (1s): wait for its button.
  std::thread::sleep(Duration::from_millis(1200));
  timing(&app, "e2e-open-click");
  let _ = w.eval("document.querySelector('#shares li button').click();");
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

#[tauri::command]
fn snapshot(app: State<'_, App>) -> Result<Snapshot, String> {
  let boot = app.boot.lock().map_err(|e| e.to_string())?.clone();
  let net_id = identity::network(&app.paths.net_key()).ok().map(|n| n.net_id);
  let mut procs = app.procs.lock().map_err(|e| e.to_string())?;
  let shares = boot.zone_id.as_deref().map(|z| procs.shares(z)).unwrap_or_default();
  Ok(Snapshot {
    boot,
    net_id,
    attached: procs.attached,
    status: daemon::status(),
    shares,
  })
}

#[derive(Serialize)]
struct Shared {
  share: ShareInfo,
  /// Nothing answered on the port when it was shared.
  idle: bool,
}

#[tauri::command]
fn share(app: State<'_, App>, service: String, port: u32) -> Result<Shared, String> {
  let service = names::label(&service)?;
  let port = names::port(port)?;
  let zone = zone(&app)?;
  if !app.paths.net_key().is_file() {
    return Err("this Mac is not in a private network: join one first".into());
  }
  let addr = SocketAddr::from(([127, 0, 0, 1], port));
  let idle = TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_err();
  let info = app
    .procs
    .lock()
    .map_err(|e| e.to_string())?
    .share(&app.paths, &service, port, &zone)?;
  timing(&app, &format!("shared {}", info.name));
  Ok(Shared { share: info, idle })
}

#[tauri::command]
fn unshare(app: State<'_, App>, service: String) -> Result<bool, String> {
  let service = names::label(&service)?;
  Ok(app.procs.lock().map_err(|e| e.to_string())?.unshare(&service))
}

/// Opens a service in its own window, through the ipvp proxy, with browsing data
/// kept apart from the app and from every other service. The window gets no
/// IPC permissions (capabilities/default.json names only "main").
#[tauri::command]
fn open_service(handle: AppHandle, name: String) -> Result<(), String> {
  let name = names::service_name(&name)?;
  let digest = Sha256::digest(name.as_bytes());
  let label = format!("svc-{}", data_encoding::HEXLOWER.encode(&digest[..6]));
  if let Some(w) = handle.get_webview_window(&label) {
    w.show().map_err(|e| e.to_string())?;
    return w.set_focus().map_err(|e| e.to_string());
  }
  let url: Url = format!("http://{name}.ipvp/").parse().map_err(|e| format!("{e}"))?;
  let mut store = [0u8; 16];
  store.copy_from_slice(&digest[..16]);
  let started = Instant::now();
  let shown = name.clone();
  WebviewWindowBuilder::new(&handle, label, WebviewUrl::External(url))
    .title(&name)
    .inner_size(1000.0, 720.0)
    .proxy_url(daemon::PROXY_URL.parse().map_err(|e| format!("{e}"))?)
    .data_store_identifier(store)
    .on_page_load(move |_w, p| {
      if matches!(p.event(), PageLoadEvent::Finished) {
        println!(
          "TIMING page-finished {shown} {}ms after open",
          started.elapsed().as_millis()
        );
      }
    })
    .build()
    .map_err(|e| e.to_string())?;
  Ok(())
}

#[derive(Serialize)]
struct Pairing {
  net_id: String,
  uri: String,
  qr: String,
}

#[tauri::command]
fn pairing(app: State<'_, App>) -> Result<Pairing, String> {
  let n = identity::network(&app.paths.net_key())?;
  let code = qrcode::QrCode::new(n.pairing_uri.as_bytes()).map_err(|e| e.to_string())?;
  let svg = code
    .render::<qrcode::render::svg::Color>()
    .min_dimensions(220, 220)
    .build();
  let qr = format!("data:image/svg+xml;base64,{}", BASE64.encode(svg.as_bytes()));
  Ok(Pairing {
    net_id: n.net_id,
    uri: n.pairing_uri,
    qr,
  })
}

/// Joins the network of a pairing link: replaces this Mac's net_key, stops what
/// was shared with the old key and restarts the daemon with the new one.
#[tauri::command]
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
  procs.start_daemon(&app.paths, &app.log)?;
  Ok(identity::network(&app.paths.net_key())?.net_id)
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
    .invoke_handler(tauri::generate_handler![
      snapshot,
      share,
      unshare,
      open_service,
      pairing,
      join
    ])
    .setup(move |a| {
      let home = std::env::var_os("IPVP_DESKTOP_HOME")
        .map(PathBuf::from)
        .or_else(|| a.path().home_dir().ok())
        .ok_or("no home directory")?;
      let bin = daemon::bundled_ipvp()?;
      let logs = a.path().app_log_dir()?;
      std::fs::create_dir_all(&logs)?;
      a.manage(App {
        paths: Paths { home, bin },
        log: logs.join("ipvp-up.log"),
        pidfile: logs.join("children.pid"),
        started,
        procs: Mutex::new(Processes::with_pidfile(logs.join("children.pid"))),
        boot: Mutex::new(Boot::default()),
      });
      let h = a.handle().clone();
      std::thread::spawn(move || boot(&h.state::<App>()));
      #[cfg(debug_assertions)]
      if let Some(port) = std::env::var("IPVP_DESKTOP_E2E").ok().and_then(|p| p.parse().ok()) {
        let h = a.handle().clone();
        std::thread::spawn(move || autopilot(h, port));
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

      let open = MenuItemBuilder::with_id("open", "Open IPVP").build(a)?;
      let quit = MenuItemBuilder::with_id("quit", "Quit IPVP").build(a)?;
      let menu = MenuBuilder::new(a).items(&[&open, &quit]).build()?;
      let mut tray = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("IPVP")
        .on_menu_event(|h, e| match e.id().as_ref() {
          "open" => show_main(h),
          "quit" => h.exit(0),
          _ => {}
        });
      if let Some(icon) = a.default_window_icon() {
        tray = tray.icon(icon.clone());
      }
      tray.build(a)?;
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
        p.stop_all();
      }
    });
}
