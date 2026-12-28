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
    head.append(serviceButton("Rename", () => renameForm(head, dev)));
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
const MAX_LISTENERS = 8;

function renderListening() {
  const box = $("listening");
  const shared = new Set(sharedPorts.split(",").map(Number));
  const free = listeners.filter((l) => !shared.has(l.port)).slice(0, MAX_LISTENERS);
  box.hidden = free.length === 0;
  const label = document.createElement("span");
  label.className = "muted";
  label.textContent = "Listening on this Mac:";
  const buttons = free.map((l) => {
    const b = serviceButton(`${l.port} ${l.program}`, () => {
      $("share-name").value = l.name;
      $("share-port").value = String(l.port);
      $("share-form").requestSubmit();
    });
    b.type = "button";
    b.dataset.port = String(l.port);
    b.title = `Share port ${l.port} as ${l.name}`;
    return b;
  });
  box.replaceChildren(label, ...buttons);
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
  const ports = shares.map((s) => s.port).join(",");
  if (ports !== sharedPorts) {
    sharedPorts = ports;
    renderListening();
  }
  const ul = $("shares");
  ul.replaceChildren();
  for (const s of shares) {
    const li = document.createElement("li");
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = s.name;
    name.title = `${s.name} → 127.0.0.1:${s.port}`;
    const open = document.createElement("button");
    open.textContent = "Open";
    open.className = "quiet";
    open.onclick = () => openService(s.name);
    const copy = document.createElement("button");
    copy.textContent = "Copy name";
    copy.className = "quiet";
    copy.onclick = async () => {
      await navigator.clipboard.writeText(s.name);
      notice(`Copied ${s.name}: open it from another device in the same network.`);
    };
    const stop = document.createElement("button");
    stop.textContent = "Stop";
    stop.className = "quiet";
    stop.onclick = () => invoke("unshare", { service: s.service }).then(refresh).catch((e) => notice(String(e), true));
    li.append(name);
    if (s.stopped) {
      // ipvp expose ended on its own: the name is no longer published.
      const warn = document.createElement("span");
      warn.className = "warn bad";
      warn.textContent = `stopped: ${s.stopped}`;
      const restart = serviceButton("Restart", () =>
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
      warn.textContent = `nothing answers on port ${s.port}`;
      li.append(warn);
    }
    li.append(open, copy, stop);
    ul.append(li);
  }
}

function serviceButton(text, onclick) {
  const b = document.createElement("button");
  b.textContent = text;
  b.className = "quiet";
  b.onclick = onclick;
  return b;
}

// The services of the network, one group per device (the key that publishes them).
function renderNetwork(net, up) {
  if (renaming) return;
  const box = $("devices");
  box.replaceChildren();
  const empty = $("net-empty");
  if (!up) {
    empty.textContent = "";
    return;
  }
  if (net === null) {
    empty.textContent = "This ipvp has no service list: it needs ipvp 0.10.0 or later.";
    return;
  }
  empty.textContent = net.services.length ? "" : "Nothing is shared in this network yet.";
  const groups = new Map();
  for (const s of net.services) {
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
      const open = serviceButton("Open", () => openService(s.name));
      open.dataset.name = s.name;
      const copy = serviceButton("Copy name", async () => {
        await navigator.clipboard.writeText(s.name);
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
    $("headline").textContent = "ipvp did not start";
    $("subline").textContent = s.boot.error;
  } else if (!s.boot.done) {
    dot.className = "dot";
  } else {
    zone = s.boot.zone_id;
    const up = s.status !== null;
    dot.className = up ? "dot ok" : "dot bad";
    $("headline").textContent = up ? "This Mac is on ipvp" : "ipvp is not answering";
    const net = s.net_id ? `private network ${s.net_id}` : "no private network";
    const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
    let peers = "daemon stopped";
    let detail = "";
    if (up && s.devices !== null) {
      // Devices are counted from the services they publish; the peer count is
      // addresses (each ipvp expose of this Mac counts too), so it stays a detail.
      peers = s.devices ? `${plural(s.devices, "other device", "other devices")} sharing services` : "no other device sharing services";
      detail = `${plural(s.status.peers, "peer address", "peer addresses")} answered in the last 2 minutes. A device that shares nothing is not counted.`;
    } else if (up) {
      peers = plural(s.status.peers, "peer", "peers");
    }
    const owner = s.attached ? " · ipvp up started outside the app" : "";
    $("subline").textContent = `zone ${zone} · ${net} · ${peers}${owner}`;
    $("subline").title = detail;
    if (!toldNotRestored && s.boot.not_restored.length) {
      toldNotRestored = true;
      notice(s.boot.not_restored.join(" · "), true);
    }
  }
  deviceNames = s.device_names || {};
  renderShares(s.shares);
  renderNetwork(s.network, s.boot.done && !s.boot.error && s.status !== null);
}

$("share-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  act(ev.target, async () => {
    const r = await invoke("share", { service: $("share-name").value, port: Number($("share-port").value) });
    notice(
      r.idle
        ? `Shared as ${r.name}, but nothing answers on port ${r.port} of this Mac yet: start the service there.`
        : `Shared as ${r.name}. Devices in your network can open it.`,
      r.idle,
    );
    await refresh();
    loadListening();
  });
});

$("open-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  act(ev.target, () => openService($("open-name").value));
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
    notice("Pairing link copied. Paste it only on your own device.");
  }
});

$("pair-hide").addEventListener("click", () => {
  $("pair-box").hidden = true;
  $("pair-qr").removeAttribute("src");
  pairingLink = null;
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
    $("join-confirm").hidden = true;
    notice(`Joined network ${netId}.`);
    await refresh();
  });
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
refresh();
setInterval(refresh, 1000);
