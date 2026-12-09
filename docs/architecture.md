# Architecture

BDownloader is a Cargo workspace of four crates plus a development helper.
Everything runs in one process: the Slint interface talks to the core
directly, there is no local web server and no IPC.

```
            ┌──────────────┐     ┌──────────────┐
            │   bd-app     │     │   bd-cli     │
            │ (Slint GUI)  │     │ (`bdl` tool) │
            └──────┬───────┘     └──────┬───────┘
                   │                    │
            ┌──────▼────────────────────▼──────┐
            │             bd-core              │
            │ modules · settings · queue ·     │
            │ grabber · hosters · free mode ·  │
            │ accounts · extraction · video ·  │
            │ torrent · Click'n'Load · …       │
            └──────────────┬───────────────────┘
                           │
            ┌──────────────▼───────────────────┐
            │              bd-net              │
            │ segmented HTTP engine · resume · │
            │ retries · rate limit · DoH DNS   │
            └──────────────────────────────────┘
```

Dependencies only point down: `bd-net` knows nothing about hosters,
`bd-core` knows nothing about Slint.

## Crates

### `bd-net`: the download engine

| File | Role |
|---|---|
| `engine.rs` | `Engine`, `DownloadRequest`, `DownloadControl`, `Progress`: splits a file into byte ranges, preallocates it, writes each segment at its offset, retries with backoff, adapts connections per host on 429/503 |
| `state.rs` | The `name.part.json` file that makes exact resume possible |
| `probe.rs` | `RemoteFile`: what the server says (size, ranges, name) |
| `rate.rs` | `RateLimiter` for global and per-download speed limits |
| `name.rs` | File names from URLs and headers, sanitised for Windows |
| `dns.rs` | Optional DNS over HTTPS used by every HTTP client of the app |
| `error.rs` | `Error` / `Result` |

### `bd-core`: everything that is not UI

| File | Role |
|---|---|
| `modules.rs` | `ModuleRegistry` and `BUILTIN_MODULES`: every feature is a module with dependencies |
| `settings.rs` | `Settings` persisted as TOML; extra options live in a string map so new options never break old files |
| `manager.rs` | `DownloadManager`: the queue (HTTP, video, torrent jobs), priorities, pause/resume, saved between sessions |
| `task.rs` | `LinkResolver`, `Resolved`, `ControlSlot` (progress, status text, wait countdown, cancel) |
| `grabber.rs` | Link grabber: online check (limited per host), packages, mirrors, package folders and sub-folders (`SubfolderRule`, `package_dir`), selection |
| `links.rs` | Finding links in any text (URL lists, forum posts, HTML), including `hxxp://` obfuscations |
| `packages.rs` | Package names for multi-part archives, archive detection, file links in web pages |
| `hosters.rs` | `HOSTERS` table, `HosterResolver` (debrid → premium → free), link checks, debrid and premium API clients |
| `free.rs` | Free mode flows (forms, waits, code captchas handed to the user), HTML helpers |
| `accounts.rs` | `SERVICES` table, account list (`accounts.toml`) and secrets in the Windows Credential Manager |
| `decrypt.rs` | Folder / list links expanded into files |
| `clicknload.rs` | Local Click'n'Load listener |
| `video.rs`, `tools.rs` | yt-dlp and ffmpeg, installed on demand; format picker, playlists, audio conversions (see [video-and-audio.md](video-and-audio.md)) |
| `podcast.rs` | Podcast RSS feeds read into episode links and titles |
| `torrent.rs` | BitTorrent and magnets through librqbit |
| `extract.rs` | ZIP, 7z and RAR extraction with password lists |
| `checksum.rs` | CRC / MD5 / SHA verification |
| `reconnect.rs` | Asking the internet box for a new IP (UPnP or a custom command), optional |
| `update.rs` | Latest GitHub release, version comparison, release notes as plain text |
| `publicip.rs` | Public IP address and country (Cloudflare trace, country.is fallback), local route probe |

### `bd-app`: the desktop application

| Path | Role |
|---|---|
| `ui/*.slint` | Screens (`downloads`, `grabber`, `accounts`, `extraction`, `settings`), `theme.slint` design tokens, shared `widgets.slint` |
| `src/main.rs` | Start-up: settings, engine, manager, resolver, window, timers |
| `src/app.rs` | `App` state shared by callbacks and the refresh timer; `UiMsg` messages from background tasks |
| `src/wiring.rs` | All UI callbacks |
| `src/update.rs` | "Update available": daily check, title bar button, release notes dialog |
| `src/publicip.rs` | Public IP and flag in the status bar: timers, network change, embedded flags (`assets/flags`) |
| `src/schema.rs` | Every option shown in Settings (English and French text, defaults, ranges). The Settings UI is generated from this table |
| `src/captcha.rs` | In-app dialog for code and image captchas |
| `src/i18n.rs`, `src/i18n/tests.rs` | Languages, `t`/`tf` for texts built in Rust (same gettext catalogues as Slint), translation checks |
| `src/menu.rs`, `ui/menu.slint` | Context menus drawn by the app (entries built in Rust, keyboard navigation) |
| `src/commands.rs`, `ui/app.slint` (`shortcuts`) | Keyboard shortcuts and the command palette: the command table, palette search, commands run in Rust; the `KeyBinding` elements live in `app.slint`. See [keyboard-shortcuts.md](keyboard-shortcuts.md) |
| `src/tray.rs`, `mini.rs`, `platform.rs`, `scheduler.rs` | Tray icon, mini window, Windows specifics, scheduler |
| `src/snapshot.rs` | Headless screenshots (`snapshot` feature) |
| `translations/` | gettext `.po` files (one per language) bundled at build time, and the `bd-app.pot` template |

### `bd-cli`

`bdl get` and `bdl probe`: the engine without the UI. Useful to reproduce
transfer bugs.

## How a link becomes a file

1. **Capture.** A link arrives from the clipboard watcher, a paste,
   Click'n'Load or drag and drop (`App::add_links`).
2. **Grabber.** Unless "start automatically" is on, it goes to the
   `Grabber`: `decrypt::expand` turns folders into files,
   `HosterResolver::check_link` (the hoster check, then a debrid link check)
   gets name / size / online status, and files are
   grouped into packages with their mirrors.
3. **Queue.** The user starts a selection: `Grabber::take_selected` produces
   `JobSpec`s that `DownloadManager` schedules (`max_parallel`, priorities).
4. **Resolve.** For an HTTP job the manager calls
   `LinkResolver::resolve(url, slot)`. In the app this is `HosterResolver`:
   - links of unknown sites are sniffed: a file is downloaded as is, an
     unknown XFileSharing page goes through free mode;
   - known hosters try, in order (configurable): **debrid accounts**,
     **hoster premium API**, then **free mode** if enabled;
   - while it works, the resolver writes into the `ControlSlot`: a status
     text ("Real-Debrid…"), or a wait countdown that the UI draws inside the
     progress bar.
5. **Download.** The resulting `Resolved { url, headers, file_name, via }`
   becomes a `DownloadRequest` for `bd-net::Engine`.
6. **Post-processing.** When a package finishes: checksum, extraction, event
   scripts and notifications, depending on enabled modules.

## Design rules

- **One process, no server.** Do not add a listening socket except opt-in
  modules like Click'n'Load.
- **Everything optional is a module** (`modules.rs`), off means it does not
  run.
- **Secrets never touch a plain file**: they go through `AccountStore` and
  the system keyring.
- **No `unsafe`** (`unsafe_code = "deny"` workspace-wide).
- **Free mode is a visitor, not an attacker**: it follows the site's own
  steps and waits, and hands any captcha to the user. See
  [free-mode-and-captchas.md](free-mode-and-captchas.md).
- **Settings are forward compatible**: new options go into
  `Settings::options` and `bd-app/src/schema.rs`, stored as text.

## Window frame and narrow windows

The main window draws its own title bar (`no-frame: true` in `app.slint`).
winit still gives it the standard Windows styles (`WS_CAPTION`,
`WS_THICKFRAME`, `WS_MINIMIZEBOX`, `WS_MAXIMIZEBOX`) and handles the
non-client area itself, so Aero Snap and PowerToys FancyZones can move and
size it; dragging the title bar starts the system move loop
(`frame::drag`), which FancyZones listens to (Shift+drag).

What blocked snapping was the minimum size: Slint gives the window the
minimum size of its layout, and a page that needed 960 px could not fit half a
screen or a FancyZones zone. The minimum is now 600 × 420 and every page stays
usable near that width:

- the window copies its width into `win-width` from a `changed width`
  handler and passes the available width (`avail`) to the pages; deciding the
  layout from a page's own width would create a binding loop with the
  layout's minimum size;
- below 1000 px the sidebar becomes an icon bar with tooltips; pages hide
  optional columns, show toolbar buttons as icons and scroll the filter chips;
- long texts (paths, labels) have `min-width: 0` or elide, so they never set
  the window's minimum width.

Each layout must fit the width that selects it: if the wide layout needs more
than the width where the narrow one starts, Slint raises the window minimum
and the window can never shrink back. The snapshot mode logs
`snapshot layout min_width=…` to check it at several widths and languages.

FancyZones cannot move windows of programs running as administrator unless
PowerToys also runs as administrator. The executable embeds an `asInvoker`
manifest (`build.rs`) and the app warns when it is elevated anyway (started
from an administrator terminal).

## Launch arguments and single instance

`src/launch.rs` reads `--minimized`, magnet links, web links and `.torrent`
paths from the command line. `src/instance.rs` keeps one instance: the first
holds `instance.lock` next to the settings and listens on 127.0.0.1 (random
port and token in `instance.txt`); a later launch sends its links there and
exits. Windows starts BDownloader with the link when the user enabled the
handlers in Settings → Torrent (`platform::set_magnet_handler`,
`set_torrent_files`, under `HKCU\Software\Classes`).

## Torrent file list in the grabber

When the torrent module is on, the grabber hands magnet and `.torrent` links
to `TorrentBackend::list_files` (`bd-core/src/torrent.rs`). It adds the link
to the shared librqbit session with `list_only`, which fetches the metadata
(from peers through DHT and trackers for a magnet) without starting the
download, and gives up after `LIST_TIMEOUT`. `listing` turns the metadata
into `TorrentFile`s (path inside the torrent, size, librqbit file id) and
leaves out BEP 47 padding files. The grabber stores them in
`GrabbedLink::torrent_files`; `refresh_grabber` adds one indented row per
file under the link when its list is open. The file id is kept so a later
change can download only the files the user picks (`only_files`).

## Torrent sharing

`TorrentBackend` holds one librqbit session, created on the first torrent
with the options read from Settings → Torrent (`TorrentOptions`): listening
port, upload limit, stop ratio and `seed`. With `seed` off
(`torrent-seed = false`) the session is built with librqbit's
`disable_upload` (cargo feature `disable-upload`): no bitfield or have
messages are sent, piece requests from peers are refused, and peers are
dropped once the torrent is complete. `TorrentOptions::keep_seeding` then
ends the job right after the download instead of seeding up to the ratio.
The session is not rebuilt while the app runs, so these options apply at the
next start.

## Torrent detail pane

When a torrent job is selected, the app asks `DownloadManager::torrent_detail`
once a second. It reaches the running `TorrentControl` (`bd-core/src/torrent.rs`)
through the job's `ControlSlot`, which reads from librqbit:

- the owned pieces (`Api::api_dump_haves`) and the piece size, turned into a
  map of at most `PIECE_MAP_CELLS` cells by `piece_map`;
- speeds, seeds, connected and known peers, uploaded bytes (`ManagedTorrent::stats`);
- the connected peers (`per_peer_stats_snapshot`): address, client name and
  byte counts, turned into speeds between two calls, fastest `PEERS_SHOWN`;
- the DHT routing table size.

librqbit does not expose per-peer progress, tracker states or the progress
inside a piece, so the pane does not show them. In headless screenshots,
`BD_SNAPSHOT_TORRENT=1` shows sample swarm data for a selected torrent.
