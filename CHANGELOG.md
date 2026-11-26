# Changelog

All notable changes to BDownloader are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Releases are tagged `vX.Y.Z` on `main`.

## [Unreleased]

### Added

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
- `CHANGELOG.md`, and the Git workflow (feature branches, Conventional Commits,
  SemVer) in `CONTRIBUTING.md` and `AGENTS.md`.

### Changed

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

- A finished download showed thin light lines inside its green progress bar
  (gaps between connection blocks). Finished, paused and failed bars are now
  one solid fill; blocks are only drawn while downloading.
- The window could not be snapped by PowerToys FancyZones or Windows Snap to
  zones narrower than 960 px. The minimum size is now 600 × 420: optional
  download columns hide, toolbars switch to icons, the sidebar becomes an icon
  bar, and long texts no longer widen the window.
- The speed button at the bottom right had a hover colour almost identical to
  the status bar and a hit area that did not match its label. It now covers
  the whole label with padding and uses the same hover and pressed look as the
  other buttons.
- Many texts stayed in English in French (detail pane, statuses, toasts,
  modules, account fields, units).
- Error toasts no longer depend on English or French words to get the error
  style.
