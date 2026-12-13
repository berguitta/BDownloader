<div align="center">

<img src="assets/logo-256.png" alt="BDownloader logo" width="112">

# BDownloader

**A fast, native download manager for Windows, written in Rust.**
One small executable. No Java, no Python, no web server, no browser extension.

[![CI](https://github.com/berguitta/BDownloader/actions/workflows/ci.yml/badge.svg)](https://github.com/berguitta/BDownloader/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
![Platform: Windows](https://img.shields.io/badge/platform-Windows-0078D6.svg)
![Version: 0.1](https://img.shields.io/badge/version-0.1-blue.svg)

[Screenshots](#screenshots) ·
[Features](#features) ·
[Getting started](#getting-started) ·
[Full-auto downloads](#full-auto-downloads-what-works-today) ·
[Roadmap](docs/roadmap.md) ·
[Changelog](CHANGELOG.md) ·
[Contributing](CONTRIBUTING.md) ·
[Documentation](docs/README.md)

<br>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/downloads-light.png">
  <img src="docs/images/downloads-dark.png" width="900" alt="BDownloader's download list: three files downloading at 35 MB/s in total, one waiting for a hoster timer, then a queued, a paused, a finished and a failed download, with the eight connections of the selected file in the detail pane.">
</picture>

</div>

---

## Why BDownloader?

Download managers for file hosters have historically been heavy (a Java VM,
a Python runtime, a local web server you have to secure). BDownloader keeps
the ideas that made them great and drops the weight:

- **Native and light.** A single Rust binary that starts in under a second and
  stays small in memory. Nothing else to install.
- **Built for file hosters.** Copy a link and it shows up in the link grabber,
  already checked online, named, sized and grouped with its mirrors.
- **As automatic as the sites allow.** Wait timers, multi-step forms and
  "Free download" buttons are handled in the background, with a countdown in
  the progress bar. With a debrid or premium account, downloads are fully
  automatic.
- **Respectful.** Wait times are honoured and captchas are always answered by
  you. BDownloader never tries to defeat a site's protections.
- **Open and modular.** Every feature is a module you can switch off, and
  adding a hoster is usually a few lines of Rust. See
  [how to add a hoster](docs/adding-a-hoster.md).

## Screenshots

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/images/link-grabber.png"><img src="docs/images/link-grabber.png" alt="Link grabber: copied links checked online and grouped into packages, with mirrors, sizes, archive passwords and filters by hoster and status."></a>
      <p align="center"><b>Link grabber</b><br><sub>Links checked online, grouped into packages with their mirrors.</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="docs/images/torrent.png"><img src="docs/images/torrent.png" alt="A torrent selected in the download list, with its piece map, speeds, seeds, peers and ratio in the detail pane."></a>
      <p align="center"><b>BitTorrent</b><br><sub>Magnet links next to the DDL queue, with a live piece map.</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/images/command-palette.png"><img src="docs/images/command-palette.png" alt="Command palette opened with Ctrl+K over the download list, listing commands with their keyboard shortcuts."></a>
      <p align="center"><b>Command palette</b><br><sub>Every action one Ctrl+K away, with its shortcut.</sub></p>
    </td>
    <td width="50%" valign="top">
      <a href="docs/images/settings.png"><img src="docs/images/settings.png" alt="Settings page: the General section, with the list of sections on the left and a search box on top."></a>
      <p align="center"><b>Settings</b><br><sub>Searchable, one page per topic, light and dark themes.</sub></p>
    </td>
  </tr>
</table>

<sub>The screenshots show sample data and are rendered by the app itself;
see [docs/images](docs/images/README.md) to make them again.</sub>

## Features

**Downloads**
- **Multi-connection transfers**: files are split into segments downloaded in
  parallel when the server allows it.
- **Exact resume**: progress is saved next to the partial file
  (`name.part` + `name.part.json`), so a download continues at the right byte
  after a pause, a crash or a reboot.
- **Polite with servers**: connections per host adapt automatically when a
  server answers `429 Too Many Requests` or `503`.
- **Saved queue**, global and per-download speed limits, scheduler, power
  actions when the queue is done, anti-standby.

**Links**
- **Link grabber**: links from the clipboard, a paste or Click'n'Load are
  checked online right away (online, offline, unknown when a site hides the
  file behind a captcha, with name and size), grouped into packages with their
  mirrors, and start only when you pick them. Filter by hoster and status,
  check links again, and choose the save folder (per package too, with recent
  folders). Each package can go to a sub-folder named after it (the parts of
  one release end up together): the row shows the folder name, a click turns
  it on or off, and the package can be renamed to change it. A web page link
  becomes a pool of the files it lists.
- **Browser extension** for Chrome and Edge (`extension/`, optional module):
  after you pass an "I am not a robot" check on a hoster page yourself, the
  download you start there comes back to BDownloader's queue; a right-click
  sends links to the link grabber. It talks to the app on 127.0.0.1 only,
  after pairing with a code. See
  [docs/browser-extension.md](docs/browser-extension.md).
- **Folder decrypters** for 1fichier, Gofile, Mediafire and Pixeldrain lists.
- **Video and audio sites** through yt-dlp (installed on demand): YouTube,
  Vimeo, Dailymotion, Twitch, TikTok, SoundCloud, Bandcamp, Mixcloud and every
  other site yt-dlp supports. Pick the quality, or audio only (original, or
  MP3, M4A or Opus at the bitrate you choose, with ffmpeg). Playlists, albums
  and channels become one package with a line per video or track.
- **Podcasts**: paste a podcast's RSS feed and get one package with its
  episodes, saved under their titles.
- **BitTorrent and magnet links** next to the DDL queue, with a detail pane
  showing the piece map, speeds, seeds, peers, ratio and the fastest peers.
  In the link grabber, a magnet or `.torrent` link lists the files it will
  download (name, folder and size), read from the torrent's metadata. A
  torrent with several files is saved in a folder named after it.
  BDownloader can open
  magnet links and `.torrent` files from the browser or Explorer (opt-in in
  **Settings → Torrent**); links clicked while it runs go to the open window.
  Sharing (seeding) can be turned off to only download: nothing is sent and
  a finished torrent leaves the swarm at once.

**Hosters and accounts**
- **8 debrid services**: Real-Debrid, AllDebrid, Premiumize, Debrid-Link,
  TorBox, Offcloud, LinkSnappy, Mega-Debrid.
- **Premium accounts**: 1fichier, Rapidgator, Keep2Share, Tezfiles and
  Fileboom through their official APIs, and 19 XFileSharing hosters (DDownload,
  Katfile, Uploady, Send.cm, Clicknupload…) by logging in to the site.
- **Free mode** for 1fichier, Mediafire, Gofile, Google Drive, Krakenfiles,
  Pixeldrain, Dropbox and 30+ XFileSharing-based hosters (DDownload, Katfile,
  Uploady, DataNodes, Clicknupload…). Unknown XFileSharing sites are detected
  automatically. About 30 more hosters are recognised so that their links
  are caught and sent to your debrid service, and links to unknown hosters
  are tried with it too.
- **Secrets stay safe**: passwords and API keys live in the Windows Credential
  Manager, never in a plain file.
- **Secure DNS** (DNS over HTTPS) for BDownloader's own connections, when your
  provider's DNS blocks a hoster.
- **Public IP and country flag** in the status bar, to check at a glance that
  a VPN is on. BDownloader asks Cloudflare (country.is as a fallback) every 5
  minutes and when the network changes; turn it off in **Settings →
  Connection** and nothing is asked. Flags are bundled, never fetched.

**After the download**
- **Automatic extraction** of ZIP, 7z and RAR (multi-part) packages with the
  package password and your password list.
- **Checksum verification**, event scripts, Discord and Telegram notifications.

**Interface**
- **20 languages**: English, French, German, Spanish, Italian, Portuguese
  (Brazil), Dutch, Polish, Czech, Swedish, Romanian, Hungarian, Turkish,
  Russian, Ukrainian, Indonesian, Japanese, Korean, Simplified and Traditional
  Chinese.
- **Keyboard first**: a command palette (Ctrl+K) and
  [shortcuts](docs/keyboard-shortcuts.md) for the pages, the queue and the
  selected download (Space, Del, F2, Ctrl+V to add the copied links…).
- **Update check**: a button in the title bar when a new version is out,
  with its release notes; turn it off in Settings.
- Light and dark themes, context menus in the app's style with keyboard
  navigation and their shortcuts, tray icon with a quick menu, Windows
  notifications, mini window, portable mode.
- Works with Windows Snap and PowerToys FancyZones: the window shrinks to
  about 600 px wide, optional columns step aside and the sidebar becomes an
  icon bar.

## Getting started

> **Status: v0.1.** Windows 10/11 only for now.

### Download

Get the latest version from
[Releases](https://github.com/berguitta/BDownloader/releases):

- **`BDownloader-X.Y.Z-x64.msi`**: installer. Installs for your Windows
  account only, without administrator rights, with a Start menu shortcut.
- **`BDownloader-X.Y.Z-x64-portable.zip`**: portable copy. Unzip anywhere;
  settings and data stay in a `data` folder next to the executable.

BDownloader tells you when a new version is out (**Update available** in the
title bar, with what changed). It never installs anything by itself, and the
check can be turned off in **Settings → General**.

Until the release files are code signed, Windows SmartScreen may warn on the
first launch: click **More info**, then **Run anyway**. `SHA256SUMS.txt` in
each release lets you check the files.

### Build from source

1. Install [Rust](https://rustup.rs) (stable, MSVC toolchain) and the
   Visual Studio Build Tools with the **Desktop development with C++**
   workload.
2. Build and run:

   ```powershell
   git clone https://github.com/berguitta/BDownloader
   cd BDownloader
   cargo run --release -p bd-app
   ```

The command line tool is also available:

```powershell
cargo run --release -p bd-cli -- get https://example.com/file.zip -o D:\Downloads -c 8
cargo run --release -p bd-cli -- probe https://example.com/file.zip
```

Full build, test and debugging instructions: [docs/building.md](docs/building.md).

## Full-auto downloads: what works today

BDownloader resolves a hoster link in this order (configurable in
**Settings → Hosters & accounts**):

| Route | Automation | What you need |
|---|---|---|
| Debrid service | Fully automatic | A debrid account (API key) |
| Hoster premium API | Fully automatic | A premium account (1fichier, Rapidgator, Keep2Share, DDownload, Katfile…) |
| Free mode, no captcha | Fully automatic, waits shown as a countdown | Nothing |
| Free mode, code or image captcha | You type the code in a small BDownloader dialog | A few seconds of your time |
| Free mode, "I am not a robot" widget (Turnstile, reCAPTCHA, hCaptcha) | Not automatable: the page opens in your browser. With the [browser extension](docs/browser-extension.md), you pass the check and click download there, and BDownloader takes the download back | Your browser, or a debrid account |

The last row is the main limit today. Some free hosters (for example
Rapidgator, and DataNodes or Uploady depending on the day) put an interactive
captcha in front of the file. Those widgets are designed to need a human in a
real browser, and BDownloader deliberately does not solve or bypass them. The
full explanation, and the ideas we are exploring to make this smoother, are in
[docs/free-mode-and-captchas.md](docs/free-mode-and-captchas.md).

## Contributing

Hoster sites change all the time, so BDownloader lives on community fixes.
Good places to start:

- **A hoster broke?** Open a "Hoster broken" issue, or fix it: most fixes are
  in one file. See [docs/adding-a-hoster.md](docs/adding-a-hoster.md).
- **Add a debrid service**: [docs/adding-a-debrid-service.md](docs/adding-a-debrid-service.md).
- **Translate the interface**: [docs/translations.md](docs/translations.md).
- **Pick an item from the [roadmap](docs/roadmap.md).**

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. AI
coding agents should start with [AGENTS.md](AGENTS.md).

## Workspace at a glance

| Crate | Role |
|---|---|
| [`crates/bd-net`](crates/bd-net) | Download engine: probing, segmented transfers, resume, retries, per-host limits, secure DNS |
| [`crates/bd-core`](crates/bd-core) | Modules, settings, queue, link grabber, hosters, debrid, free mode, extraction, video, torrent |
| [`crates/bd-cli`](crates/bd-cli) | `bdl` command line tool |
| [`crates/bd-app`](crates/bd-app) | Desktop application built with [Slint](https://slint.dev) |
| [`xtask`](xtask) | Development tasks (icon rendering) |

Details in [docs/architecture.md](docs/architecture.md).

## Responsible use

BDownloader follows the rules of the services it talks to: wait times are
honoured, captchas are shown to you and never bypassed, and accounts are used
through official APIs. You are responsible for what you download and for
respecting each service's terms.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. The desktop UI uses Slint under its royalty-free license.

Unless you explicitly state otherwise, any contribution you submit for
inclusion in this project, as defined in the Apache-2.0 license, is dual
licensed as above, without any additional terms or conditions.
