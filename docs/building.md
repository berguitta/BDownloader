# Building, running and testing

## Requirements

- **Windows 10 or 11.** Other platforms are not supported yet (the account
  store uses the Windows Credential Manager, and some features call Windows
  APIs). Porting is on the [roadmap](roadmap.md).
- **Rust stable, MSVC toolchain**, at least the version in
  `Cargo.toml` (`rust-version`). Install with [rustup](https://rustup.rs).
- **Visual Studio Build Tools** with the *Desktop development with C++*
  workload (needed by the bundled UnRAR library and the Windows resources).

## Build and run

```powershell
cargo build --release                 # whole workspace
cargo run --release -p bd-app         # desktop app (binary: bdownloader.exe)
cargo run --release -p bd-cli -- get <url> -o D:\Downloads -c 8   # CLI (binary: bdl.exe)
cargo run --release -p bd-cli -- probe <url>
```

Release binaries land in `target\release\`. Debug builds show a console with
logs; release builds of the app use the Windows GUI subsystem.

## The checks CI runs

Run these before every pull request. CI (`.github/workflows/ci.yml`, on
`windows-latest`) fails on any of them:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Clippy warnings are errors in CI. `rustfmt.toml` sets `max_width = 120`.

## Tests

- **Unit tests** live next to the code (`#[cfg(test)] mod tests`). Hoster
  parsing helpers in `free.rs` are tested with small HTML snippets; add one
  for every site quirk you handle.
- **Integration tests**: `crates/bd-net/tests/engine.rs` (local HTTP server,
  ranges, resume) and `crates/bd-core/tests/manager.rs` (queue).
- **Live free-mode test** (ignored by default, hits the real site):

  ```powershell
  $env:BD_FREE_URL = "https://hoster.example/abc123/file.zip"
  cargo test -p bd-core --test free_live -- --ignored --nocapture
  ```

  Add `$env:BD_SECURE_DNS = "cloudflare"` (or `quad9`, `google`, or an
  `https://` DoH URL) if your provider blocks the hoster. A code captcha is
  printed and left unanswered. Never commit real links to tests.

## Weekly hoster checks

`.github/workflows/hosters.yml` checks every hoster listed in
`crates/bd-core/tests/hosters_live.toml` each Monday (and on demand from the
Actions tab, optionally for some hosters only). It never runs on pull
requests and needs no secrets or accounts:

- hosters with a free flow are resolved with the free mode only (wait timers
  honoured, captchas never answered), then the file server must send the
  first bytes of the file;
- hosters whose free mode always needs a browser (`Free::Browser`) are only
  checked: the file page must show the file as online.

When a hoster breaks, the workflow opens an issue titled
`Hoster check failed: <hoster>` with the labels `hoster` and `hoster-check`,
comments on it while it stays broken, and closes it when the check passes
again. The status says what to do: `offline` (replace the test link),
`captcha` (free mode now needs a browser) or `failed` (the site changed).

Run the same checks locally:

```powershell
cargo test -p bd-core --test hosters_live -- --ignored --nocapture
$env:BD_HOSTER_ONLY = "Pixeldrain,Gofile"        # only these hosters
$env:BD_HOSTER_REPORT = "report.json"            # JSON report, as in CI
```

Test links must be small, harmless public files uploaded on purpose for this
check; the rules are at the top of `hosters_live.toml`. `cargo test` checks
that each link belongs to its hoster. GitHub runners use datacenter IP
addresses, which some hosters block or treat as bots: a hoster that only
fails in CI can be left out of the list.

## Useful environment variables

| Variable | Effect |
|---|---|
| `BD_LOG` | Log filter, e.g. `debug` or `bd_core=debug,info` |
| `BD_SETTINGS` | Use another settings file (development, portable tests) |
| `BD_FREE_DUMP` | Folder where free mode saves each HTML page of a flow (`step0.html`, `step1.html`…). The fastest way to debug a hoster |
| `BD_FREE_URL` | Link used by the live free-mode test |
| `BD_SECURE_DNS` | DoH provider for the live free-mode test |
| `BD_SNAPSHOT*` | Headless screenshots, see below |

Settings live in `%APPDATA%\BDownloader\config\settings.toml`. A
`portable.flag` file next to the executable keeps all data in a `data`
folder beside it.

## Headless screenshots

The `snapshot` feature renders the real UI without a window and saves a PNG.
It is handy for pull requests that change the UI and for agents that cannot
see a screen:

```powershell
$env:BD_SNAPSHOT = "out.png"
$env:BD_SNAPSHOT_PAGE = "4"      # 0 downloads, 1 link grabber, 4 settings
$env:BD_SNAPSHOT_THEME = "2"     # 1 light, 2 dark
cargo run --release -p bd-app --features snapshot
```

Other variables: `BD_SNAPSHOT_SECONDS`, `BD_SNAPSHOT_LINKS`,
`BD_SNAPSHOT_SELECT`, `BD_SNAPSHOT_SIZE` (`1440x900`), `BD_SNAPSHOT_LANG`
(`de`, `ja`…), `BD_SNAPSHOT_CATEGORY` (settings section),
`BD_SNAPSHOT_MENU` (`row,x,y`: open the context menu of a download row, `-1`
for the column header) with `BD_SNAPSHOT_SUBMENU` (entry index),
`BD_SNAPSHOT_TIP` (`x,y,text`: show the tooltip), `BD_SNAPSHOT_TORRENT`
(sample swarm details), `BD_SNAPSHOT_UPDATE` (the "Update available" dialog
with a sample release), `BD_SNAPSHOT_DEMO` (a sample queue and link grabber
instead of the real ones, as in the README screenshots) and `BD_SNAPSHOT_KEYS` (keys pressed halfway through,
comma-separated: chords such as `Control+K` or `Down`, or text to type, e.g.
`Control+K,pause` to show the palette). The log line
`snapshot layout min_width=…` gives the narrowest width the page allows;
keep it near 600 px so the window still fits half a screen and FancyZones
zones. See `crates/bd-app/src/snapshot.rs` and `apply_snapshot_options` in
`main.rs`. Use a temporary settings file (`BD_SETTINGS`) so screenshots do
not show your own folders.

The README screenshots in `docs/images` are made this way; the exact commands
are in [images/README.md](images/README.md).

## Icons

`assets/logo.svg` is the source of every icon. After changing it:

```powershell
cargo run -p xtask -- icons
```

The generated PNG and ICO files are committed, so normal builds do not need
this step.

## Release builds

The installer and the portable zip are built by GitHub Actions from a
`vX.Y.Z` tag, not locally. See [releasing.md](releasing.md).
