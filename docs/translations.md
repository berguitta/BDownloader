# Translations

BDownloader ships in **20 languages**: English (the source language), French,
German, Spanish, Italian, Portuguese (Brazil), Dutch, Polish, Czech, Swedish,
Romanian, Hungarian, Turkish, Russian, Ukrainian, Indonesian, Japanese,
Korean, Simplified Chinese and Traditional Chinese. The language is chosen in
**Settings → Language** and applies at once.

## How it works

Every user-visible text is written in English and goes through **one gettext
catalogue per language**:

```
crates/bd-app/translations/
├── bd-app.pot                      every text, generated (the template)
├── fr/LC_MESSAGES/bd-app.po
├── de/LC_MESSAGES/bd-app.po
└── …
```

| Where the text lives | How it is translated |
|---|---|
| Slint UI (`crates/bd-app/ui/*.slint`) | `@tr("…")`. Slint bundles the catalogues into the binary at build time. Plurals use `@tr("{n} file" \| "{n} files" % count)`. |
| Rust (`crates/bd-app/src/*.rs`) | `t("…")` for a fixed text, `tf("… {} …", &[&value])` when a value is filled in. They read the same catalogues (`src/i18n.rs`). |
| Settings (`src/schema.rs`) | Written in English; labels, hints, options and the "i" explanations go through `t`. |
| Module names, account help (`bd-core`) | Translated in the app with `t` when shown. |
| Statuses and errors made in `bd-core` with a variable part ("Free mode, X wait: 12 s") | Matched against the templates in `i18n::DYNAMIC` and translated with their parts kept. Fixed ones are listed in `i18n::CORE_TEXTS`. |

Messages that come from a remote server (an API error text) are shown as the
server sent them.

## Checks

`cargo test -p bd-app` runs the translation checks (`src/i18n/tests.rs`):

- **every language has every text**, with the same placeholders (`{}`, `{n}`,
  `{name}`) and the number of plural forms its `Plural-Forms` header asks for.
  A failure prints the missing entries in `.po` format, ready to paste;
- **no stale texts** stay in a catalogue after the English text changed;
- **no hardcoded texts**: Slint `text:`, `title:`, `tooltip:`… must use
  `@tr`, and Rust toasts and detail lines must use `t`/`tf`;
- **the template is up to date** (`translations/bd-app.pot`).

After adding or changing an English text, regenerate the template:

```powershell
cargo test -p bd-app write_template -- --ignored
```

then add the text to every catalogue (the failing check lists them).

## Improving a translation

Edit `crates/bd-app/translations/<code>/LC_MESSAGES/bd-app.po` with any text
editor or a `.po` editor such as Poedit. Rebuild, then switch the language in
**Settings → Language**. Check that the text fits with a
[headless screenshot](building.md#headless-screenshots):

```powershell
$env:BD_SNAPSHOT = "out.png"; $env:BD_SNAPSHOT_LANG = "de"
cargo run -p bd-app --features snapshot
```

## Adding a language

1. Copy `translations/bd-app.pot` to
   `translations/<code>/LC_MESSAGES/bd-app.po`, set the `Language` and
   `Plural-Forms` headers, and fill in every `msgstr`.
2. Add `language!("<code>", "<native name>")` to `LANGUAGES` in
   `src/i18n.rs`.
3. If the script needs a specific Windows font (CJK), add it to
   `i18n::font_of`.
4. Run `cargo test -p bd-app`.

Right-to-left scripts (Arabic, Hebrew) are not supported yet: the layouts
assume left-to-right.

## Rules

- English is the source text, in plain words and sentence case.
- Keep placeholders exactly (`{}`, `{n}`, `{event}`…). Their order in a
  sentence may change only for `{n}`; `{}` are filled in order.
- Keep translations short enough for buttons and columns; long words are cut
  with "…" in narrow places.
- Product and protocol names stay as they are (BDownloader, Click'n'Load,
  yt-dlp, HTTP, SOCKS5).
