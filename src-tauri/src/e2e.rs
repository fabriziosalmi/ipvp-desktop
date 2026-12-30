//! Debug builds only: IPVP_DESKTOP_E2E plays a user in the main window, through
//! the page's own forms and buttons, so a measurement runs the same code a click
//! runs. Steps, separated by ';':
//!
//!   share <port>      share 127.0.0.1:<port> as "web"
//!   open-share        press Open on the first shared service
//!   stop-share        press Stop on the first shared service
//!   restart-share     once a share has stopped on its own, press its Restart
//!   export <dir>      write this Mac's zone_id to <dir>/zone and its pairing link
//!                     to <dir>/pairing (0600), for a second instance to read
//!   join <dir>        paste <dir>/pairing into Join and confirm
//!   open <dir>        open web.<zone_id in <dir>/zone>
//!   open-listed <dir> press Open on web.<zone_id in <dir>/zone> in the network list
//!   login-item on|off press "Start IPVP at login" until it is on or off
//!   rename-device <dir> <name>
//!                     press Rename on the device whose zone_id is in <dir>/zone,
//!                     type <name> and save
//!   device-name <dir> <name>
//!                     passes while the app keeps <name> (empty: no name) for the
//!                     device whose zone_id is in <dir>/zone
//!   tray-open <dir> <heading>
//!                     once the menu bar menu lists web.<zone_id in <dir>/zone>
//!                     under <heading>, does what a click on it does (a script
//!                     cannot click a menu bar menu) and waits for its window
//!   tray-status <text>
//!                     passes once the first line of the menu bar menu is <text>
//!   tray-action <id>  once the menu bar menu has the entry <id> (copy-zone, share,
//!                     pair), does what a click on it does; share and pair pass
//!                     once the main window is on screen
//!   listen-share <port>
//!                     presses the button the Share form offers for <port>, fails
//!                     if that press alone shares it, then presses Share and waits
//!                     for a share on it
//!   expect <js>       passes once the page's JavaScript expression <js> is true;
//!                     the page reports it through e2e_report, so a step reads
//!                     what is shown and where the focus is
//!   scroll-end        scrolls the window to its end (for a capture of the lower part)
//!   hidden            passes only while the main window is not on screen
//!   wait <ms>         pause
//!
//! Each step prints a TIMING line, in milliseconds since launch.

use crate::{App, daemon, identity, timing};
use std::path::Path;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

fn wait_until(cond: &dyn Fn() -> bool) -> bool {
  let deadline = Instant::now() + Duration::from_secs(30);
  while !cond() {
    if Instant::now() > deadline {
      return false;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  true
}

/// Every value put into the JavaScript that `eval` runs goes through here, so it
/// reaches the page as one JSON string literal and never as code. `eval` exists
/// only in this debug-only module, to press the page's own buttons in a test.
fn js_string(s: &str) -> String {
  serde_json::to_string(s).expect("a string serializes")
}

pub fn run(h: AppHandle, script: String) {
  let app = h.state::<App>();
  wait_until(&|| app.boot.lock().is_ok_and(|b| b.done));
  // A user cannot press a button before the page has loaded its script.
  wait_until(&|| app.ui_ready.load(std::sync::atomic::Ordering::SeqCst));
  let Some(w) = h.get_webview_window("main") else { return };
  let eval = |js: String| {
    let _ = w.eval(js);
  };
  for step in script.split(';').map(str::trim).filter(|s| !s.is_empty()) {
    let (cmd, arg) = step.split_once(' ').unwrap_or((step, ""));
    let dir = Path::new(arg);
    timing(&app, &format!("e2e {step}"));
    let ok = match cmd {
      "share" => {
        eval(format!(
          "document.getElementById('share-name').value='web';document.getElementById('share-port').value={};document.getElementById('share-form').requestSubmit();",
          js_string(arg)
        ));
        wait_until(&|| app.procs.lock().is_ok_and(|mut p| !p.shares("").is_empty()))
      }
      "open-share" => {
        // The list is drawn by the page's next snapshot poll (every second).
        std::thread::sleep(Duration::from_millis(1200));
        eval("document.querySelector('#shares li button').click();".into());
        true
      }
      "stop-share" => wait_until(&|| {
        eval("document.querySelector('#shares li button:last-of-type')?.click();".into());
        std::thread::sleep(Duration::from_millis(300));
        app.procs.lock().is_ok_and(|mut p| p.shares("").is_empty())
      }),
      "restart-share" => {
        let stopped = || {
          app
            .procs
            .lock()
            .ok()
            .and_then(|mut p| p.shares("").into_iter().find_map(|s| s.stopped))
        };
        let seen = wait_until(&|| stopped().is_some());
        timing(&app, &format!("stopped: {}", stopped().unwrap_or_default()));
        let press = "[...document.querySelectorAll('#shares li button')].find(b=>b.getAttribute('aria-label')==='Restart')?.click();";
        let running = || {
          app.procs.lock().is_ok_and(|mut p| {
            let s = p.shares("");
            !s.is_empty() && s.iter().all(|x| x.stopped.is_none())
          })
        };
        // The button appears at the page's next poll (every second); a press is
        // given 3 s to bring the share back before the next one.
        seen
          && wait_until(&|| {
            eval(press.into());
            let until = Instant::now() + Duration::from_secs(3);
            while Instant::now() < until && !running() {
              std::thread::sleep(Duration::from_millis(100));
            }
            running()
          })
      }
      "export" => {
        let zone = app.boot.lock().ok().and_then(|b| b.zone_id.clone()).unwrap_or_default();
        let link = identity::pairing_uri(&app.paths.net_key()).unwrap_or_default();
        let pairing = dir.join("pairing");
        // The link carries the net_key: the file is created 0600, never wider.
        let secret = {
          use std::io::Write;
          use std::os::unix::fs::OpenOptionsExt;
          std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&pairing)
            .and_then(|mut f| f.write_all(link.as_bytes()))
            .is_ok()
        };
        let written = secret && std::fs::write(dir.join("zone"), &zone).is_ok();
        written && !zone.is_empty() && !link.is_empty()
      }
      "join" => {
        let pairing = dir.join("pairing");
        wait_until(&|| pairing.is_file());
        let link = std::fs::read_to_string(&pairing).unwrap_or_default();
        eval(format!(
          "document.getElementById('join-uri').value={};document.getElementById('join-form').requestSubmit();\
           setTimeout(()=>document.getElementById('join-yes').click(),300);",
          js_string(link.trim())
        ));
        wait_until(&|| identity::pairing_uri(&app.paths.net_key()).is_ok_and(|u| u == link.trim()))
      }
      "open" => {
        let zone_file = dir.join("zone");
        wait_until(&|| zone_file.is_file());
        let zone = std::fs::read_to_string(&zone_file).unwrap_or_default();
        eval(format!(
          "document.getElementById('open-toggle').click();document.getElementById('open-name').value={};\
           document.getElementById('open-form').requestSubmit();",
          js_string(&format!("web.{}", zone.trim()))
        ));
        true
      }
      "open-listed" => {
        // Press Open on web.<zone_id in <dir>/zone> in the network list, once the page shows it.
        let zone_file = dir.join("zone");
        wait_until(&|| zone_file.is_file());
        let name = format!("web.{}", std::fs::read_to_string(&zone_file).unwrap_or_default().trim());
        let listed =
          wait_until(&|| daemon::services(&app.paths.ports).is_some_and(|s| s.services.iter().any(|x| x.name == name)));
        timing(&app, &format!("listed {name}"));
        let press = format!(
          "[...document.querySelectorAll('#devices button')].find(b=>b.dataset.name==={})?.click();",
          js_string(&name)
        );
        let opened = wait_until(&|| {
          eval(press.clone());
          std::thread::sleep(Duration::from_millis(300));
          h.webview_windows().keys().any(|l| l.starts_with("svc-"))
        });
        listed && opened
      }
      "rename-device" => {
        let (d, name) = arg.split_once(' ').unwrap_or((arg, ""));
        let zone_file = Path::new(d).join("zone");
        wait_until(&|| zone_file.is_file());
        let z = std::fs::read_to_string(&zone_file)
          .unwrap_or_default()
          .trim()
          .to_string();
        let head = format!(
          "[...document.querySelectorAll('.device-head')].find(h=>h.dataset.zone==={})",
          js_string(&z)
        );
        let stored = || {
          app
            .device_names
            .lock()
            .is_ok_and(|n| n.get(&z).map_or("", String::as_str) == name.trim())
        };
        // The heading appears at the page's poll once the device's services are
        // listed: press Rename, then fill the form and save, until the app keeps it.
        // The form is filled after the page has asked for two more snapshots, so
        // it has redrawn at least once with the form open, as for a user who
        // takes a moment to type. A fixed pause would not do: WebKit slows the
        // page's timers when its window is not drawn.
        let polls = || app.polls.load(std::sync::atomic::Ordering::SeqCst);
        let rename = format!(
          "{{const h={head};if(h&&!h.querySelector('form'))[...h.querySelectorAll('button')].find(b=>b.getAttribute('aria-label')==='Rename')?.click();}}"
        );
        let save = format!(
          "{{const f={head}?.querySelector('form');if(f){{f.querySelector('input').value={};f.requestSubmit();}}}}",
          js_string(name)
        );
        wait_until(&|| {
          eval(rename.clone());
          let seen = polls();
          wait_until(&|| polls() >= seen + 2);
          eval(save.clone());
          std::thread::sleep(Duration::from_millis(500));
          stored()
        })
      }
      "device-name" => {
        let (d, name) = arg.split_once(' ').unwrap_or((arg, ""));
        let z = std::fs::read_to_string(Path::new(d).join("zone")).unwrap_or_default();
        let kept = app.device_names.lock().ok().and_then(|n| n.get(z.trim()).cloned());
        timing(&app, &format!("device name {:?}", kept.as_deref().unwrap_or("")));
        kept.as_deref().unwrap_or("") == name.trim()
      }
      "tray-open" => {
        let (d, heading) = arg.split_once(' ').unwrap_or((arg, ""));
        let zone_file = Path::new(d).join("zone");
        wait_until(&|| zone_file.is_file());
        let name = format!("web.{}", std::fs::read_to_string(&zone_file).unwrap_or_default().trim());
        // The heading, then services only, down to the name.
        let under = |items: &[crate::tray::Item]| {
          use crate::tray::Item;
          let Some(h) = items.iter().position(|i| *i == Item::Note(heading.into())) else {
            return false;
          };
          items[h + 1..]
            .iter()
            .map_while(|i| match i {
              Item::Service { name, .. } => Some(name),
              _ => None,
            })
            .any(|n| *n == name)
        };
        let listed = wait_until(&|| app.tray_items.lock().is_ok_and(|i| under(&i)));
        timing(&app, &format!("tray lists {name} under {heading:?}: {listed}"));
        if listed {
          crate::on_menu(&h, &format!("{}{name}", crate::tray::OPEN_PREFIX));
        }
        listed && wait_until(&|| h.webview_windows().keys().any(|l| l.starts_with("svc-")))
      }
      "tray-status" => {
        let first = || {
          app.tray_items.lock().ok().and_then(|i| match i.first() {
            Some(crate::tray::Item::Note(t)) => Some(t.clone()),
            _ => None,
          })
        };
        let ok = wait_until(&|| first().as_deref() == Some(arg));
        timing(&app, &format!("tray status {:?}", first().unwrap_or_default()));
        ok
      }
      "tray-action" => {
        use crate::tray::Item;
        let listed = wait_until(&|| {
          app
            .tray_items
            .lock()
            .is_ok_and(|i| i.iter().any(|it| matches!(it, Item::Action { id, .. } if id == arg)))
        });
        if listed {
          crate::on_menu(&h, arg);
        }
        listed
          && match arg {
            crate::tray::SHARE | crate::tray::PAIR => wait_until(&|| w.is_visible().unwrap_or(false)),
            _ => true,
          }
      }
      "listen-share" => {
        let port: u16 = arg.parse().unwrap_or(0);
        let t = Instant::now();
        let found = crate::listening::now().unwrap_or_default();
        let mine = found.iter().find(|l| l.port == port);
        timing(
          &app,
          &format!(
            "listening {} port(s) in {} ms; {port}: {:?}",
            found.len(),
            t.elapsed().as_millis(),
            mine.map(|l| (&l.program, &l.name))
          ),
        );
        // The button is drawn once the page has read the list; the focus reads it again.
        let press = format!(
          "document.getElementById('share-name').focus();\
           document.querySelector('#listening button[data-port=\"{port}\"]')?.click();"
        );
        let submit = "document.getElementById('share-form').requestSubmit();";
        let polls = || app.polls.load(std::sync::atomic::Ordering::SeqCst);
        // A press only fills the form: after it the page has asked for two more
        // snapshots (it ran the press and drew again) and nothing is shared yet.
        let alone = std::cell::Cell::new(false);
        let shared = || {
          app
            .procs
            .lock()
            .ok()
            .and_then(|mut p| p.shares("").into_iter().find(|s| s.port == port))
        };
        let ok = wait_until(&|| {
          eval(press.clone());
          let seen = polls();
          wait_until(&|| polls() >= seen + 2);
          if shared().is_some() {
            alone.set(true);
            return true;
          }
          eval(submit.into());
          std::thread::sleep(Duration::from_millis(500));
          shared().is_some()
        });
        timing(&app, &format!("listen-share press alone shared: {}", alone.get()));
        timing(
          &app,
          &format!(
            "listen-share name {:?}",
            shared().map(|s| s.service).unwrap_or_default()
          ),
        );
        ok && !alone.get()
      }
      "login-item" => {
        // Press the page's checkbox; on/off is the state it must end in.
        let want = arg == "on";
        eval("document.getElementById('login-item').click();".into());
        wait_until(&|| {
          use tauri_plugin_autostart::ManagerExt;
          h.autolaunch().is_enabled().is_ok_and(|e| e == want)
        })
      }
      "expect" => {
        // The expression is the script's own text, run in the page as a user would not.
        let ask = format!(
          "(()=>{{let v;try{{v=String(Boolean({arg}))}}catch(e){{v='error: '+e}}\
           window.__TAURI__.core.invoke('e2e_report',{{value:v}});}})();"
        );
        let got = || app.e2e_value.lock().ok().and_then(|v| v.clone());
        let ok = wait_until(&|| {
          eval(ask.clone());
          std::thread::sleep(Duration::from_millis(200));
          got().as_deref() == Some("true")
        });
        timing(&app, &format!("expect {arg} -> {}", got().unwrap_or_default()));
        if let Ok(mut v) = app.e2e_value.lock() {
          *v = None;
        }
        ok
      }
      "reach" => {
        // <on|off> <peers|->: Settings filled in and saved as a user would (the old
        // peers removed, these typed in the field); done once the app runs with
        // them and every share runs again.
        let (sw, peers) = arg.split_once(' ').unwrap_or((arg, "-"));
        let peers = if peers == "-" { "" } else { peers };
        let want = crate::reach::Settings {
          tailnet: sw == "on",
          peers: crate::reach::peers(peers).unwrap_or_default(),
        };
        // Settings reads the saved values when it opens: fill it in after that.
        let polls = || app.polls.load(std::sync::atomic::Ordering::SeqCst);
        let seen = polls();
        eval(
          "if(document.getElementById('settings-view').hidden)document.getElementById('settings-open').click();".into(),
        );
        wait_until(&|| polls() >= seen + 2);
        eval(format!(
          "document.getElementById('reach-tailnet').checked={};reachPeers=[];renderPeers();\
           document.getElementById('reach-peers').value={};document.getElementById('reach-form').requestSubmit();",
          sw == "on",
          js_string(peers)
        ));
        wait_until(&|| {
          app
            .procs
            .lock()
            .is_ok_and(|mut p| p.reach == want && p.shares("").iter().all(|s| s.stopped.is_none()))
        })
      }
      "scroll-end" => {
        eval("window.scrollTo(0, document.body.scrollHeight);".into());
        true
      }
      "hidden" => w.is_visible().is_ok_and(|v| !v),
      "wait" => {
        std::thread::sleep(Duration::from_millis(arg.parse().unwrap_or(0)));
        true
      }
      _ => false,
    };
    timing(&app, &format!("e2e {step} {}", if ok { "done" } else { "FAILED" }));
  }
  timing(&app, "e2e end");
}
