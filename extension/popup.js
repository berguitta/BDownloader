// Popup: connection state, pairing with the app, options.

import { DEFAULT_PORT, settings, status, pair, forget, cookieAccess } from "./bridge.js";

const $ = (id) => document.getElementById(id);
const msg = (key, ...subs) => chrome.i18n.getMessage(key, subs);

for (const el of document.querySelectorAll("[data-i18n]")) {
  el.textContent = msg(el.dataset.i18n);
}

async function render() {
  const s = await status();
  const line = $("status");
  line.className = "status";
  $("pairing").hidden = s.state !== "unpaired";
  $("waiting").hidden = !(s.state === "ok" && s.waiting.length);
  if (s.state === "offline") {
    line.textContent = msg("statusOffline");
    line.classList.add("off");
  } else if (s.state === "unpaired") {
    line.textContent = msg("statusUnpaired");
    line.classList.add("warn");
  } else {
    line.textContent = msg("statusConnected", s.version || "");
    line.classList.add("ok");
    const list = $("waiting-list");
    list.replaceChildren(
      ...s.waiting.map((w) => {
        const li = document.createElement("li");
        li.textContent = w.hoster;
        li.title = w.page;
        return li;
      }),
    );
  }
  const { port, sendCookies } = await settings();
  $("port").value = port;
  $("cookies").checked = sendCookies && (await cookieAccess());
  chrome.runtime.sendMessage("refresh-badge").catch(() => {});
}

$("pair-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const error = $("pair-error");
  error.hidden = true;
  try {
    await pair($("code").value.trim());
    $("code").value = "";
  } catch (e) {
    const key = { "no-code": "pairNoCode", "wrong-code": "pairWrongCode", locked: "pairLocked" }[e.code];
    error.textContent = key ? msg(key) : msg("statusOffline");
    error.hidden = false;
  }
  render();
});

$("cookies").addEventListener("change", async (event) => {
  let on = event.target.checked;
  if (on) {
    // Asked only when the user turns the option on (needs a click).
    on = await chrome.permissions.request({ origins: ["<all_urls>"] });
  } else {
    await chrome.permissions.remove({ origins: ["<all_urls>"] }).catch(() => {});
  }
  await chrome.storage.local.set({ sendCookies: on });
  event.target.checked = on;
});

$("port").addEventListener("change", async (event) => {
  const port = Math.min(65535, Math.max(1024, Number(event.target.value) || DEFAULT_PORT));
  await chrome.storage.local.set({ port });
  render();
});

$("forget").addEventListener("click", async () => {
  await forget();
  render();
});

render();
