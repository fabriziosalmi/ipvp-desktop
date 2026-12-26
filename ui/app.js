"use strict";

const invoke = window.__TAURI__.core.invoke;
const $ = (id) => document.getElementById(id);

let zone = null;
let pairingLink = null;

function notice(text, bad = false) {
  const n = $("notice");
  n.textContent = text;
  n.className = bad ? "bad" : "";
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

function renderShares(shares) {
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
    open.onclick = () => invoke("open_service", { name: s.name }).catch((e) => notice(String(e), true));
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
    li.append(name, open, copy, stop);
    ul.append(li);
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
    const peers = up ? `${s.status.peers} peer${s.status.peers === 1 ? "" : "s"}` : "daemon stopped";
    const owner = s.attached ? " · ipvp up started outside the app" : "";
    $("subline").textContent = `zone ${zone} · ${net} · ${peers}${owner}`;
  }
  renderShares(s.shares);
}

$("share-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  act(ev.target, async () => {
    const r = await invoke("share", { service: $("share-name").value, port: Number($("share-port").value) });
    notice(
      r.idle
        ? `Shared as ${r.share.name}, but nothing answers on port ${r.share.port} yet.`
        : `Shared as ${r.share.name}. Devices in your network can open it.`,
      r.idle,
    );
    await refresh();
  });
});

$("open-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  act(ev.target, () => invoke("open_service", { name: $("open-name").value }));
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
refresh();
setInterval(refresh, 1000);
