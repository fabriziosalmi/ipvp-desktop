"use strict";

const invoke = window.__TAURI__.core.invoke;
const $ = (id) => document.getElementById(id);

let zone = null;
let pairingLink = null;
// The services this launch could not share again are told once.
let toldNotRestored = false;
// zone_id -> the name this Mac gives that device (kept by the app, never sent).
let deviceNames = {};
// The device being renamed: the list is not drawn again meanwhile, so the poll
// every second does not take away what is being typed.
let renaming = null;

function deviceLabel(dev) {
  return dev === zone ? "This Mac" : deviceNames[dev] || `Device ${dev}`;
}

// The heading of a device in the network list, with Rename for the other devices.
function deviceHead(dev) {
  const head = document.createElement("div");
  head.className = "device-head";
  head.dataset.zone = dev;
  const h = document.createElement("h3");
  h.textContent = deviceLabel(dev);
  h.title = `zone ${dev}`;
  head.append(h);
  if (dev !== zone) {
    head.append(iconButton("rename", "Rename", () => renameForm(head, dev)));
  }
  return head;
}

function renameForm(head, dev) {
  renaming = dev;
  const form = document.createElement("form");
  form.className = "row rename";
  const input = document.createElement("input");
  input.className = "grow";
  input.value = deviceNames[dev] || "";
  input.maxLength = 32;
  input.placeholder = `Name for ${dev}`;
  input.setAttribute("aria-label", `Name for device ${dev}`);
  input.spellcheck = false;
  const save = document.createElement("button");
  save.type = "submit";
  save.textContent = "Save";
  const done = () => {
    renaming = null;
    refresh();
  };
  const cancel = serviceButton("Cancel", done);
  cancel.type = "button";
  input.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape") done();
  });
  form.addEventListener("submit", (ev) => {
    ev.preventDefault();
    act(form, async () => {
      await invoke("name_device", { zone: dev, name: input.value });
      notice(input.value.trim() ? `Device ${dev} is now ${input.value.trim()} on this Mac.` : `Device ${dev} has no name now.`);
      done();
    });
  });
  form.append(input, save, cancel);
  head.replaceChildren(form);
  input.focus();
}

function notice(text, bad = false) {
  const n = $("notice");
  n.textContent = text;
  n.className = bad ? "bad" : "";
}

// An error of an Open pressed in the menu bar menu.
window.__TAURI__.event.listen("notice", (e) => notice(String(e.payload), true));

// The window shows either the network and the Share form, or Settings. The gear
// opens Settings and is hidden while they are shown; Back and Escape close them.
function showSettings(on) {
  $("main-view").hidden = on;
  $("settings-view").hidden = !on;
  $("settings-open").hidden = on;
  $("settings-open").setAttribute("aria-expanded", String(on));
  if (on) {
    loadVersions();
    loadReach();
  }
}

// Share a local service… and Add a device… of the menu bar menu open the window here.
function showPlace(pair) {
  showSettings(pair);
  const el = pair ? $("pair-show") : $("share-name");
  el.scrollIntoView({ block: "center" });
  el.focus();
}
window.__TAURI__.event.listen("focus", (e) => showPlace(e.payload === "pair"));

async function loadVersions() {
  try {
    const v = await invoke("versions");
    $("versions").textContent = `IPVP ${v.app} · ${v.ipvp}`;
    // The terminal's ipvp: a daemon started from it is one this app attaches to.
    const c = $("cli-version");
    c.hidden = !v.cli;
    if (v.cli) {
      c.textContent = `Terminal: ${v.cli.version || "ipvp"} at ${v.cli.path}, ${v.cli.note}`;
      c.className = v.cli.same ? "muted versions" : "warn versions";
    }
  } catch (e) {
    $("versions").textContent = String(e);
    $("cli-version").hidden = true;
  }
}

function busy(form, on) {
  for (const b of form.querySelectorAll("button")) b.disabled = on;
}

async function act(form, fn) {
  busy(form, true);
  try {
    await fn();
  } catch (e) {
    notice(String(e), true);
  } finally {
    busy(form, false);
  }
}

// Opens a service in its own window; the app first checks that something
// answers behind the name, and says why here when nothing does.
async function openService(name) {
  notice(`Opening ${name}…`);
  try {
    await invoke("open_service", { name });
    notice("");
  } catch (e) {
    notice(String(e), true);
  }
}

// The ports programs of this Mac listen on, offered next to the Share form;
// a port already shared is left out.
let listeners = [];
let sharedPorts = "";
let sharedNames = new Set();
// The buttons are drawn again only when the shares change.
let sharedKey = "";
const MAX_LISTENERS = 8;

// A press fills the Share form and leaves the choice to Share: a port can be
// a helper of another app, so nothing is shared by a press alone.
function renderListening() {
  const box = $("listening");
  const shared = new Set(sharedPorts.split(",").map(Number));
  const free = listeners.filter((l) => !shared.has(l.port)).slice(0, MAX_LISTENERS);
  box.hidden = free.length === 0;
  const buttons = free.map((l) => {
    // A name already shared would be refused: the port tells them apart.
    const name = sharedNames.has(l.name) ? `${l.name.slice(0, 57)}-${l.port}` : l.name;
    const b = serviceButton("", () => {
      $("share-name").value = name;
      $("share-port").value = String(l.port);
      checkShareForm();
      $("share-submit").focus();
    });
    const program = document.createElement("span");
    program.className = "program";
    program.textContent = l.program;
    const port = document.createElement("span");
    port.className = "mono";
    port.textContent = `:${l.port}`;
    b.append(program, port);
    b.type = "button";
    b.dataset.port = String(l.port);
    b.title = `${l.program} listens on port ${l.port}: fill the form to share it as ${name}`;
    return b;
  });
  $("listening-ports").replaceChildren(...buttons);
}

// lsof and ps take about 50 ms: read when the page loads, when the Share form
// gets the focus and after a share, not at every poll.
async function loadListening() {
  try {
    listeners = await invoke("listening");
  } catch {
    listeners = [];
  }
  renderListening();
}

function renderShares(shares) {
  const key = shares.map((s) => `${s.port} ${s.service}`).join(",");
  if (key !== sharedKey) {
    sharedKey = key;
    sharedPorts = shares.map((s) => s.port).join(",");
    sharedNames = new Set(shares.map((s) => s.service));
    renderListening();
    checkShareForm();
  }
  const ul = $("shares");
  ul.replaceChildren();
  for (const s of shares) {
    const li = document.createElement("li");
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = s.name;
    name.title = `${s.name} → 127.0.0.1:${s.port}`;
    const open = iconButton("open", "Open", () => openService(s.name));
    const copy = iconButton("copy", "Copy name", async () => {
      await navigator.clipboard.writeText(s.name);
      flashCopied(copy);
      notice(`Copied ${s.name}: open it from another device in the same network.`);
    });
    const stop = iconButton("stop", "Stop sharing", () =>
      invoke("unshare", { service: s.service }).then(refresh).catch((e) => notice(String(e), true)),
    );
    stop.classList.add("danger");
    li.append(name);
    if (s.stopped) {
      // ipvp expose ended on its own: the name is no longer published.
      const warn = document.createElement("span");
      warn.className = "warn bad";
      warn.textContent = `stopped: ${s.stopped}`;
      const restart = iconButton("restart", "Restart", () =>
        invoke("restart_share", { service: s.service })
          .then((r) => notice(`${r.name} is shared again.`))
          .catch((e) => notice(String(e), true))
          .finally(refresh),
      );
      li.append(warn, restart, stop);
      ul.append(li);
      continue;
    }
    if (s.idle) {
      const warn = document.createElement("span");
      warn.className = "warn";
      warn.textContent = `Nothing listening on port ${s.port}`;
      li.append(warn);
    }
    li.append(open, copy, stop);
    ul.append(li);
  }
}

const SVG = "http://www.w3.org/2000/svg";

// The same phrase as the first line of the menu bar menu (tray.rs).
function devicesLine(n) {
  if (n === 0) return "No other device shares services";
  return n === 1 ? "1 other device shares services" : `${n} other devices share services`;
}

// A copy button shows a check mark for 1.5 s, in place, so nothing moves.
function flashCopied(b) {
  const use = b.querySelector("use");
  const was = use ? use.getAttribute("href") : null;
  const title = b.title;
  b.classList.add("copied");
  b.title = "Copied";
  if (use) use.setAttribute("href", "#i-check");
  clearTimeout(b.copiedTimer);
  b.copiedTimer = setTimeout(() => {
    b.classList.remove("copied");
    b.title = title;
    if (use && was) use.setAttribute("href", was);
  }, 1500);
}

// An id of the header with a button that copies it.
function idCopy(value, label) {
  const box = document.createElement("span");
  box.className = "id-copy";
  const id = document.createElement("span");
  id.className = "mono";
  id.textContent = value;
  const b = document.createElement("button");
  b.type = "button";
  b.className = "icon-btn";
  b.title = `Copy ${label}`;
  b.setAttribute("aria-label", `Copy ${label}`);
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", "#i-copy");
  svg.append(use);
  b.append(svg);
  b.onclick = async () => {
    await navigator.clipboard.writeText(value);
    flashCopied(b);
    notice(`Copied ${label} ${value}.`);
  };
  box.append(id, b);
  return box;
}

// The header line is drawn again only when it changes: the poll every second
// would otherwise replace a copy button between the press and the release.
let sublineKey = null;

// A row action as an icon: its name is the tooltip and what VoiceOver reads.
function iconButton(icon, label, onclick) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "icon-action";
  b.title = label;
  b.setAttribute("aria-label", label);
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", `#i-${icon}`);
  svg.append(use);
  b.append(svg);
  b.onclick = onclick;
  return b;
}

function serviceButton(text, onclick) {
  const b = document.createElement("button");
  b.textContent = text;
  b.className = "quiet";
  b.onclick = onclick;
  return b;
}

// The services of the network, one group per device (the key that publishes them).
// What the app shares is listed once, under Share from this Mac; a service of this
// Mac that the app does not share (an ipvp expose run in a terminal) stays here.
function renderNetwork(net, up, shares) {
  if (renaming) return;
  const box = $("devices");
  box.replaceChildren();
  const empty = $("net-empty");
  $("net-add-row").hidden = true;
  if (!up) {
    empty.textContent = "";
    return;
  }
  if (net === null) {
    empty.textContent = "This ipvp has no service list: it needs ipvp 0.10.0 or later.";
    return;
  }
  const mine = new Set(shares.map((s) => s.name));
  const listed = net.services.filter((s) => !(s.root_zone === zone && mine.has(s.name)));
  if (listed.length) empty.textContent = "";
  else if (net.services.length) empty.textContent = "No other device shares a service yet. Add a device in Settings to see its services here.";
  else empty.textContent = "Nothing is shared in this network yet. Share a local port below, or add a device in Settings to see its services here.";
  // While no other device shares a service, the list offers to add one.
  $("net-add-row").hidden = net.services.some((s) => s.root_zone !== zone);
  const groups = new Map();
  for (const s of listed) {
    if (!groups.has(s.root_zone)) groups.set(s.root_zone, []);
    groups.get(s.root_zone).push(s);
  }
  // This Mac first, then the other devices in the order the daemon sorted them.
  const order = [...groups.keys()].sort((a, b) => (a === zone ? -1 : b === zone ? 1 : 0));
  for (const dev of order) {
    const h = deviceHead(dev);
    const ul = document.createElement("ul");
    ul.className = "list";
    for (const s of groups.get(dev)) {
      const li = document.createElement("li");
      const name = document.createElement("span");
      name.className = "name";
      name.textContent = s.name;
      name.title = `${s.name} · ${s.proto} · ${s.endpoints.join(" ")}`;
      const open = iconButton("open", "Open", () => openService(s.name));
      open.dataset.name = s.name;
      const copy = iconButton("copy", "Copy name", async () => {
        await navigator.clipboard.writeText(s.name);
        flashCopied(copy);
        notice(`Copied ${s.name}.`);
      });
      li.append(name, open, copy);
      ul.append(li);
    }
    box.append(h, ul);
  }
}

async function refresh() {
  let s;
  try {
    s = await invoke("snapshot");
  } catch (e) {
    notice(String(e), true);
    return;
  }
  const dot = $("dot");
  if (s.boot.error) {
    dot.className = "dot bad";
    $("headline").textContent = "IPVP did not start";
    $("subline").textContent = s.boot.error;
    sublineKey = null;
  } else if (!s.boot.done) {
    dot.className = "dot";
  } else {
    zone = s.boot.zone_id;
    const up = s.status !== null;
    dot.className = up ? "dot ok" : "dot bad";
    $("headline").textContent = up ? "This Mac is on IPVP" : "IPVP is not answering";
    const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
    // Down: the app starts ipvp up again within seconds, or says why it cannot.
    let peers = s.daemon_error
      ? `ipvp up did not start again: ${s.daemon_error}. Trying again every 5 s`
      : "ipvp up stopped: starting it again";
    let detail = "";
    if (up && s.devices !== null) {
      // Devices are counted from the services they publish; the peer count is
      // addresses (each ipvp expose of this Mac counts too), so it stays a detail.
      peers = devicesLine(s.devices);
      detail = `${plural(s.status.peers, "peer address", "peer addresses")} answered in the last 2 minutes. A device that shares nothing is not counted.`;
    } else if (up) {
      peers = plural(s.status.peers, "peer", "peers");
    }
    const owner = s.attached ? " · ipvp up started outside the app" : "";
    const key = [zone, s.net_id, peers, owner].join("|");
    if (key !== sublineKey) {
      sublineKey = key;
      const line = (...parts) => {
        const l = document.createElement("span");
        l.className = "line";
        l.append(...parts);
        return l;
      };
      const net = s.net_id ? line("Network ", idCopy(s.net_id, "private network id")) : line("No private network");
      $("subline").replaceChildren(line("Zone ", idCopy(zone, "zone id")), net, line(`${peers}${owner}`));
    }
    $("subline").title = detail;
    if (!toldNotRestored && s.boot.not_restored.length) {
      toldNotRestored = true;
      notice(s.boot.not_restored.join(" · "), true);
    }
  }
  deviceNames = s.device_names || {};
  renderShares(s.shares);
  renderNetwork(s.network, s.boot.done && !s.boot.error && s.status !== null, s.shares);
}

// Share is pressed only when the name is free and the port is a TCP port; a
// name already shared says so under the form instead of failing on the press.
function checkShareForm() {
  const name = $("share-name").value.trim();
  const portText = $("share-port").value.trim();
  const port = /^[0-9]{1,5}$/.test(portText) ? Number(portText) : 0;
  let hint = "";
  if (name && sharedNames.has(name)) hint = `${name} is shared already: choose another name.`;
  else if (portText && !(port >= 1 && port <= 65535)) hint = "A port is a number from 1 to 65535.";
  $("share-hint").textContent = hint;
  $("share-hint").hidden = !hint;
  $("share-submit").disabled = !name || !port || port > 65535 || Boolean(hint);
}
$("share-name").addEventListener("input", checkShareForm);
$("share-port").addEventListener("input", checkShareForm);

$("share-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  act(ev.target, async () => {
    const r = await invoke("share", { service: $("share-name").value.trim(), port: Number($("share-port").value) });
    $("share-name").value = "";
    $("share-port").value = "";
    notice(
      r.idle
        ? `Shared as ${r.name}, but nothing is listening on port ${r.port} of this Mac yet: start the service there.`
        : `Shared as ${r.name}. Devices in your network can open it.`,
      r.idle,
    );
    await refresh();
    loadListening();
  }).then(checkShareForm);
});

// Open by name is a link in the heading; it shows the field only when it is wanted.
function showOpenField(on) {
  $("open-form").hidden = !on;
  $("open-toggle").hidden = on;
  $("open-toggle").setAttribute("aria-expanded", String(on));
  if (on) $("open-name").focus();
}

$("open-toggle").addEventListener("click", () => showOpenField(true));
$("open-name").addEventListener("keydown", (ev) => {
  if (ev.key !== "Escape") return;
  ev.preventDefault();
  $("open-name").value = "";
  showOpenField(false);
  $("open-toggle").focus();
});

$("open-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  act(ev.target, async () => {
    await openService($("open-name").value);
    // Opened: the field goes away; an error stays, with the name, to be fixed.
    if (!$("notice").classList.contains("bad")) {
      $("open-name").value = "";
      showOpenField(false);
    }
  });
});

$("pair-show").addEventListener("click", async () => {
  try {
    const p = await invoke("pairing");
    pairingLink = p.uri;
    $("pair-qr").src = p.qr;
    $("pair-box").hidden = false;
    notice(`Scan or paste the link on the other device to join network ${p.net_id}.`);
  } catch (e) {
    notice(String(e), true);
  }
});

$("pair-copy").addEventListener("click", async () => {
  if (pairingLink) {
    await navigator.clipboard.writeText(pairingLink);
    const b = $("pair-copy");
    b.textContent = "Copied";
    clearTimeout(b.copiedTimer);
    b.copiedTimer = setTimeout(() => (b.textContent = "Copy pairing link"), 1500);
    notice("Pairing link copied. Paste it only on your own device.");
  }
});

$("pair-hide").addEventListener("click", () => {
  $("pair-box").hidden = true;
  $("pair-qr").removeAttribute("src");
  pairingLink = null;
});

$("join-uri").addEventListener("input", () => {
  $("join-submit").disabled = !$("join-uri").checkValidity();
});

$("join-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  $("join-confirm").hidden = false;
});

$("join-no").addEventListener("click", () => {
  $("join-confirm").hidden = true;
});

$("join-yes").addEventListener("click", () => {
  act($("join-confirm"), async () => {
    const netId = await invoke("join", { uri: $("join-uri").value });
    $("join-uri").value = "";
    $("join-submit").disabled = true;
    $("join-confirm").hidden = true;
    notice(`Joined network ${netId}.`);
    await refresh();
  });
});

// The peers of Settings, one row each; Save hands them to the app, which checks them.
let reachPeers = [];

function renderPeers() {
  const ul = $("peer-list");
  ul.replaceChildren();
  for (const p of reachPeers) {
    const li = document.createElement("li");
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = p;
    const rm = iconButton("remove", `Remove ${p}`, () => {
      reachPeers = reachPeers.filter((x) => x !== p);
      renderPeers();
    });
    li.append(name, rm);
    ul.append(li);
  }
  ul.hidden = reachPeers.length === 0;
}

// What is typed in the field joins the list; a pasted "a, b" adds both.
function addPeers() {
  const f = $("reach-peers");
  for (const p of f.value.split(/[\s,]+/).filter(Boolean)) {
    if (!reachPeers.includes(p)) reachPeers.push(p);
  }
  f.value = "";
  renderPeers();
}

// The Tailscale switch and the peers, as the app keeps them. Until they are read,
// the form takes nothing, so what is typed is not replaced by the saved values.
async function loadReach() {
  const parts = ["reach-tailnet", "reach-peers", "peer-add", "reach-save"].map($);
  for (const p of parts) p.disabled = true;
  try {
    const r = await invoke("reach_settings");
    $("reach-tailnet").checked = r.tailnet;
    reachPeers = r.peers;
    $("reach-peers").value = "";
    renderPeers();
  } catch (e) {
    notice(String(e), true);
  } finally {
    for (const p of parts) p.disabled = false;
  }
}

$("peer-add").addEventListener("click", addPeers);
// Enter in the field adds the peer; Save stays the button that applies.
$("reach-peers").addEventListener("keydown", (ev) => {
  if (ev.key !== "Enter") return;
  ev.preventDefault();
  addPeers();
});

$("reach-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const save = $("reach-save");
  save.disabled = true;
  try {
    // An address still in the field is saved with the list, as if Add was pressed.
    addPeers();
    const r = await invoke("set_reach", { tailnet: $("reach-tailnet").checked, peers: reachPeers.join(",") });
    $("reach-tailnet").checked = r.tailnet;
    reachPeers = r.peers;
    renderPeers();
    if (r.failed.length) notice(`Saved, but ${r.failed.join("; ")}.`, true);
    else notice("Saved: what this Mac shares follows the new settings.");
    await refresh();
  } catch (e) {
    notice(String(e), true);
  } finally {
    save.disabled = false;
  }
});

$("login-item").addEventListener("change", async (ev) => {
  const box = ev.target;
  box.disabled = true;
  try {
    box.checked = await invoke("set_login_item", { on: box.checked });
    notice(box.checked ? "IPVP will start at login, in the menu bar." : "IPVP will not start at login.");
  } catch (e) {
    box.checked = !box.checked;
    notice(String(e), true);
  } finally {
    box.disabled = false;
  }
});

invoke("login_item").then((on) => { $("login-item").checked = on; }).catch(() => {});
invoke("ui_ready");
loadListening();
$("share-form").addEventListener("focusin", loadListening);
$("listening-reload").addEventListener("click", loadListening);
$("settings-open").addEventListener("click", () => {
  showSettings(true);
  $("settings-back").focus();
});
function closeSettings() {
  showSettings(false);
  $("settings-open").focus();
}
$("settings-back").addEventListener("click", closeSettings);
// Escape closes Settings, unless it cancels something inside them first.
$("settings-view").addEventListener("keydown", (ev) => {
  if (ev.key !== "Escape" || ev.defaultPrevented) return;
  if (!$("join-confirm").hidden) {
    $("join-no").click();
    return;
  }
  closeSettings();
});
$("net-add").addEventListener("click", () => showPlace(true));
refresh();
setInterval(refresh, 1000);
