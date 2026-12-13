# Changelog

All notable changes to BDownloader are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `vX.Y.Z` on `main`.

## [Unreleased]

## [0.1.0] - 2026-12-13

### Added

- Video and audio from every site yt-dlp supports, not only a fixed list:
  a web page link is offered to yt-dlp (generic extractor off) before the
  page scan, so Mixcloud, Arte, Kick, PeerTube and the 1,800 other supported
  sites work from the link grabber. Mixcloud, Audiomack, Apple Podcasts, Kick,
  Streamable, Arte, France.tv, TED, Niconico and VK are also recognised by
  their domain.
- Playlists, albums and channels (a YouTube playlist, a Bandcamp album, a
  SoundCloud set…) become one package in the link grabber with a line per
  video or track, up to 1,000 entries. A link to one video inside a playlist
  still gives that video only.
- Podcast feeds: an RSS feed link becomes one package with its episodes,
  saved under the episode titles.
- Audio only as M4A (AAC) or Opus, next to the original stream and MP3
  (needs ffmpeg), in the link grabber and for automatic starts.
- **Settings → Video → Audio quality for conversions**: best variable bitrate
  (default) or 320, 256, 192 or 128 kbit/s for MP3, M4A and Opus.
- 22 more premium accounts in **Settings → Hosters & accounts**: Keep2Share,
  Tezfiles and Fileboom through their official API, and 19 XFileSharing
  hosters (DDownload, Katfile, Uploady, Send.cm, Clicknupload, Hexupload,
  DataNodes, Filespace, Filefox…) by logging in to the site with your own
  account, so premium downloads skip waits and captchas. A site that asks for
  a captcha at login is reported, not bypassed.
- Status bar: the public IP address that download sites see, with the flag
  of its country, to check at a glance that a VPN is on. It is looked up
  every 5 minutes and as soon as the network changes (a VPN connecting, a new
  Wi-Fi), through the proxy and secure DNS settings. BDownloader asks
  Cloudflare (`one.one.one.one/cdn-cgi/trace`) and, when it cannot be
  reached, country.is; nothing else is sent. Without a network it says
  "Offline"; click the address to check again. On narrow windows only the
  flag stays, with the address in its tooltip. Turn it off in **Settings →
  Connection → Show the public IP address**. The flags (country-flag-icons,
  MIT) are bundled in the app.
- Browser extension for Chrome and Edge (`extension/`), with the new
  **Browser extension** module: when free mode needs an "I am not a robot"
  check, the hoster page opens in the browser and the download waits ("Waiting
  for your browser…"); after you pass the check and click download there, the
  extension hands the download back to BDownloader. The extension never
  answers a captcha. It can also send a link or selected links to the link
  grabber from the context menu, and its badge shows the files waiting. It
  talks to BDownloader on 127.0.0.1 only, after pairing with a short code
  (**Settings → Captcha → Pair the browser extension**); the token is kept in
  the Windows Credential Manager.
- Link grabber lists the files of a magnet or `.torrent` link before it is
  started: the torrent's metadata is fetched (from peers, for a magnet) and
  the link shows its real name, total size and a "N files" chip that opens
  the list of paths and sizes. Short lists open by themselves. When no peer
  answers within 90 seconds the link stays addable with an "Unknown" status.
- Link grabber: save a package in a sub-folder named after it. Each package
  row has a switch and shows the folder name (the full path in its tooltip),
  and a package can be renamed from its menu to change the folder name. The
  new **Settings → General → Save each package in a sub-folder named after
  it** chooses the default: never, packages with several files (the former
  behaviour), or always, a single file too.
- Command palette (Ctrl+K or Ctrl+Shift+P, or the keyboard button of the title
  bar): type a few letters of a command and press Enter. It lists every
  command with its shortcut, and the commands on the selected download.
- Keyboard shortcuts: Ctrl+N add links, Ctrl+V add the links of the clipboard,
  Ctrl+R start all, Ctrl+P pause all, Ctrl+L speed limit, Ctrl+T theme, Ctrl+M
  mini mode, F1 help, Ctrl+1…5 and Ctrl+, for the pages (also on AZERTY
  keyboards). In the downloads list: arrows, Home and End to select, Space to
  pause or resume, Enter to open, Del to remove from the list, F2 to rename,
  Ctrl+C to copy the link, Ctrl+E to open the folder, Ctrl+arrows, Ctrl+Home
  and Ctrl+End to move in the queue, Ctrl+F to filter. Esc leaves a text field
  and closes the Add links and Rename dialogs; Ctrl+Enter adds the links. The
  right-click menu shows the shortcut of each entry. See
  `docs/keyboard-shortcuts.md`.
- `BD_SNAPSHOT_KEYS` presses keys in headless screenshots.
- Torrent sharing switch: **Settings → Torrent → Share with other peers
  (seeding)**, on by default. Turned off, BDownloader only downloads: it sends
  no data to other peers (librqbit's upload is disabled) and leaves the swarm
  as soon as the torrent is complete, ignoring the stop ratio. Applies at the
  next start.
- Weekly hoster checks in CI (`.github/workflows/hosters.yml`): the public
  test links of `crates/bd-core/tests/hosters_live.toml` are resolved with the
  free mode only, without secrets or accounts, and an issue is opened for
  each hoster that breaks, then closed when it works again. Also runnable
  locally with `cargo test -p bd-core --test hosters_live -- --ignored`.
- Link grabber checks every link as soon as it arrives, 8 at a time and 2 per
  host: online, offline, unknown (the site hides the file behind a captcha or a
  browser check, explained in a tooltip) or check failed, with the file name and
  size. New checks for Pixeldrain (public API) and Dropbox (headers); when a
  hoster cannot tell, the link-check API of a configured Real-Debrid or
  AllDebrid account is used. "Check again" for one link, a package, or every
  shown link that is offline, unknown or failed.
- Link grabber filter panel: show or hide links by hoster (with counts, all,
  none, double-click for only one) and by status. Only checked links that are
  shown are started, and the footer says how many are hidden.
- Link grabber save folder: pre-filled with the default download folder, with
  Browse, recent folders, and a folder per package from its row or menu.
- 18 new interface languages, for 20 in total: German, Spanish, Italian,
  Portuguese (Brazil), Dutch, Polish, Czech, Swedish, Romanian, Hungarian,
  Turkish, Russian, Ukrainian, Indonesian, Japanese, Korean, Simplified and
  Traditional Chinese, next to English and French. CJK languages use a fitting
  Windows font.
- Translation checks in `cargo test`: every language has every text with the
  same placeholders and plural forms, no stale or hardcoded texts, and an up to
  date `translations/bd-app.pot` template.
- Context menus drawn by the app (downloads, column header, grabber links and
  packages, recent folders), styled for the light and dark themes, with icons,
  submenus, keyboard navigation (arrows, Enter, Esc, Home, End), closing on an
  outside click, and kept inside the window.
- Tooltips for icon buttons, the sidebar in icon mode, link statuses and text
  fields whose value does not fit.
- Magnet links and `.torrent` files can open in BDownloader: two opt-in
  settings in **Settings → Torrent** register BDownloader for the current
  Windows user (no administrator rights). Turning them off removes only
  handlers that point to BDownloader.
- One instance at a time: a magnet link clicked or a `.torrent` file opened
  while BDownloader runs goes to the running window (link grabber, window
  brought to the front); a second plain launch just shows the window.
- Torrent detail pane: selecting a torrent shows its source, progress, package,
  save path and priority, and on the right a piece map (owned, partly owned
  and missing pieces, grouped into at most 400 cells for big torrents), live
  download and upload speeds, seeds and peers connected versus known, uploaded
  bytes, ratio, ETA, pieces owned, piece size, the 20 fastest peers (address,
  client, speeds) and the DHT routing table size. Read from librqbit once a
  second, only for the selected torrent.
- A warning when BDownloader runs as administrator, since tools like
  FancyZones cannot move an elevated window.
- `CHANGELOG.md`, and the Git workflow (feature branches, Conventional Commits,
  SemVer) in `CONTRIBUTING.md` and `AGENTS.md`.
- Prebuilt releases: a `vX.Y.Z` tag builds a Windows installer (`.msi`,
  per-user, no administrator rights) and a portable zip in GitHub Actions,
  with SHA-256 checksums and the notes of this changelog, as a draft release
  to review before publishing. The files are code signed once a certificate
  is configured. See `docs/releasing.md`.
- Update check: about 10 seconds after start and then once a day,
  BDownloader asks GitHub Releases for a newer version. An **Update
  available** button in the title bar opens the release notes, with
  **Download the update** (the installer, or the zip for a portable copy, in
  the browser), **Later** and **Skip this version**. Nothing is installed by
  the app. **Settings → General** turns the check off or runs it at once.

### Changed

- The "Create a folder per package" setting became the three-way "Save each
  package in a sub-folder named after it"; a turned-off switch carries over as
  "Never". A package saved to its own folder now gets its sub-folder inside
  that folder too, when the sub-folder is on.

- All texts built in Rust (statuses, notifications, settings, module names,
  account help, menus) now come from the same gettext catalogues as the Slint
  interface; settings no longer keep French text in the code.
- Settings text and folder fields stretch to the available width.
- New settings icon: a gear instead of the sun-like spokes.
- The version next to the name is the plain version (`v0.1.0`), without
  "preview".
- Event script messages (Discord, Telegram) are sent in the interface
  language.

### Fixed

- Hoster links were often not caught or were dropped from the link grabber.
  Links written without `https://` (`rapidgator.net/file/…`,
  `www.site.com/file.zip`), several links glued together without a space,
  links separated by `|` or between `« »` quotes, and `&amp;` copied from a
  page are now recognised. The page of a hoster BDownloader does not know is
  no longer marked offline and unticked: it stays in the grabber as
  "checked when downloading", and a debrid account is tried on it.
- About 30 hosters supported by debrid services were added (Uloz.to,
  Filer.net, File.al, Rapidrar, Upstore, Buzzheavier, Qiwi, Vikingfile…),
  with many missing mirror domains of known ones (Clicknupload, Katfile,
  Turbobit, Mixdrop, Easybytez…). Their free mode handles XFileSharing pages
  and direct files, and hands other pages to the browser. Defunct Zippyshare
  and Fastupload were removed.
- Download menu, **Delete with files**: a finished torrent with several files
  kept its files, a video kept its partial files (yt-dlp names them after the
  video id), and a file that could not be deleted (open in another program)
  failed silently. These files are now deleted, and a failure shows a
  message with the reason. The package sub-folder the download was saved in
  is deleted too once nothing is left in it.
- Videos from the link grabber all went into one "Videos" package, so their
  sub-folder was named "Videos". Each video is now its own package named
  after its title, and so is its sub-folder.
- Names that Windows refuses no longer lose the real title. A video title
  with a dot keeps all of it as its package name (it was cut like a file
  extension), and file and folder names are cleaned more carefully:
  forbidden characters become `_`, every reserved device name (`CON`, `NUL`,
  `COM1`, `CONIN$`, `COM¹`…) is prefixed, and a long name is shortened by
  Windows length rules with its extension kept. Video files get Windows-safe
  names of a bounded length from yt-dlp.
- A torrent with several files is saved in a folder named after it, as in
  other clients, instead of spreading its files over the download folder.
  **Open file** and **Open folder** now find it.
- A paused torrent never started again with **Start** or **Force start**.
- **Remove from list** on a paused torrent left it in the torrent session,
  which kept its files open.
- **Restart from zero** on a finished download now deletes the old file
  first, so the new copy keeps its name instead of becoming `name (1)`. It
  also deletes the partial files of a video or a torrent, and a restarted
  download can no longer lose its new files to the cleanup of the old run.
- The **Connections** submenu shows a check mark on the value set for the
  download.
- A finished download showed thin light lines inside its green progress bar
  (gaps between connection blocks). Finished, paused and failed bars are now
  one solid fill; blocks are only drawn while downloading.
- The window could not be snapped by PowerToys FancyZones or Windows Snap. Two
  causes: the layout forced a minimum width of 960 px and more (up to 1343 px
  in Russian, so the window could never get narrower than its wide layout),
  and an app started from an administrator terminal cannot be moved by a
  non-elevated FancyZones. The minimum size is now 600 × 420, each layout fits
  the width that selects it (optional columns hide, toolbars switch to icons,
  the sidebar becomes an icon bar, long labels shorten with "…"), and the
  executable embeds an `asInvoker` manifest so it never asks for elevation.
- The speed box of the status bar: its buttons overflowed in long languages.
  It is now drawn in the window, sizes to its content, and pause/resume are
  icon buttons with tooltips.
- Clicking a magnet link did nothing: no handler was registered with Windows.
- The speed button at the bottom right had a hover colour almost identical to
  the status bar and a hit area that did not match its label. It now covers
  the whole label with padding and uses the same hover and pressed look as the
  other buttons.
- Many texts stayed in English in French (detail pane, statuses, toasts,
  modules, account fields, units).
- Error toasts no longer depend on English or French words to get the error
  style.

[Unreleased]: https://github.com/berguitta/BDownloader/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/berguitta/BDownloader/releases/tag/v0.1.0
