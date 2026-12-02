//! Live regression checks of the supported hosters, run every week by
//! `.github/workflows/hosters.yml` and never by the normal CI.
//!
//! Each entry of `hosters_live.toml` names a hoster and a public test link.
//! Hosters with a free flow are resolved with the free mode only (no account,
//! no debrid service, wait timers honoured, captchas never answered) and the
//! file server must then send the first bytes of the file. Hosters whose free
//! mode always needs a browser are only checked: the file page must show the
//! file as online.
//!
//! Run them locally (all hosters, or only some):
//! `cargo test -p bd-core --test hosters_live -- --ignored --nocapture`
//! with `BD_HOSTER_ONLY=Pixeldrain,Gofile` to pick hosters and
//! `BD_HOSTER_REPORT=report.json` to write the JSON report the workflow reads.
//!
//! The non-ignored test checks the list itself and runs with `cargo test`.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bd_core::free::FreeError;
use bd_core::hosters::{self, Free, LinkCheck};
use bd_core::task::{ControlSlot, Resolved};
use serde::{Deserialize, Serialize};
use url::Url;

const LIST: &str = include_str!("hosters_live.toml");

/// Longest wait for one hoster, wait timers included, unless the entry sets
/// its own `timeout_secs`.
const DEFAULT_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default, rename = "link")]
    links: Vec<Entry>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// Hoster name exactly as in `hosters::HOSTERS`.
    hoster: String,
    /// Public link to a small, harmless file.
    url: String,
    timeout_secs: Option<u64>,
}

/// Result for one hoster, as written to the JSON report.
#[derive(Debug, Serialize)]
struct Outcome {
    hoster: String,
    url: String,
    /// "resolve" (free mode and file server) or "check" (file page only).
    kind: &'static str,
    /// "ok", "offline" (the test link is gone), "captcha" (free mode now
    /// needs a browser) or "failed".
    status: &'static str,
    detail: String,
    seconds: u64,
}

fn list() -> Vec<Entry> {
    toml::from_str::<List>(LIST).expect("hosters_live.toml is valid").links
}

#[test]
fn test_links_match_their_hoster() {
    let mut seen = HashSet::new();
    for entry in list() {
        let url = Url::parse(&entry.url).unwrap_or_else(|e| panic!("{}: bad URL: {e}", entry.hoster));
        assert_eq!(url.scheme(), "https", "{}: use an https link", entry.hoster);
        assert_eq!(
            hosters::hoster_of(&url),
            Some(entry.hoster.as_str()),
            "{}: the link does not belong to this hoster",
            entry.hoster
        );
        assert!(seen.insert(entry.hoster.clone()), "{}: listed twice", entry.hoster);
        assert!(entry.timeout_secs.is_none_or(|t| t > 0), "{}: timeout_secs must be positive", entry.hoster);
    }
}

#[tokio::test]
#[ignore]
async fn hosters_still_work() {
    if let Ok(provider) = std::env::var("BD_SECURE_DNS") {
        bd_net::dns::set_secure_dns(bd_net::dns::endpoint_of(&provider));
    }
    let only: Vec<String> = std::env::var("BD_HOSTER_ONLY")
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let entries: Vec<Entry> =
        list().into_iter().filter(|e| only.is_empty() || only.contains(&e.hoster.to_lowercase())).collect();
    if entries.is_empty() {
        println!("no test links to check");
    }

    // Different hosters do not share servers: check them all at once.
    let outcomes = futures_util::future::join_all(entries.into_iter().map(check)).await;
    for o in &outcomes {
        println!("{:<14} {:<8} {:<7} {:>4}s  {}", o.hoster, o.kind, o.status, o.seconds, o.detail);
    }
    if let Ok(path) = std::env::var("BD_HOSTER_REPORT") {
        let json = serde_json::to_string_pretty(&outcomes).unwrap();
        std::fs::write(&path, json).unwrap_or_else(|e| panic!("cannot write {path}: {e}"));
    }
    let broken: Vec<&str> = outcomes.iter().filter(|o| o.status != "ok").map(|o| o.hoster.as_str()).collect();
    assert!(broken.is_empty(), "hosters that need attention: {}", broken.join(", "));
}

async fn check(entry: Entry) -> Outcome {
    let started = Instant::now();
    let url = Url::parse(&entry.url).expect("valid test link");
    let browser_only = hosters::free_mode_of(&url) == Some(Free::Browser);
    let kind = if browser_only { "check" } else { "resolve" };
    let limit = Duration::from_secs(entry.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS));
    let work = async {
        if browser_only {
            page_check(&url).await
        } else {
            resolve_and_fetch(&url).await
        }
    };
    let (status, detail) = match tokio::time::timeout(limit, work).await {
        Ok(result) => result,
        Err(_) => ("failed", format!("no answer within {} s", limit.as_secs())),
    };
    Outcome { hoster: entry.hoster, url: entry.url, kind, status, detail, seconds: started.elapsed().as_secs() }
}

/// The file page must show the file as online.
async fn page_check(url: &Url) -> (&'static str, String) {
    match hosters::check_link(url).await {
        LinkCheck::Online { name, size } => ("ok", format!("online: {}", describe(name.as_deref(), size))),
        LinkCheck::Offline(why) => ("offline", format!("the test link is offline: {why}")),
        LinkCheck::Unknown(why) => ("failed", format!("the file page could not be read: {why}")),
        LinkCheck::Error(why) => ("failed", format!("check failed: {why}")),
    }
}

/// Free mode only, then the first bytes from the file server.
async fn resolve_and_fetch(url: &Url) -> (&'static str, String) {
    let slot = Arc::new(ControlSlot::default());
    let resolved = match hosters::resolve_free(url, &slot, None, None).await {
        Ok(resolved) => resolved,
        Err(FreeError::Offline(why)) => return ("offline", format!("the test link is offline: {why}")),
        Err(FreeError::Captcha(_)) => return ("captcha", "free mode now asks for a captcha".to_owned()),
        Err(FreeError::Other(why)) => return ("failed", format!("free mode: {why}")),
    };
    match first_bytes(&resolved).await {
        Ok(got) => ("ok", format!("{} via {}", got, resolved.via)),
        Err(why) => ("failed", format!("file server: {why}")),
    }
}

/// Asks for the first 100 bytes of the resolved link. The direct link itself
/// is never printed or reported: it can carry a session token.
async fn first_bytes(resolved: &Resolved) -> Result<String, String> {
    let engine = bd_net::Engine::new().map_err(|e| e.to_string())?;
    let mut request = engine.client().get(resolved.url.clone()).header("Range", "bytes=0-99");
    for (name, value) in &resolved.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let html = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/html"));
    if html {
        return Err("a web page came back instead of the file".to_owned());
    }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Err("empty answer".to_owned());
    }
    Ok(format!("HTTP {}, {} bytes", status.as_u16(), bytes.len()))
}

fn describe(name: Option<&str>, size: Option<u64>) -> String {
    match (name, size) {
        (Some(name), Some(size)) => format!("{name}, {size} bytes"),
        (Some(name), None) => name.to_owned(),
        (None, Some(size)) => format!("{size} bytes"),
        (None, None) => "no name or size".to_owned(),
    }
}
