#!/usr/bin/env python3
"""Disable each guarded check in turn and require its test to fail.

Each case names a file, an exact snippet and the snippet that disables the check,
and the test that guards it. The script refuses a dirty work tree, runs every
guarding test on the intact tree first, then applies one mutation at a time,
runs the test and restores the file with git.

A guard named "sh:<script>" is a script that drives a debug build of the app:
the case rebuilds it, runs the script and requires a FAIL line. Those cases open
windows, so they run only with --gui.

Usage: python3 scripts/breaktest.py [--list] [--gui] [CASE ...]
"""

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = ROOT / "src-tauri"

CASES = [
    ("B1", "a service label cannot start with '-'",
     "src-tauri/src/names.rs", "    && !s.starts_with('-')\n", "",
     "names::tests::labels_follow_the_core_rules"),
    ("B2", "a name to open must end in a zone_id",
     "src-tauri/src/names.rs", "|| !zone(z) ", "",
     "names::tests::names_to_open_end_in_a_zone_id"),
    ("B3", "a name has at most 5 labels before the zone_id",
     "src-tauri/src/names.rs", "labels.len() > 5", "labels.len() > 6",
     "names::tests::names_to_open_end_in_a_zone_id"),
    ("B4", "ipvp id is asked about this Mac's net_key",
     "src-tauri/src/daemon.rs", "  let nk = if nk.is_file() {\n", "  let nk = if false {\n",
     "daemon::tests::the_identity_is_the_one_ipvp_init_printed"),
    ("B5", "the pairing link carries the whole net_key",
     "src-tauri/src/identity.rs", "BASE64URL_NOPAD.encode(&key)", "BASE64URL_NOPAD.encode(&key[1..])",
     "identity::tests::the_pairing_link_is_the_one_ipvp_init_prints"),
    ("B6", "a pairing link must carry 32 key bytes",
     "src-tauri/src/identity.rs", "Ok(k) if k.len() == NET_KEY_SIZE =>", "Ok(_) =>",
     "identity::tests::only_well_formed_pairing_links_pass"),
    ("B7", "key files of the wrong size are refused",
     "src-tauri/src/identity.rs", "  if raw.len() != size {\n", "  if raw.len() < size {\n",
     "identity::tests::malformed_key_files_are_refused"),
    ("B8", "a run after a crash stops what the last one left",
     "src-tauri/src/daemon.rs", "for pid in text.lines().filter_map", "for pid in text.lines().take(0).filter_map",
     "daemon::tests::a_run_after_a_crash_stops_the_ipvp_it_left_behind"),
    ("B9", "only a pid that runs our binary is stopped",
     "src-tauri/src/daemon.rs", "    if runs(pid, bin) {\n", "    if true {\n",
     "daemon::tests::a_pid_that_runs_another_program_is_left_alone"),
    ("B10", "a launch at login keeps the window hidden",
     "src-tauri/src/lib.rs", '      if !std::env::args().any(|arg| arg == "--autostart")\n', "      if true\n",
     "sh:scripts/login-item.sh"),
    ("B11", "the LaunchAgent starts the app with --autostart",
     "src-tauri/src/lib.rs", '.args(["--autostart"])', '.args(["--login"])',
     "sh:scripts/login-item.sh"),
    ("B12", "unticking the box removes the LaunchAgent",
     "src-tauri/src/lib.rs", "if on { al.enable() } else { al.disable() }", "al.enable()",
     "sh:scripts/login-item.sh"),
    ("B13", "names from the network reach the page only if the Open form takes them",
     "src-tauri/src/daemon.rs",
     "    .retain(|x| crate::names::service_name(&x.name).is_ok_and(|n| n == x.name));\n", "    .retain(|_| true);\n",
     "daemon::tests::only_names_the_open_form_accepts_reach_the_page"),
    ("B14", "a name the Open form would rewrite is left out",
     "src-tauri/src/daemon.rs", ".is_ok_and(|n| n == x.name));", ".is_ok());",
     "daemon::tests::only_names_the_open_form_accepts_reach_the_page"),
    ("B15", "Open in the network list opens that service",
     "ui/app.js", '      const open = iconButton("open", "Open", () => openService(s.name));\n      open.dataset.name',
     '      const open = iconButton("open", "Open", () => openService(zone));\n      open.dataset.name',
     "sh:scripts/two-instances.sh"),
    ("B16", "Open tells a tunnel the device dropped from an open one",
     "src-tauri/src/daemon.rs", "    Ok(0) => Reach::NothingBehind,\n", "    Ok(0) => Reach::Open,\n",
     "daemon::tests::open_tells_a_live_service_from_one_with_nothing_behind"),
    ("B17", "a port with nothing on it is shared as idle",
     "src-tauri/src/daemon.rs", "          let idle = !answers(port);\n", "          let idle = false;\n",
     "daemon::tests::open_tells_a_live_service_from_one_with_nothing_behind"),
    ("B18", "an idle share is looked at again, and unmarked once it answers",
     "src-tauri/src/daemon.rs", "      s.idle = !answers(s.port);\n", "",
     "daemon::tests::open_tells_a_live_service_from_one_with_nothing_behind"),
    ("B19", "Open finding nothing behind one of this Mac's names marks it idle",
     "src-tauri/src/daemon.rs", "    s.idle = true;\n", "",
     "daemon::tests::open_tells_a_live_service_from_one_with_nothing_behind"),
    ("B20", "a name nobody publishes is said to be outside the network",
     "src-tauri/src/daemon.rs", 'if body.contains("resolve failed") {', "if false {",
     "daemon::tests::open_tells_a_live_service_from_one_with_nothing_behind"),
    ("B21", "the output of ipvp expose is read to the end, so a log line cannot kill it",
     "src-tauri/src/daemon.rs", "          let _ = tx.send(line);\n",
     "          if tx.send(line).is_err() {\n            break;\n          }\n",
     "daemon::tests::a_share_outlives_the_lines_ipvp_expose_prints_after_it_started"),
    ("B22", "Share puts the service on the list the next launch reads",
     "src-tauri/src/saved.rs", "    s.insert(service.into(), port);\n", "",
     "saved::tests::shares_come_back_until_they_are_stopped"),
    ("B23", "Stop takes the service off the list",
     "src-tauri/src/saved.rs", "    s.remove(service);\n", "",
     "saved::tests::shares_come_back_until_they_are_stopped"),
    ("B24", "a list written for another zone_id is not shared",
     "src-tauri/src/saved.rs", "  if f.zone_id != zone {\n", "  if false {\n",
     "saved::tests::a_list_written_for_another_zone_is_not_shared"),
    ("B25", "an entry the Share form would rewrite is not shared",
     "src-tauri/src/saved.rs", "(Ok(l), Ok(p)) if l == service =>", "(Ok(l), Ok(p)) =>",
     "saved::tests::an_entry_the_share_form_would_refuse_is_not_shared"),
    ("B26", "a share that cannot start again is taken off the list",
     "src-tauri/src/saved.rs", "        s.remove(d);\n", "",
     "saved::tests::a_launch_shares_again_what_was_shared_and_says_what_it_could_not"),
    ("B27", "without a private network nothing is shared again",
     "src-tauri/src/saved.rs", "  if !p.net_key().is_file() {\n", "  if false {\n",
     "saved::tests::without_a_private_network_nothing_is_shared_again"),
    ("B28", "a relaunch shares again what was shared when the app quit",
     "src-tauri/src/lib.rs", "  let (done, failed) = saved::restore(&app.procs, &app.paths, &zone);\n",
     "  let (done, failed): (Vec<ShareInfo>, Vec<String>) = Default::default();\n",
     "sh:scripts/relaunch.sh"),
    ("B29", "the menu bar shows the black-on-transparent icon, not the app icon",
     "src-tauri/src/lib.rs", 'tauri::include_image!("icons/tray.png")', 'tauri::include_image!("icons/32x32.png")',
     "tests::the_menu_bar_icon_is_black_on_transparent_at_44_px"),
    ("B30", "a program whose path only starts with ipvp's, such as the app, is not reaped",
     "src-tauri/src/daemon.rs", "cmd == bin || cmd.strip_prefix(&*bin).is_some_and(|rest| rest.starts_with(' '))",
     "cmd.starts_with(&*bin)",
     "daemon::tests::a_program_whose_path_only_starts_with_ipvp_is_left_alone"),
    ("B31", "a service window does not follow a link out of its service",
     "src-tauri/src/lib.rs", '(url.scheme() == "http" && url.host_str() == Some(&format!("{name}.ipvp")))',
     '(url.scheme() == "http" || url.scheme() == "tauri")',
     "tests::a_service_window_stays_within_its_service"),
    ("B32", "the bundle's plain-HTTP exception covers names under ipvp",
     "src-tauri/Info.plist", "<key>ipvp</key>", "<key>ipvp.invalid</key>",
     "tests::the_bundle_lets_service_windows_load_plain_http_under_ipvp_only"),
    ("B33", "a service window in the bundled app loads its page",
     "src-tauri/Info.plist", "<key>NSExceptionAllowsInsecureHTTPLoads</key>\n\t\t\t\t<true/>",
     "<key>NSExceptionAllowsInsecureHTTPLoads</key>\n\t\t\t\t<false/>",
     "sh:scripts/bundle-open.sh"),
    ("B34", "a share whose ipvp expose ends stays on the list, stopped",
     "src-tauri/src/daemon.rs", "Ok(Some(st)) => (ended(st), st.code().is_some_and(|c| c != 0)),",
     "Ok(Some(_)) => continue,",
     "daemon::tests::a_share_whose_expose_ends_stays_listed_as_stopped_with_why"),
    ("B35", "a stopped share says what ipvp expose printed when it failed",
     "src-tauri/src/daemon.rs", 'format!("{why}: {last}")', "why.clone()",
     "daemon::tests::a_share_whose_expose_ends_stays_listed_as_stopped_with_why"),
    ("B36", "only a failed exit shows the last stderr line, not a signal",
     "src-tauri/src/daemon.rs", "st.code().is_some_and(|c| c != 0)", "true",
     "daemon::tests::a_share_killed_by_a_signal_says_so_without_its_last_log_line"),
    ("B37", "a line on stdout is never shown as the reason",
     "src-tauri/src/daemon.rs", "child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), None)",
     "child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), Some(last.clone()))",
     "daemon::tests::a_share_whose_expose_ends_stays_listed_as_stopped_with_why"),
    ("B38", "the pid of an ipvp expose that ended is not left for the next launch to stop",
     "src-tauri/src/daemon.rs", ".filter(|s| s.ended.is_none()).map(|s| &s.child)", ".map(|s| &s.child)",
     "daemon::tests::a_share_whose_expose_ends_stays_listed_as_stopped_with_why"),
    ("B39", "Restart shares the service on the port it had",
     "src-tauri/src/daemon.rs", "self.share(p, service, old.port, zone)", "self.share(p, service, old.port + 1, zone)",
     "daemon::tests::restart_shares_a_stopped_service_again_on_its_port"),
    ("B40", "a restart that fails leaves the share on the list, stopped",
     "src-tauri/src/daemon.rs", "self.shares.insert(service.into(), Share { ended, ..old });",
     "drop(Share { ended, ..old });",
     "daemon::tests::restart_shares_a_stopped_service_again_on_its_port"),
    ("B41", "a share that still runs is not restarted",
     "src-tauri/src/daemon.rs", "    if old.ended.is_none() {\n", "    if false {\n",
     "daemon::tests::restart_shares_a_stopped_service_again_on_its_port"),
    ("B42", "the window's Restart button shares a stopped service again",
     "ui/app.js", 'iconButton("restart", "Restart",', 'iconButton("restart", "Restart later",',
     "sh:scripts/stopped-share.sh"),
    ("B43", "the device count leaves this Mac out",
     "src-tauri/src/daemon.rs", ".filter(|z| *z != zone)", ".filter(|_| true)",
     "daemon::tests::devices_are_counted_once_each_and_this_mac_is_not_one_of_them"),
    ("B44", "a device with several services is counted once",
     "src-tauri/src/daemon.rs", "let devices: std::collections::BTreeSet<&str> = self", "let devices: Vec<&str> = self",
     "daemon::tests::devices_are_counted_once_each_and_this_mac_is_not_one_of_them"),
    ("B45", "a device name has at most 32 characters",
     "src-tauri/src/devices.rs", "if s.chars().count() > MAX_NAME {", "if s.chars().count() > MAX_NAME + 1 {",
     "devices::tests::names_the_form_would_refuse_are_not_kept"),
    ("B46", "the limit counts characters, not bytes",
     "src-tauri/src/devices.rs", "if s.chars().count() > MAX_NAME {", "if s.len() > MAX_NAME {",
     "devices::tests::names_the_form_would_refuse_are_not_kept"),
    ("B47", "a device name cannot hold control characters",
     "src-tauri/src/devices.rs", "  if s.chars().any(char::is_control) {\n", "  if false {\n",
     "devices::tests::names_the_form_would_refuse_are_not_kept"),
    ("B48", "only a zone_id gets a name",
     "src-tauri/src/devices.rs", "  if !names::zone(zone) {\n", "  if false {\n",
     "devices::tests::names_the_form_would_refuse_are_not_kept"),
    ("B49", "a hand-edited entry that is not a zone_id is left out",
     "src-tauri/src/devices.rs", ".filter(|(z, n)| names::zone(z) && ", ".filter(|(_z, n)| ",
     "devices::tests::names_the_form_would_refuse_are_not_kept"),
    ("B50", "an empty name forgets the device's name",
     "src-tauri/src/devices.rs", "  if new.is_empty() {\n", "  if false {\n",
     "devices::tests::a_device_keeps_its_name_until_it_is_cleared"),
    ("B51", "the names file is written 0600",
     "src-tauri/src/saved.rs", "    .mode(0o600)\n", "    .mode(0o644)\n",
     "devices::tests::a_device_keeps_its_name_until_it_is_cleared"),
    ("B52", "the window's Rename button names another device",
     "ui/app.js", 'iconButton("rename", "Rename",', 'iconButton("rename", "Rename later",',
     "sh:scripts/device-names.sh"),
    ("B53", "the page's redraw leaves an open Rename form alone",
     "ui/app.js", "  if (renaming) return;\n", "",
     "sh:scripts/device-names.sh"),
    ("B54", "a launch reads the names kept before",
     "src-tauri/src/lib.rs", "Mutex::new(devices::load(&devices::path(&paths.dir())))", "Mutex::new(Default::default())",
     "sh:scripts/device-names.sh"),
    ("B55", "a name the Open form would change stays out of the menu",
     "src-tauri/src/tray.rs", "if names::service_name(&s.name).ok().as_deref() != Some(s.name.as_str()) {",
     "if names::service_name(&s.name).is_err() {",
     "tray::tests::names_the_open_form_would_change_or_refuse_stay_out_of_the_menu"),
    ("B56", "the menu lists this Mac first",
     "src-tauri/src/tray.rs", "  groups.sort_by_key(|(d, _)| Some(*d) != zone);\n", "",
     "tray::tests::the_menu_lists_services_by_device_this_mac_first_with_their_names"),
    ("B57", "the menu names a device as the window does",
     "src-tauri/src/tray.rs", "names.get(dev).cloned().unwrap_or_else(", "Option::<String>::None.unwrap_or_else(",
     "tray::tests::the_menu_lists_services_by_device_this_mac_first_with_their_names"),
    ("B58", "the menu lists at most 15 services",
     "src-tauri/src/tray.rs", "  let mut left = MAX_SERVICES;\n", "  let mut left = usize::MAX;\n",
     "tray::tests::a_long_list_is_cut_and_says_how_many_are_left_for_the_window"),
    ("B59", "the menu counts every service it leaves out",
     "src-tauri/src/tray.rs", "      hidden += list.len();\n", "      hidden += 1;\n",
     "tray::tests::a_long_list_is_cut_and_says_how_many_are_left_for_the_window"),
    ("B60", "the menu follows the services of the network",
     "src-tauri/src/lib.rs", "          refresh_tray(&h);\n", "",
     "sh:scripts/tray-menu.sh"),
    ("B61", "a service entry of the menu opens the service",
     "src-tauri/src/lib.rs", "id.strip_prefix(tray::OPEN_PREFIX)", "id.strip_prefix(\"open:\")",
     "sh:scripts/tray-menu.sh"),
    ("B62", "a port 127.0.0.1 cannot reach is not offered",
     "src-tauri/src/listening.rs", '(addr == "127.0.0.1" || addr == "*")', "true",
     "listening::tests::a_port_is_offered_once_when_127_0_0_1_reaches_it_below_the_ephemeral_range"),
    ("B63", "a port in the ephemeral range is not offered",
     "src-tauri/src/listening.rs", "port < EPHEMERAL", "port > 0",
     "listening::tests::a_port_is_offered_once_when_127_0_0_1_reaches_it_below_the_ephemeral_range"),
    ("B64", "a port is offered once",
     "src-tauri/src/listening.rs", " && seen.insert(port)", " && seen.insert(port) | true",
     "listening::tests::a_port_is_offered_once_when_127_0_0_1_reaches_it_below_the_ephemeral_range"),
    ("B65", "a program of macOS is not offered",
     "src-tauri/src/listening.rs", "!SYSTEM.iter().any(|s| p.starts_with(s))", "!p.is_empty()",
     "listening::tests::programs_of_macos_and_ipvp_are_not_offered"),
    ("B66", "ipvp is not offered",
     "src-tauri/src/listening.rs", 'program != "ipvp" && ', "",
     "listening::tests::programs_of_macos_and_ipvp_are_not_offered"),
    ("B67", "a suggested name has at most 63 characters",
     "src-tauri/src/listening.rs", "  s.truncate(63);\n", "",
     "listening::tests::a_suggested_name_is_one_the_share_form_takes"),
    ("B68", "the button of a listening port fills the form with its port",
     "ui/app.js", '      $("share-port").value = String(l.port);\n', "",
     "sh:scripts/listening-share.sh"),
    ("B69", "the window reads the ports this Mac listens on",
     "src-tauri/src/lib.rs", "  listening::now()\n", "  Ok(vec![])\n",
     "sh:scripts/listening-share.sh"),
    ("B70", "the button of a listening port alone shares nothing",
     "ui/app.js", '      $("share-submit").focus();\n', '      $("share-form").requestSubmit();\n',
     "sh:scripts/listening-share.sh"),
    ("B71", "two ports of one program are offered under two names",
     "src-tauri/src/listening.rs", "    if count[&l.name] > 1 {", "    if count[&l.name] > 9 {",
     "listening::tests::two_ports_of_one_program_are_offered_under_two_names"),
    ("B72", "the first line of the menu says when ipvp does not answer",
     "src-tauri/src/tray.rs", "  if !s.up {", "  if false {",
     "tray::tests::the_first_line_says_where_this_mac_stands"),
    ("B73", "the first line of the menu counts the other devices",
     "src-tauri/src/lib.rs", "    devices: net.as_ref().zip(zone).map(|(n, z)| n.other_devices(z)),", "    devices: None,",
     "sh:scripts/tray-menu.sh"),
    ("B74", "Share a local service… of the menu shows the window",
     "src-tauri/src/lib.rs", "    tray::SHARE | tray::PAIR => {\n      show_main(h);\n", "    tray::SHARE | tray::PAIR => {\n",
     "sh:scripts/tray-menu.sh"),
    ("B75", "Copy zone ID of the menu hands the zone_id to the clipboard",
     "src-tauri/src/lib.rs", "        && let Err(e) = copy(&zone)", "        && let Err(e) = copy(\"\")",
     "sh:scripts/tray-menu.sh"),
    ("B76", "Add a device… of the menu opens Settings",
     "ui/app.js", "  showSettings(pair);\n", "",
     "sh:scripts/tray-menu.sh"),
    ("B77", "Settings shows the version of the bundled ipvp",
     "src-tauri/src/lib.rs", "    app: env!(\"CARGO_PKG_VERSION\").into(),\n    ipvp,\n", "    app: env!(\"CARGO_PKG_VERSION\").into(),\n    ipvp: \"?\".into(),\n",
     "sh:scripts/tray-menu.sh"),
    ("B78", "the peers of Settings reach ipvp up",
     "src-tauri/src/daemon.rs", '  if !reach.peers.is_empty() {\n    args.extend(["--peers".into(), reach.peers.join(",")]);\n  }\n', "",
     "daemon::tests::the_daemon_gets_the_peers_of_settings_and_each_share_the_tailscale_switch"),
    ("B79", "the Tailscale switch reaches ipvp expose",
     "src-tauri/src/daemon.rs", '  if reach.tailnet {\n    args.push("--tailnet".into());\n  }\n', "",
     "daemon::tests::the_daemon_gets_the_peers_of_settings_and_each_share_the_tailscale_switch"),
    ("B80", "new settings start the running shares again",
     "src-tauri/src/daemon.rs", '        stop(&mut s.child);\n        s.ended = Some("stopped to apply the new settings".into());\n', "",
     "daemon::tests::new_settings_start_every_running_share_again_and_leave_a_stopped_one_stopped"),
    ("B81", "new settings leave a stopped share stopped",
     "src-tauri/src/daemon.rs", "      .filter(|(_, s)| s.ended.is_none())\n      .map(|(k, _)| k.clone())\n", "      .map(|(k, _)| k.clone())\n",
     "daemon::tests::new_settings_start_every_running_share_again_and_leave_a_stopped_one_stopped"),
    ("B82", "new peers start ipvp up again",
     "src-tauri/src/lib.rs", "  let failed = procs.restart_running(&app.paths, &app.log, &zone, new_peers)?;", "  let failed = procs.restart_running(&app.paths, &app.log, &zone, false)?;",
     "sh:scripts/reach.sh"),
    ("B83", "the next launch starts with the saved settings",
     "src-tauri/src/lib.rs", "    procs.reach = reach::load(&reach::path(&app.paths.dir()));\n", "",
     "sh:scripts/reach.sh"),
    ("B84", "Settings shows the saved settings when it opens",
     "ui/app.js", "    loadReach();\n", "",
     "sh:scripts/reach.sh"),
    ("B85", "a peer is the address of a device",
     "src-tauri/src/reach.rs", "  if addr.port() == 0 || addr.ip().is_unspecified() || addr.ip().is_multicast() {", "  if addr.port() == 0 {",
     "reach::tests::a_peer_is_an_address_and_gets_the_control_port_when_it_has_none"),
    ("B86", "each peer is kept once",
     "src-tauri/src/reach.rs", "    if !out.contains(&p) {", "    if true {",
     "reach::tests::the_peers_field_splits_on_commas_spaces_and_lines_and_keeps_each_once"),
    ("B87", "new peers are refused while ipvp up was started outside the app",
     "src-tauri/src/reach.rs", "  if new_peers && attached {", "  if false {",
     "reach::tests::new_peers_start_the_daemon_again_and_are_refused_when_the_app_did_not_start_it"),
    ("B88", "a line printed into a closed stdout does not end the app",
     "src-tauri/src/lib.rs", "    let _ = writeln!(std::io::stdout(), $($arg)*);\n", "    std::println!($($arg)*);\n",
     "sh:scripts/closed-stdout.sh"),
    ("B89", "the app starts ipvp up again once it stops answering",
     "src-tauri/src/lib.rs", "  keep_daemon(app);\n", "",
     "sh:scripts/daemon-restart.sh"),
    ("B90", "a start of ipvp up that failed waits before the next one",
     "src-tauri/src/daemon.rs", "    if self.retry_at.is_some_and(|t| now < t) {\n", "    if false && self.retry_at.is_some_and(|t| now < t) {\n",
     "daemon::tests::a_start_that_fails_is_tried_again_only_after_a_pause"),
    ("B91", "a share keeps running, not interrupted, when ipvp up comes back",
     "src-tauri/src/lib.rs", '      daemon::Kept::Started => timing(app, "daemon started again"),\n',
     ('      daemon::Kept::Started => {\n        timing(app, "daemon started again");\n'
      '        if let Ok(z) = zone(app) {\n          let _ = procs.restart_running(&app.paths, &app.log, &z, false);\n        }\n      }\n'),
     "sh:scripts/daemon-restart.sh"),
    ("B92", "nothing starts ipvp up again once the app quits",
     "src-tauri/src/daemon.rs", "    if self.quitting {\n      return Kept::Running;\n    }\n", "    if false {\n      return Kept::Running;\n    }\n",
     "daemon::tests::nothing_starts_ipvp_up_again_once_the_app_quits"),
    ("B93", "a daemon of its own replaces an outside one that stopped",
     "src-tauri/src/daemon.rs", "    self.attached = false;\n    match self.start_daemon(p, log) {", "    match self.start_daemon(p, log) {",
     "daemon::tests::an_outside_daemon_that_stops_is_replaced_by_one_of_ours"),
    ("B94", "the app's own ipvp up, while it runs, is left alone",
     "src-tauri/src/daemon.rs", "      if let Ok(None) = c.try_wait() {\n        return Kept::Running;\n      }\n", "      if false {\n        return Kept::Running;\n      }\n",
     "daemon::tests::a_daemon_that_crashed_is_started_again"),
    ("B95", "the window says why ipvp up did not start again",
     "ui/app.js", "    let peers = s.daemon_error\n", "    let peers = false\n",
     "sh:scripts/daemon-restart.sh"),
    ("B96", "a failed start names the reason ipvp gave",
     "src-tauri/src/daemon.rs", "let why = last_line_since(log, from).unwrap_or_else", "let why = None::<String>.unwrap_or_else",
     "daemon::tests::a_start_that_fails_is_tried_again_only_after_a_pause"),
    ("B97", "Homebrew's folders are looked at after the PATH a GUI app has",
     "src-tauri/src/cli.rs", "    .chain(extra.iter().copied())\n", "",
     "cli::tests::the_first_ipvp_on_the_path_is_found_then_homebrews"),
    ("B98", "the app's own ipvp on the PATH is not the terminal's",
     "src-tauri/src/cli.rs", "executable(p) && (bundled.is_none() || p.canonicalize().ok() != bundled)", "executable(p)",
     "cli::tests::the_bundled_binary_and_files_that_do_not_run_are_skipped"),
    ("B99", "a file that does not run is not the terminal's ipvp",
     "src-tauri/src/cli.rs", "m.is_file() && m.permissions().mode() & 0o111 != 0", "m.is_file()",
     "cli::tests::the_bundled_binary_and_files_that_do_not_run_are_skipped"),
    ("B100", "versions are compared by their numbers, not their text",
     "src-tauri/src/cli.rs", "(Some(c), Some(a)) => match c.cmp(&a) {", "(Some(_), Some(a)) => match line.as_str().cmp(app_line) {",
     "cli::tests::versions_are_compared_by_their_numbers"),
    ("B101", "an older Homebrew ipvp is told the brew command",
     "src-tauri/src/cli.rs", '.contains("/Cellar/"))', '.contains("/Cellar/x/"))',
     "cli::tests::an_older_homebrew_ipvp_is_told_how_to_upgrade"),
    ("B102", "an ipvp that does not answer is given up on after 5 s",
     "src-tauri/src/cli.rs", "Ok(None) if Instant::now() < deadline =>", "Ok(None) =>",
     "cli::tests::an_ipvp_that_does_not_answer_is_said_so_within_5_s"),
    ("B103", "Settings shows the terminal's ipvp",
     "ui/app.js", "    c.hidden = !v.cli;\n", "    c.hidden = true;\n",
     "sh:scripts/cli-version.sh"),
    ("B104", "a terminal ipvp of another version is shown as a warning",
     "ui/app.js", 'c.className = v.cli.same ? "muted versions" : "warn versions";', 'c.className = "muted versions";',
     "sh:scripts/cli-version.sh"),
    # the Share and Join forms, the Listening buttons, a join and a launch (scripts/forms.sh, two-instances.sh)
    ("B105", "Share is pressed only when the form can succeed",
     "ui/app.js", '$("share-submit").disabled = !name || !port || port > 65535 || Boolean(hint);',
     '$("share-submit").disabled = false;',
     "sh:scripts/forms.sh"),
    ("B106", "a name already shared is said under the form",
     "ui/app.js", "if (name && sharedNames.has(name)) hint", "if (false) hint",
     "sh:scripts/forms.sh"),
    ("B107", "the form is emptied after a share",
     "ui/app.js", '    $("share-name").value = "";\n    $("share-port").value = "";\n', "",
     "sh:scripts/forms.sh"),
    ("B108", "a shared port has no Listening button",
     "ui/app.js", "listeners.filter((l) => !shared.has(l.port))", "listeners.filter(() => true)",
     "sh:scripts/forms.sh"),
    ("B109", "Join is pressed only with a well-formed pairing link",
     "ui/app.js", '$("join-submit").disabled = !$("join-uri").checkValidity();', '$("join-submit").disabled = false;',
     "sh:scripts/forms.sh"),
    ("B110", "the window names a service it could not share again",
     "ui/app.js", '      notice(s.boot.not_restored.join(" · "), true);\n', "",
     "sh:scripts/forms.sh"),
    ("B111", "a join empties the saved shares",
     "src-tauri/src/lib.rs", "  saved::clear(&saved::path(&app.paths.dir()))?;\n", "",
     "sh:scripts/two-instances.sh"),
    ("B112", "the gear is hidden while Settings are shown",
     "ui/app.js", '  $("settings-open").hidden = on;\n', "",
     "sh:scripts/settings-nav.sh"),
    ("B113", "Back has the focus when Settings open",
     "ui/app.js", '  showSettings(true);\n  $("settings-back").focus();\n', "  showSettings(true);\n",
     "sh:scripts/settings-nav.sh"),
    ("B114", "the gear has the focus again when Settings close",
     "ui/app.js", '  showSettings(false);\n  $("settings-open").focus();\n', "  showSettings(false);\n",
     "sh:scripts/settings-nav.sh"),
    ("B115", "Escape closes Settings",
     "ui/app.js", 'if (ev.key !== "Escape" || ev.defaultPrevented) return;', "return;",
     "sh:scripts/settings-nav.sh"),
    ("B116", "Escape cancels the join question before it closes Settings",
     "ui/app.js", '  if (!$("join-confirm").hidden) {\n', "  if (false) {\n",
     "sh:scripts/settings-nav.sh"),
    ("B117", "a service the app shares is not listed again in the network list",
     "ui/app.js", "!(s.root_zone === zone && mine.has(s.name))", "true",
     "sh:scripts/own-services.sh"),
    ("B118", "only the app's own shares leave the network list, not every service of this Mac",
     "ui/app.js", "!(s.root_zone === zone && mine.has(s.name))", "s.root_zone !== zone",
     "sh:scripts/own-services.sh"),
    ("B119", "the network list says that no other device shares a service",
     "ui/app.js", '  else if (net.services.length) empty.textContent = "No other device shares a service yet.', '  else if (false) empty.textContent = "No other device shares a service yet.',
     "sh:scripts/own-services.sh"),
    ("B120", "the network list offers Add a device while no other device shares",
     "ui/app.js", '  $("net-add-row").hidden = net.services.some((s) => s.root_zone !== zone);', '  $("net-add-row").hidden = true;',
     "sh:scripts/own-services.sh"),
    ("B121", "the offer is gone once another device shares",
     "ui/app.js", '  $("net-add-row").hidden = net.services.some((s) => s.root_zone !== zone);', '  $("net-add-row").hidden = false;',
     "sh:scripts/two-instances.sh"),
    ("B122", "Add a device opens Settings on Show pairing code",
     "ui/app.js", '$("net-add").addEventListener("click", () => showPlace(true));', '$("net-add").addEventListener("click", () => showSettings(true));',
     "sh:scripts/own-services.sh"),
    ("B123", "the Tailscale setting is a switch",
     "ui/index.html", '<input id="reach-tailnet" type="checkbox" switch>', '<input id="reach-tailnet" type="checkbox">',
     "sh:scripts/switches.sh"),
    ("B124", "the login setting is a switch",
     "ui/index.html", '<input id="login-item" type="checkbox" switch>', '<input id="login-item" type="checkbox">',
     "sh:scripts/switches.sh"),
    ("B125", "a pasted list of peers gives one row each",
     "ui/app.js", "f.value.split(/[\\s,]+/)", "f.value.split(/\\n/)",
     "sh:scripts/peers-list.sh"),
    ("B126", "Enter in the peer field adds and does not save",
     "ui/app.js", '  if (ev.key !== "Enter") return;\n  ev.preventDefault();\n', '  if (ev.key !== "Enter") return;\n',
     "sh:scripts/peers-list.sh"),
    ("B127", "Remove takes a peer out of the list",
     "ui/app.js", "      reachPeers = reachPeers.filter((x) => x !== p);\n", "",
     "sh:scripts/peers-list.sh"),
    ("B128", "an address left in the field is saved with the list",
     "ui/app.js", "    // An address still in the field is saved with the list, as if Add was pressed.\n    addPeers();\n", "",
     "sh:scripts/reach.sh"),
    ("B129", "Settings show the saved peers",
     "ui/app.js", "    reachPeers = r.peers;\n    $(\"reach-peers\").value = \"\";\n", "    reachPeers = [];\n    $(\"reach-peers\").value = \"\";\n",
     "sh:scripts/peers-list.sh"),
    ("B135", "Settings take nothing while they read the saved values",
     "ui/app.js", "  for (const p of parts) p.disabled = true;\n", "",
     "sh:scripts/peers-list.sh"),
    ("B130", "the Open field is hidden until it is wanted",
     "ui/index.html", '<form id="open-form" class="row" hidden>', '<form id="open-form" class="row">',
     "sh:scripts/open-field.sh"),
    ("B131", "the Open field has the focus when it shows",
     "ui/app.js", '  if (on) $("open-name").focus();\n', "",
     "sh:scripts/open-field.sh"),
    ("B132", "Escape hides the Open field and gives the focus back to the link",
     "ui/app.js", '  $("open-name").value = "";\n  showOpenField(false);\n  $("open-toggle").focus();\n', '  $("open-name").value = "";\n',
     "sh:scripts/open-field.sh"),
    ("B133", "a name that does not open stays in the field",
     "ui/app.js", '    if (!$("notice").classList.contains("bad")) {\n', "    if (true) {\n",
     "sh:scripts/open-field.sh"),
    ("B134", "the Open field goes away once its name opens",
     "ui/app.js", '      $("open-name").value = "";\n      showOpenField(false);\n', '      $("open-name").value = "";\n',
     "sh:scripts/open-field.sh"),
]


def cargo_test(name: str) -> subprocess.CompletedProcess:
    if name.startswith("sh:"):
        build = subprocess.run(["cargo", "build", "-j", "6"], cwd=CRATE, capture_output=True, text=True, check=False)
        if build.returncode != 0:
            return build
        r = subprocess.run([str(ROOT / name[3:])], cwd=ROOT, capture_output=True, text=True, check=False)
        # A script reports one "ok"/"FAIL" line per check; cargo's words keep main() uniform.
        verdict = "FAILED" if r.returncode != 0 and "FAIL " in r.stdout else ("1 passed" if r.returncode == 0 else "")
        return subprocess.CompletedProcess(r.args, r.returncode, r.stdout + "\n" + verdict, r.stderr)
    return subprocess.run(
        ["cargo", "test", "-j", "6", "--lib", "--", "--exact", name],
        cwd=CRATE, capture_output=True, text=True, check=False,
    )


def failed_line(out: str) -> str:
    for line in out.splitlines():
        if "panicked at" in line or "assertion" in line or line.startswith("FAIL "):
            return line.strip()
    return "(no assertion line)"


def main(argv: list[str]) -> int:
    if "--list" in argv:
        for c in CASES:
            print(f"{c[0]:4} {c[1]}")
        return 0
    wanted = [a for a in argv if not a.startswith("-")]
    # A run that checks nothing must not read as a pass: an unknown id, or a GUI
    # case asked for without --gui, is an error.
    unknown = sorted(set(wanted) - {c[0] for c in CASES})
    if unknown:
        print(f"breaktest: unknown case ids: {' '.join(unknown)}")
        return 2
    gui_only = [c[0] for c in CASES if c[0] in wanted and c[5].startswith("sh:")]
    if gui_only and "--gui" not in argv:
        print(f"breaktest: {' '.join(gui_only)} drive the app and need --gui")
        return 2
    cases = [c for c in CASES if (not wanted or c[0] in wanted) and ("--gui" in argv or not c[5].startswith("sh:"))]
    if not cases:
        print("breaktest: no case selected")
        return 2
    dirty = subprocess.run(["git", "status", "--porcelain"], cwd=ROOT, capture_output=True, text=True, check=True)
    if dirty.stdout.strip():
        print("breaktest: the work tree is not clean: commit or stash first")
        return 2
    for test in sorted({c[5] for c in cases}):
        r = cargo_test(test)
        if r.returncode != 0 or "1 passed" not in r.stdout:
            print(f"breaktest: {test} does not pass on the intact tree")
            return 2
    failures = 0
    for cid, what, rel, old, new, test in cases:
        path = ROOT / rel
        text = path.read_text()
        if text.count(old) != 1:
            print(f"{cid:4} {what}: PATCH NOT APPLICABLE")
            failures += 1
            continue
        path.write_text(text.replace(old, new))
        try:
            r = cargo_test(test)
            out = r.stdout + r.stderr
            if "could not compile" in out or "error[E" in out:
                print(f"{cid:4} {what}: MUTATION DOES NOT COMPILE")
                failures += 1
            elif r.returncode != 0 and "FAILED" in out:
                print(f"{cid:4} {what}: fails as required: {failed_line(out)}")
            elif r.returncode != 0:
                print(f"{cid:4} {what}: GUARD BROKE WITHOUT FAILING A CHECK (rc={r.returncode})")
                failures += 1
            else:
                print(f"{cid:4} {what}: STILL PASSES")
                failures += 1
        finally:
            subprocess.run(["git", "checkout", "--", rel], cwd=ROOT, check=True)
    if any(c[5].startswith("sh:") for c in cases):
        # target/debug holds the last mutated build: put the intact one back.
        subprocess.run(["cargo", "build", "-j", "6"], cwd=CRATE, capture_output=True, check=True)
    print(f"{len(cases) - failures}/{len(cases)} break-tests failed as required; work tree restored")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
