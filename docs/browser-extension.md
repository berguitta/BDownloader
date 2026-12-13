# Browser extension

The BDownloader extension for Chrome and Edge (Manifest V3) lives in
[`extension/`](../extension). It does three things:

1. **Captcha hand-off.** When free mode meets an interactive "I am not a
   robot" widget (Turnstile, reCAPTCHA, hCaptcha), BDownloader opens the
   hoster page in your browser and waits. You pass the check yourself and
   click the site's download button. The extension sees the download start
   and offers it to BDownloader; if BDownloader was waiting for it, the
   browser download is cancelled and BDownloader downloads the file with its
   own engine (segments, resume, speed limits). Otherwise the browser keeps
   the download.
2. **Send to BDownloader.** Right-click a link, or select text with links,
   and choose **Send link to BDownloader**: the links go to the link grabber.
3. **Badge.** The toolbar icon shows how many files wait for your browser,
   and `?` when the extension is not paired yet.

The extension **never reads, answers or touches a captcha**. It only reports
a download that you started after passing the check. This follows the rules
in [free-mode-and-captchas.md](free-mode-and-captchas.md).

## Install and pair

1. In BDownloader, turn on the **Browser extension** module (Settings →
   Modules). Clicking **Pair** below also turns it on.
2. Install the extension. Until it is published in the stores: open
   `chrome://extensions` (or `edge://extensions`), turn on **Developer mode**,
   click **Load unpacked** and pick the `extension` folder.
3. In BDownloader, **Settings → Captcha → Pair the browser extension → Pair**.
   An 8-character code is copied to the clipboard; it is valid for 2 minutes.
4. Click the extension icon and paste the code.

When BDownloader opens a hoster page, follow the page's own steps (a wait,
a "Continue" button, a check if one is shown) and click its download button.
Many free hosters open ad tabs on the first clicks: close them and click the
button again. The Windows notification says the same.

Keep **Settings → Captcha → When a site asks "I am not a robot"** on **Open
the page in my browser** (the default): that is the mode that waits for the
browser. While it waits, the queue shows "Waiting for your browser…" for up
to 10 minutes; cancel the download to stop waiting earlier.

Some hosters only accept the final download with your browser session. For
them, turn on **Send the site's cookies with the download** in the extension
popup. Chrome then asks for access to all sites, which is needed to read the
cookies of the download link. The cookies are only sent to BDownloader on
your computer, only for a download it waits for, kept in memory for that
download and never written to disk or logs.

## How it talks to the app

BDownloader runs a small HTTP endpoint (`crates/bd-core/src/bridge.rs`) on
`127.0.0.1:9667` while the module is on. The port can be changed in
**Settings → Captcha** (advanced) and in the extension popup (advanced).

| Call | Auth | Purpose |
|---|---|---|
| `GET /v1/hello` | none | App name, version, whether the given token is valid |
| `POST /v1/pair` `{code}` | pairing code | Returns a long random token |
| `GET /v1/status` | token | Hoster pages waiting for the browser |
| `POST /v1/handoff` `{url, referrer, cookies?, file_name?}` | token | Offers a browser download; answers `{accepted}` |
| `POST /v1/links` `{links, source}` | token | Sends links to the link grabber |

### Security

- The listener binds to `127.0.0.1` and drops any non-loopback peer.
- The `Host` header must be `127.0.0.1:<port>` or `localhost:<port>`, which
  blocks DNS rebinding.
- A request with an `Origin` header must come from a browser extension
  (`chrome-extension://…`); requests from web pages are refused and never get
  CORS headers.
- Every call except `hello` and `pair` needs the bearer token. The token is
  created when you pair (32 random bytes), stored in the Windows Credential
  Manager on the app side and in the extension's local storage. Pairing again
  replaces it; **Forget the paired browser** revokes it.
- Pairing codes expire after 2 minutes, are single use, and five wrong codes
  cancel the pairing.
- The extension only contacts the app about a download when the app says it
  waits for a hoster page; other downloads are never reported.
- A hand-off is matched to the waiting page by hoster (or site) of the
  download link or its referrer; anything else is refused and stays in the
  browser.

## Developing

The extension is plain JavaScript with no build step:

| File | Role |
|---|---|
| `manifest.json` | Permissions: `downloads`, `contextMenus`, `storage`, `alarms`, `cookies`, host access to `127.0.0.1`; access to all sites is optional |
| `background.js` | Service worker: download hand-off, context menu, badge |
| `bridge.js` | Calls to the app endpoint, pairing |
| `popup.html`, `popup.js`, `popup.css` | Status, pairing, options |
| `_locales/` | Texts (English and French) |

Reload it from `chrome://extensions` after a change. The Rust side is tested
with `cargo test -p bd-core bridge`.

## Ideas for later

- Scan the links of the current page from the popup (needs page access, so
  opt-in).
- Optionally send every browser download to BDownloader, with a size
  threshold and an exclusion list.
- Firefox support (`browser_specific_settings`, background scripts).
- Publishing in the Chrome Web Store and Edge Add-ons.
