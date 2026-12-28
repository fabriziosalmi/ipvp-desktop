//! The menu of the menu bar icon: Open IPVP, the services of the network by
//! device, and Quit. `model` is the menu as data, so it is tested without a menu
//! bar; `menu` builds it.

use crate::daemon::Services;
use crate::names;
use std::collections::BTreeMap;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder};
use tauri::{AppHandle, Runtime};

/// The menu lists at most this many services; the window lists them all.
pub const MAX_SERVICES: usize = 15;

/// The id of a menu entry that opens a service starts with this.
pub const OPEN_PREFIX: &str = "svc:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
  /// A line that says something and does nothing.
  Note(String),
  /// A service: its id is OPEN_PREFIX + name.
  Service {
    name: String,
    label: String,
  },
  Separator,
}

/// The device a service belongs to, as the window names it.
pub fn device_label(dev: &str, zone: Option<&str>, names: &BTreeMap<String, String>) -> String {
  if Some(dev) == zone {
    return "This Mac".into();
  }
  names.get(dev).cloned().unwrap_or_else(|| format!("Device {dev}"))
}

/// The services part of the menu: a heading per device (this Mac first, then the
/// others in the daemon's order), its services under it. A name reaches the menu
/// only if the Open form takes it unchanged, as in the window.
pub fn model(net: Option<&Services>, zone: Option<&str>, names: &BTreeMap<String, String>) -> Vec<Item> {
  let Some(net) = net else {
    return vec![];
  };
  let mut groups: Vec<(&str, Vec<&str>)> = vec![];
  for s in &net.services {
    if names::service_name(&s.name).ok().as_deref() != Some(s.name.as_str()) {
      continue;
    }
    match groups.iter_mut().find(|(d, _)| *d == s.root_zone) {
      Some((_, list)) => list.push(&s.name),
      None => groups.push((&s.root_zone, vec![&s.name])),
    }
  }
  if groups.is_empty() {
    return vec![Item::Note("Nothing is shared in this network yet".into())];
  }
  groups.sort_by_key(|(d, _)| Some(*d) != zone);
  let mut items = vec![];
  let mut left = MAX_SERVICES;
  let mut hidden = 0;
  for (dev, list) in groups {
    if left == 0 {
      hidden += list.len();
      continue;
    }
    items.push(Item::Note(device_label(dev, zone, names)));
    for name in list {
      if left == 0 {
        hidden += 1;
        continue;
      }
      left -= 1;
      // The labels before the zone_id: the device is the heading above.
      let label = name.rsplit_once('.').map_or(name, |(l, _)| l).to_string();
      items.push(Item::Service {
        name: name.to_string(),
        label,
      });
    }
  }
  if hidden > 0 {
    items.push(Item::Separator);
    items.push(Item::Note(format!("{hidden} more in the window")));
  }
  items
}

/// Open IPVP, the services, Quit.
pub fn menu<R: Runtime>(h: &AppHandle<R>, items: &[Item]) -> tauri::Result<Menu<R>> {
  let mut b = MenuBuilder::new(h).item(&MenuItemBuilder::with_id("open", "Open IPVP").build(h)?);
  if !items.is_empty() {
    b = b.separator();
  }
  for it in items {
    b = match it {
      Item::Note(text) => b.item(&MenuItemBuilder::new(text).enabled(false).build(h)?),
      Item::Service { name, label } => {
        b.item(&MenuItemBuilder::with_id(format!("{OPEN_PREFIX}{name}"), format!("    {label}")).build(h)?)
      }
      Item::Separator => b.separator(),
    };
  }
  b.separator()
    .item(&MenuItemBuilder::with_id("quit", "Quit IPVP").build(h)?)
    .build()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::daemon::Service;

  const ME: &str = "aaaaaaaaaaaaaaaa";
  const B: &str = "bbbbbbbbbbbbbbbb";
  const C: &str = "cccccccccccccccc";

  fn net(list: &[(&str, &str)]) -> Services {
    Services {
      peers: 0,
      services: list
        .iter()
        .map(|(name, dev)| Service {
          name: name.to_string(),
          root_zone: dev.to_string(),
          proto: "http".into(),
          endpoints: vec![],
        })
        .collect(),
    }
  }

  fn svc(name: &str, label: &str) -> Item {
    Item::Service {
      name: name.into(),
      label: label.into(),
    }
  }

  #[test]
  fn the_menu_lists_services_by_device_this_mac_first_with_their_names() {
    let n = net(&[
      (&format!("nas.{B}"), B),
      (&format!("web.{ME}"), ME),
      (&format!("git.{C}"), C),
      (&format!("api.web.{B}"), B),
    ]);
    let names = BTreeMap::from([(B.to_string(), "mini2".to_string())]);
    assert_eq!(
      model(Some(&n), Some(ME), &names),
      vec![
        Item::Note("This Mac".into()),
        svc(&format!("web.{ME}"), "web"),
        Item::Note("mini2".into()),
        svc(&format!("nas.{B}"), "nas"),
        svc(&format!("api.web.{B}"), "api.web"),
        Item::Note(format!("Device {C}")),
        svc(&format!("git.{C}"), "git"),
      ]
    );
  }

  #[test]
  fn names_the_open_form_would_change_or_refuse_stay_out_of_the_menu() {
    let n = net(&[
      (&format!("WEB.{B}"), B),
      (&format!("-x.{B}"), B),
      ("web.short", B),
      (&format!("ok.{B}"), B),
    ]);
    assert_eq!(
      model(Some(&n), Some(ME), &BTreeMap::new()),
      vec![Item::Note(format!("Device {B}")), svc(&format!("ok.{B}"), "ok")]
    );
    let n = net(&[(&format!("WEB.{B}"), B)]);
    assert_eq!(
      model(Some(&n), Some(ME), &BTreeMap::new()),
      vec![Item::Note("Nothing is shared in this network yet".into())]
    );
    assert!(
      model(None, Some(ME), &BTreeMap::new()).is_empty(),
      "no list: no services part"
    );
  }

  #[test]
  fn a_long_list_is_cut_and_says_how_many_are_left_for_the_window() {
    let many: Vec<(String, &str)> = (0..20).map(|i| (format!("s{i:02}.{B}"), B)).collect();
    let mut list: Vec<(&str, &str)> = many.iter().map(|(n, d)| (n.as_str(), *d)).collect();
    let (git, nas) = (format!("git.{C}"), format!("nas.{C}"));
    list.push((&git, C));
    list.push((&nas, C));
    let items = model(Some(&net(&list)), Some(ME), &BTreeMap::new());
    let shown = items.iter().filter(|i| matches!(i, Item::Service { .. })).count();
    assert_eq!(shown, MAX_SERVICES);
    assert_eq!(items.last(), Some(&Item::Note("7 more in the window".into())));
    assert!(
      !items.contains(&Item::Note(format!("Device {C}"))),
      "a device none of whose services fit has no heading"
    );
  }
}
