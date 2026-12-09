//! Public IP address and country flag in the status bar (Settings →
//! Connection → "Show the public IP address", on by default).
//!
//! The address is looked up a few seconds after start, every
//! [`INTERVAL`], and at once when the network changes: the local address of
//! the route to the internet is probed every [`ROUTE_PROBE`] (no traffic),
//! and a new one, such as a VPN connecting, triggers a lookup. Without a
//! route the status bar says "Offline" and nothing is asked. A failed lookup
//! is tried again after [`RETRY`]. Clicking the address looks it up again.
//!
//! Which services are asked is documented in [`bd_core::publicip`]. Flags
//! come from `assets/flags`, embedded by `build.rs`: nothing is fetched to
//! draw them.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use bd_core::publicip::PublicIp;

use crate::app::{App, UiMsg};
use crate::i18n::{t, tf};
use crate::AppWindow;

include!(concat!(env!("OUT_DIR"), "/flags.rs"));

/// Settings key of the on/off switch.
pub const SETTING: &str = "public-ip";

/// Time between two lookups while the network stays the same.
const INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Time before trying again after a failed lookup.
const RETRY: Duration = Duration::from_secs(60);

/// Time between two checks of the local route.
const ROUTE_PROBE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct State {
    found: Option<PublicIp>,
    error: Option<String>,
    checking: bool,
    last_check: Option<Instant>,
    /// Local address of the route to the internet at the last probe, and
    /// when it was probed. `None` before the first probe.
    route: Option<(Option<IpAddr>, Instant)>,
}

impl State {
    fn offline(&self) -> bool {
        matches!(self.route, Some((None, _)))
    }
}

fn enabled(app: &App) -> bool {
    app.settings.flag(SETTING, true)
}

/// Called on every refresh of the window; cheap unless a probe or a lookup
/// is due.
pub fn tick(app: &mut App, ui: &AppWindow) {
    if !enabled(app) || std::env::var_os("BD_SNAPSHOT").is_some() {
        return;
    }
    let probe_due = app.public_ip.route.is_none_or(|(_, at)| at.elapsed() >= ROUTE_PROBE);
    if !probe_due || app.public_ip.checking {
        return;
    }
    let route = bd_core::publicip::local_route();
    let changed = app.public_ip.route.is_some_and(|(old, _)| old != route);
    app.public_ip.route = Some((route, Instant::now()));
    if route.is_none() {
        if changed || app.public_ip.last_check.is_none() {
            app.public_ip.found = None;
            app.public_ip.error = None;
            show(app, ui);
        }
        return;
    }
    let wait = if app.public_ip.error.is_some() { RETRY } else { INTERVAL };
    if changed || app.public_ip.last_check.is_none_or(|at| at.elapsed() >= wait) {
        check(app, ui);
    }
}

/// Looks the address up in the background; the answer comes back as
/// [`UiMsg::PublicIp`].
pub fn check(app: &mut App, ui: &AppWindow) {
    if !enabled(app) || app.public_ip.checking || std::env::var_os("BD_SNAPSHOT").is_some() {
        return;
    }
    app.public_ip.checking = true;
    app.public_ip.last_check = Some(Instant::now());
    show(app, ui);
    // The engine's client follows the proxy and secure DNS settings, so the
    // address shown is the one downloads use.
    let (client, sender) = (app.manager.engine().client().clone(), app.sender.clone());
    app.runtime.spawn(async move {
        let result = bd_core::publicip::lookup(&client).await;
        let _ = sender.send(UiMsg::PublicIp(result));
    });
}

/// "Click to check again" on the status bar.
pub fn refresh_now(app: &mut App, ui: &AppWindow) {
    // Probe the route again too: the user may have just plugged a cable.
    app.public_ip.route = None;
    app.public_ip.last_check = None;
    tick(app, ui);
}

/// The answer of a lookup.
pub fn handle(app: &mut App, ui: &AppWindow, result: Result<PublicIp, String>) {
    app.public_ip.checking = false;
    if !enabled(app) {
        return;
    }
    match result {
        Ok(found) => {
            app.public_ip.found = Some(found);
            app.public_ip.error = None;
        }
        Err(e) => {
            tracing::info!(error = %e, "cannot look up the public IP address");
            app.public_ip.error = Some(e);
        }
    }
    show(app, ui);
}

/// The switch in Settings changed.
pub fn setting_changed(app: &mut App, ui: &AppWindow) {
    if enabled(app) {
        refresh_now(app, ui);
    } else {
        // An answer still on its way is dropped by `handle`.
        let checking = app.public_ip.checking;
        app.public_ip = State { checking, ..State::default() };
    }
    show(app, ui);
}

/// Texts built in Rust, again after a language change.
pub fn retranslate(app: &App, ui: &AppWindow) {
    show(app, ui);
}

/// Pushes the state to the status bar.
fn show(app: &App, ui: &AppWindow) {
    let state = &app.public_ip;
    ui.set_ip_shown(enabled(app));
    let retry = t("Click to check again.");
    let (text, tip, problem, country) = if let Some(found) = &state.found {
        let country = match &found.country {
            Some(code) => tf("Country: {}", &[code]),
            None => t("Country unknown"),
        };
        let mut tip = format!(
            "{}\n{country}\n{}",
            tf("Public IP address: {}", &[&found.ip]),
            tf("Checked with {}.", &[&found.source])
        );
        if let Some(e) = &state.error {
            tip.push('\n');
            tip.push_str(&tf("The last check failed: {}", &[e]));
        }
        (found.ip.to_string(), format!("{tip}\n{retry}"), state.error.is_some(), found.country.as_deref())
    } else if state.offline() {
        (t("Offline"), format!("{}\n{retry}", t("No network connection.")), true, None)
    } else if let Some(e) = &state.error {
        (t("IP unknown"), format!("{}\n{retry}", tf("Cannot check the public IP address: {}", &[e])), true, None)
    } else {
        ("…".to_owned(), t("Checking the public IP address…"), false, None)
    };
    ui.set_ip_text(text.into());
    ui.set_ip_tip(tip.into());
    ui.set_ip_problem(problem);
    match country.and_then(flag) {
        Some(image) => {
            ui.set_ip_flag(image);
            ui.set_ip_has_flag(true);
        }
        None => ui.set_ip_has_flag(false),
    }
}

/// The embedded flag of a country code (`CH`).
pub fn flag(code: &str) -> Option<slint::Image> {
    let index = FLAGS.binary_search_by(|(c, _)| (*c).cmp(code)).ok()?;
    slint::Image::load_from_svg_data(FLAGS[index].1).ok()
}

/// Headless screenshots show a sample address from the documentation range,
/// so the status bar can be checked offline.
#[cfg(feature = "snapshot")]
pub fn show_demo(app: &mut App, ui: &AppWindow) {
    if !enabled(app) {
        return;
    }
    app.public_ip.found =
        Some(PublicIp { ip: IpAddr::from([203, 0, 113, 7]), country: Some("CH".to_owned()), source: "Cloudflare" });
    show(app, ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_sorted_and_complete() {
        assert!(FLAGS.len() > 240, "only {} flags", FLAGS.len());
        assert!(FLAGS.windows(2).all(|w| w[0].0 < w[1].0), "the table must be sorted for binary search");
        for code in ["CH", "FR", "US", "DE", "JP", "BR", "NL", "SE", "GB"] {
            assert!(FLAGS.binary_search_by(|(c, _)| (*c).cmp(code)).is_ok(), "missing flag {code}");
        }
    }

    #[test]
    fn flags_are_plain_svg() {
        for (code, svg) in FLAGS {
            let text = std::str::from_utf8(svg).unwrap_or_else(|_| panic!("{code}.svg is not UTF-8"));
            assert!(text.trim_start().starts_with("<svg"), "{code}.svg does not start with <svg");
            // Nothing that could load something from outside the file.
            for bad in ["<script", "<image", "href=\"http", "url(http", "<foreignObject"] {
                assert!(!text.contains(bad), "{code}.svg contains {bad}");
            }
        }
    }

    #[test]
    fn unknown_codes_have_no_flag() {
        assert!(flag("XX").is_none());
        assert!(flag("").is_none());
        assert!(flag("ch").is_none());
    }
}
