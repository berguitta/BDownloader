//! "Update available": asks GitHub Releases for a newer BDownloader a few
//! seconds after start and then once a day (Settings → General, on by
//! default). A newer version shows a button in the title bar that opens a
//! dialog with the release notes.
//!
//! Download opens the installer, or the portable zip for a portable copy, in
//! the browser: nothing is downloaded or installed without the user. "Skip
//! this version" hides that version until a newer one is out.

use std::time::{Duration, Instant};

use bd_core::update::Release;
use bd_core::Settings;

use crate::app::{App, UiMsg};
use crate::i18n::{t, tf};
use crate::{platform, AppWindow};

/// Time between two automatic checks while BDownloader stays open.
const INTERVAL: Duration = Duration::from_secs(24 * 3600);

/// Settings key of the version the user chose to skip.
const SKIPPED: &str = "skipped-update";

/// The running version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub struct State {
    /// The newer release shown in the title bar.
    pub release: Option<Release>,
    pub last_check: Option<Instant>,
    pub checking: bool,
}

/// Called every few seconds: checks when automatic checks are on and the
/// last one is old enough. Headless screenshots never check.
pub fn tick(app: &mut App) {
    if !app.settings.flag("check-updates", true) || std::env::var_os("BD_SNAPSHOT").is_some() {
        return;
    }
    if app.update.last_check.is_none_or(|at| at.elapsed() >= INTERVAL) {
        check(app, false);
    }
}

/// Asks GitHub in the background; the answer comes back as
/// [`UiMsg::Update`]. `manual` reports every outcome, not only news.
pub fn check(app: &mut App, manual: bool) {
    if app.update.checking {
        return;
    }
    app.update.checking = true;
    app.update.last_check = Some(Instant::now());
    if manual {
        app.toast(t("Checking for updates…"));
    }
    // The download engine's client follows the proxy and secure DNS settings.
    let (client, sender) = (app.manager.engine().client().clone(), app.sender.clone());
    app.runtime.spawn(async move {
        let result = bd_core::update::latest(&client).await;
        let _ = sender.send(UiMsg::Update { result, manual });
    });
}

/// The answer of a check.
pub fn handle(app: &mut App, ui: &AppWindow, result: Result<Option<Release>, String>, manual: bool) {
    app.update.checking = false;
    match result {
        Ok(Some(release)) if release.is_newer_than(CURRENT) => {
            let version = release.version.to_string();
            let skipped = app.settings.option(SKIPPED) == Some(version.as_str());
            if skipped && !manual {
                return;
            }
            let known = app.update.release.as_ref().is_some_and(|r| r.version == release.version);
            show(ui, &release);
            app.update.release = Some(release);
            let title = tf("BDownloader {} is available", &[&version]);
            if manual {
                ui.set_update_dialog_open(true);
            } else if !known {
                app.toast(title.clone());
                app.notify(false, &title, &t("Click Update available in the title bar to see what changed."));
            }
        }
        Ok(_) => {
            if manual {
                app.toast(tf("BDownloader is up to date ({})", &[&CURRENT]));
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "cannot check for updates");
            if manual {
                app.toast_error(tf("Cannot check for updates: {}", &[&e]));
            }
        }
    }
}

/// Fills the title bar button and the dialog.
fn show(ui: &AppWindow, release: &Release) {
    let subtitle = if release.published.is_empty() {
        tf("You have version {}.", &[&CURRENT])
    } else {
        tf("You have version {}. Released on {}.", &[&CURRENT, &release.published])
    };
    let hint = if Settings::portable_dir().is_some() {
        t("Portable copy: close BDownloader, then unzip the new version over this folder. The data folder is kept.")
    } else {
        t("The installer replaces this version and keeps your settings, queue and accounts.")
    };
    ui.set_update_version(release.version.to_string().into());
    ui.set_update_subtitle(subtitle.into());
    ui.set_update_notes(release.notes.as_str().into());
    ui.set_update_hint(hint.into());
    ui.set_update_available(true);
}

/// Texts built in Rust, again after a language change.
pub fn retranslate(app: &App, ui: &AppWindow) {
    if let Some(release) = &app.update.release {
        show(ui, release);
    }
}

/// "Download": opens the file for this kind of copy in the browser.
pub fn download(app: &App, ui: &AppWindow) {
    if let Some(release) = &app.update.release {
        platform::open_url(release.download_url(Settings::portable_dir().is_some()));
    }
    ui.set_update_dialog_open(false);
}

/// "Skip this version": hidden until a newer one is out.
pub fn skip(app: &mut App, ui: &AppWindow) {
    if let Some(release) = app.update.release.take() {
        app.settings.set_option(SKIPPED, release.version);
        app.save_settings();
    }
    ui.set_update_available(false);
    ui.set_update_dialog_open(false);
}
