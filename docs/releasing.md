# Releasing and updates

Releases are built by GitHub Actions, never on a personal computer. A tag
`vX.Y.Z` on `main` starts `.github/workflows/release.yml`, which builds the
files and creates a **draft** release. The maintainer reads the draft and
publishes it. Only published releases reach users.

## What a release contains

| File | For |
|---|---|
| `BDownloader-X.Y.Z-x64.msi` | Installer. Per-user install in `%LOCALAPPDATA%\Programs\BDownloader`, Start menu shortcut, no administrator rights. A newer installer replaces the old version. |
| `BDownloader-X.Y.Z-x64-portable.zip` | Portable copy: `bdownloader.exe`, `bdl.exe` and a `portable.flag` file, so settings and data stay in a `data` folder next to the executable. |
| `SHA256SUMS.txt` | SHA-256 of both files, to check a download with `Get-FileHash`. |

Settings, the queue and the account list live in `%APPDATA%\BDownloader`
(or in `data\` for the portable copy). Installing, upgrading or uninstalling
never touches them. Account secrets stay in the Windows Credential Manager.

The installer is described in `packaging/windows/bdownloader.wxs` (WiX
Toolset v5). Never change its `UpgradeCode`: it is what lets a new installer
replace an older version.

## Making a release

1. On a branch (`chore/release-X.Y.Z`):
   - set `version` in the root `Cargo.toml` (`[workspace.package]`) to
     `X.Y.Z` and run `cargo build` so `Cargo.lock` follows;
   - in `CHANGELOG.md`, rename `## [Unreleased]` to
     `## [X.Y.Z] - YYYY-MM-DD` and add a new empty `## [Unreleased]` above it;
   - open a pull request and merge it once CI is green.
2. Tag the merge commit on `main` and push the tag:

   ```powershell
   git switch main
   git pull
   git tag -a vX.Y.Z -m "BDownloader X.Y.Z"
   git push origin vX.Y.Z
   ```

3. Watch **Actions → Release**. The workflow stops if the tag does not match
   the version in `Cargo.toml`, if `CHANGELOG.md` has no `[X.Y.Z]` section, or
   if a test fails.
4. Open **Releases**, check the draft (notes, files, checksums), then click
   **Publish release**. From that moment the app offers the update.

A tag that was pushed by mistake: delete the draft release and the tag
(`git push origin :refs/tags/vX.Y.Z`) before anything is published. Never
reuse a version number that was published.

**Dry run**: a pull request that changes the workflow or `packaging/` runs
the same build and keeps the files as a workflow artifact, without a release.
**Actions → Release → Run workflow** does the same by hand.

## Code signing

Without a code signing certificate, Windows SmartScreen shows "Windows
protected your PC" the first time someone runs the installer or the
executable, until the files have built enough reputation. Signing removes the
warning (immediately with an EV certificate, after some downloads with a
standard one).

The workflow signs `bdownloader.exe`, `bdl.exe` and the `.msi` with
`signtool` when these repository secrets exist (**Settings → Secrets and
variables → Actions**):

| Secret | Value |
|---|---|
| `WINDOWS_CERTIFICATE` | The `.pfx` certificate file, base64-encoded: `[Convert]::ToBase64String([IO.File]::ReadAllBytes("cert.pfx"))` |
| `WINDOWS_CERTIFICATE_PASSWORD` | The `.pfx` password |

Without them the build still works, the files are unsigned, and the run shows
a warning. Never commit a certificate or its password.

Options to get a certificate:

- **SignPath Foundation** offers free code signing to open source projects
  (signing then happens in their service; the workflow would call their
  GitHub action instead of `signtool`).
- **Azure Trusted Signing**: a low-cost monthly service, also used through a
  GitHub action.
- A standard or EV code signing certificate from a certificate authority.
  Most are now delivered on a hardware token or a cloud HSM, which cannot be
  exported to a `.pfx`; in that case use the vendor's signing action.

## The in-app update check

`crates/bd-core/src/update.rs` asks the GitHub API for the latest release
(`GET /repos/berguitta/BDownloader/releases/latest`) and compares its tag with
the running version (Semantic Versioning, pre-releases are never offered).
`crates/bd-app/src/update.rs` runs the check about 10 seconds after start and
then once a day.

- On by default; **Settings → General → Check for updates** turns it off, and
  **Check now** checks at once.
- A newer version shows **Update available** in the title bar. It opens a
  dialog with the release notes (the release body, as plain text) and three
  buttons: **Download the update** opens the `.msi` (or the portable `.zip`
  for a portable copy) in the browser, **Later** closes the dialog, **Skip
  this version** hides that version until a newer one is out.
- Nothing is downloaded or installed by the app itself. The request goes
  through the same connection settings as downloads (proxy, secure DNS) and
  sends no data other than the `BDownloader/X.Y.Z` user agent.

To see the dialog without a release, take a
[headless screenshot](building.md#headless-screenshots) with
`BD_SNAPSHOT_UPDATE=1`.
