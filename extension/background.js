// Service worker of the BDownloader extension.
//
// - Captcha hand-off: when BDownloader waits for a hoster page it opened in
//   the browser, and the user (after passing the site's check themselves)
//   starts the download, the download is offered to BDownloader. If the app
//   takes it, the browser download is cancelled and BDownloader downloads the
//   file with its own engine; otherwise the browser keeps it. The extension
//   never reads, answers or touches a captcha.
// - Context menu: send a link or the selected text to the link grabber.
// - Badge: how many files wait for the browser, "?" when not paired.

import { call, settings, status, cookieAccess } from "./bridge.js";

const MENU_LINK = "send-link";
const MENU_SELECTION = "send-selection";
const msg = (key) => chrome.i18n.getMessage(key);

function setup() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({ id: MENU_LINK, title: msg("menuSendLink"), contexts: ["link"] });
    chrome.contextMenus.create({ id: MENU_SELECTION, title: msg("menuSendSelection"), contexts: ["selection"] });
  });
  chrome.alarms.create("status", { periodInMinutes: 1 });
  refreshBadge();
}

chrome.runtime.onInstalled.addListener(setup);
chrome.runtime.onStartup.addListener(setup);
chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === "status") refreshBadge();
});
chrome.runtime.onMessage.addListener((message) => {
  if (message === "refresh-badge") refreshBadge();
});

async function refreshBadge() {
  const s = await status();
  let text = "";
  let title = "BDownloader";
  if (s.state === "offline") {
    title = msg("statusOffline");
  } else if (s.state === "unpaired") {
    text = "?";
    title = msg("statusUnpaired");
  } else if (s.waiting.length) {
    text = String(s.waiting.length);
    title = msg("statusWaiting");
  }
  await chrome.action.setBadgeBackgroundColor({ color: text === "?" ? "#6b7280" : "#d97706" });
  await chrome.action.setBadgeText({ text });
  await chrome.action.setTitle({ title });
}

async function flash(text, color) {
  await chrome.action.setBadgeBackgroundColor({ color });
  await chrome.action.setBadgeText({ text });
  setTimeout(refreshBadge, 3000);
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const links = info.menuItemId === MENU_LINK ? [info.linkUrl] : info.selectionText || "";
  try {
    const { added } = await call("/v1/links", { method: "POST", body: { links, source: tab?.url || "" } });
    await flash(added ? `+${added}` : "0", added ? "#16a34a" : "#6b7280");
  } catch {
    await flash("!", "#dc2626");
  }
});

chrome.downloads.onCreated.addListener((item) => {
  handOff(item).catch(() => {});
});

function baseName(path) {
  const name = (path || "").split(/[\\/]/).pop();
  return name || null;
}

async function cookieHeader(url) {
  const cookies = await chrome.cookies.getAll({ url });
  return cookies.map((c) => `${c.name}=${c.value}`).join("; ") || null;
}

/** Offers a download to BDownloader when it waits for the browser. */
async function handOff(item) {
  const url = item.finalUrl || item.url;
  if (!/^https?:/i.test(url) || item.byExtensionId) return;
  const { token, sendCookies } = await settings();
  if (!token) return;
  // Only talk to the app when it waits for a page: other downloads are
  // left alone and never reported.
  const s = await status();
  if (s.state !== "ok" || !s.waiting.length) return;
  const body = { url, referrer: item.referrer || null, file_name: baseName(item.filename) };
  if (sendCookies && (await cookieAccess())) body.cookies = await cookieHeader(url);
  const { accepted } = await call("/v1/handoff", { method: "POST", body });
  if (!accepted) return;
  await chrome.downloads.cancel(item.id).catch(() => {});
  await chrome.downloads.erase({ id: item.id }).catch(() => {});
  await flash("✓", "#16a34a");
}
