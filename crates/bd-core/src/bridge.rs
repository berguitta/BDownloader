//! Browser bridge: a small local endpoint for the BDownloader browser
//! extension (`extension/` in the repository).
//!
//! The main use is the captcha hand-off. When free mode meets an interactive
//! "I am not a robot" widget, BDownloader opens the hoster page in the user's
//! browser and waits here ([`Bridge::wait_for_download`]). The user passes the
//! check themselves and clicks the site's download button; the extension sees
//! the download start and sends its link to this endpoint, and the waiting
//! task goes on with BDownloader's own engine. Nothing here touches or solves
//! the captcha: the extension only reports a download the user started.
//!
//! The extension can also send links to the link grabber (context menu).
//!
//! Security:
//! - the listener binds to 127.0.0.1 and drops non-loopback peers;
//! - the `Host` header must name the loopback address (DNS rebinding);
//! - a request with an `Origin` must come from a browser extension, never
//!   from a web page;
//! - every call but `hello` and `pair` needs the token handed out when the
//!   user pairs the extension with a short code shown by the app. The token
//!   is kept in the system credential store, never in a file;
//! - wrong pairing codes are limited, and cookies are never logged.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::accounts::SecretStore;
use crate::clicknload::{OnLinks, Received};
use crate::links::extract_links;
use crate::task::Resolved;

pub const DEFAULT_PORT: u16 = 9667;
/// How long a task waits for the user to finish in the browser.
pub const BROWSER_WAIT: Duration = Duration::from_secs(10 * 60);
/// How long a pairing code stays valid.
pub const PAIRING_TTL: Duration = Duration::from_secs(120);
/// Status shown in the queue while a task waits for the browser.
pub const WAITING_STATUS: &str = "Waiting for your browser…";

const TOKEN_KEY: &str = "browser-extension-token";
const MAX_REQUEST: usize = 1024 * 1024;
const MAX_PAIR_FAILURES: u32 = 5;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Pairing code alphabet: no 0/O, 1/I/L, to type it without doubt.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// A download the user started in the browser, as the extension saw it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct BrowserDownload {
    pub url: String,
    #[serde(default)]
    pub referrer: Option<String>,
    /// The `Cookie` header the browser would send for `url`, when the user
    /// allowed the extension to read cookies.
    #[serde(default)]
    pub cookies: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
}

impl BrowserDownload {
    /// The link to download, with what the server needs to accept it.
    pub fn into_resolved(self, hoster: &str) -> Option<Resolved> {
        let url = Url::parse(&self.url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
        let mut headers = Vec::new();
        if let Some(referrer) = self.referrer.as_deref().and_then(|r| Url::parse(r).ok()) {
            headers.push(("Referer".to_owned(), referrer.to_string()));
        }
        if let Some(cookies) = self.cookies.filter(|c| !c.trim().is_empty() && !c.contains(['\r', '\n'])) {
            headers.push(("Cookie".to_owned(), cookies));
        }
        let file_name = self.file_name.filter(|n| !n.trim().is_empty());
        Some(Resolved { url, headers, file_name, via: format!("{hoster} (browser)") })
    }
}

struct Handoff {
    id: u64,
    hoster: String,
    page: Url,
    reply: Option<oneshot::Sender<BrowserDownload>>,
}

#[derive(Default)]
struct Inner {
    token: Option<String>,
    pairing: Option<(String, Instant)>,
    failures: u32,
    handoffs: Vec<Handoff>,
    next_id: u64,
}

/// Shared state between the listener, the resolver and the app.
pub struct Bridge {
    inner: Mutex<Inner>,
    secrets: Box<dyn SecretStore>,
    on_links: RwLock<Option<OnLinks>>,
    /// Listeners running (a restart briefly overlaps the old and new one).
    running: AtomicUsize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PairError {
    /// No code is waiting, or it expired.
    NoCode,
    /// Wrong code.
    Wrong,
    /// Too many wrong codes: the user must start pairing again.
    Locked,
}

impl Bridge {
    pub fn new(secrets: Box<dyn SecretStore>) -> Arc<Self> {
        let token = secrets.get(TOKEN_KEY).filter(|t| !t.is_empty());
        Arc::new(Bridge {
            inner: Mutex::new(Inner { token, ..Inner::default() }),
            secrets,
            on_links: RwLock::default(),
            running: AtomicUsize::new(0),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where links sent from the browser go (the link grabber).
    pub fn set_on_links(&self, on_links: OnLinks) {
        *self.on_links.write().unwrap_or_else(|e| e.into_inner()) = Some(on_links);
    }

    pub fn is_paired(&self) -> bool {
        self.lock().token.is_some()
    }

    /// Paired and listening: a task can wait for the browser.
    pub fn is_active(&self) -> bool {
        self.running.load(Ordering::SeqCst) > 0 && self.is_paired()
    }

    /// A new pairing code, valid for [`PAIRING_TTL`], formatted `ABCD-EFGH`.
    pub fn start_pairing(&self) -> String {
        let code = random_code();
        let mut inner = self.lock();
        inner.pairing = Some((code.clone(), Instant::now() + PAIRING_TTL));
        inner.failures = 0;
        code
    }

    /// Forgets the paired browser: its token stops working.
    pub fn unpair(&self) {
        self.lock().token = None;
        self.secrets.delete(TOKEN_KEY);
    }

    /// Trades a pairing code for a new token. Pairing again replaces the
    /// previous browser.
    pub fn pair(&self, code: &str) -> Result<String, PairError> {
        let mut inner = self.lock();
        let Some((expected, until)) = inner.pairing.clone() else { return Err(PairError::NoCode) };
        if Instant::now() > until {
            inner.pairing = None;
            return Err(PairError::NoCode);
        }
        if inner.failures >= MAX_PAIR_FAILURES {
            return Err(PairError::Locked);
        }
        if !constant_time_eq(&normalize_code(code), &normalize_code(&expected)) {
            inner.failures += 1;
            if inner.failures >= MAX_PAIR_FAILURES {
                inner.pairing = None;
                return Err(PairError::Locked);
            }
            return Err(PairError::Wrong);
        }
        let token = random_hex(32);
        inner.pairing = None;
        inner.failures = 0;
        inner.token = Some(token.clone());
        drop(inner);
        if let Err(e) = self.secrets.set(TOKEN_KEY, &token) {
            tracing::warn!(error = %e, "cannot save the browser extension token");
        }
        Ok(token)
    }

    fn authorized(&self, token: Option<&str>) -> bool {
        match (self.lock().token.as_deref(), token) {
            (Some(expected), Some(given)) => constant_time_eq(expected, given),
            _ => false,
        }
    }

    /// Hoster pages waiting for the browser: (hoster, page).
    pub fn waiting(&self) -> Vec<(String, Url)> {
        self.lock().handoffs.iter().map(|h| (h.hoster.clone(), h.page.clone())).collect()
    }

    /// Waits until the extension reports a download started from `page`,
    /// for at most `timeout`, or until `cancelled` returns true.
    pub async fn wait_for_download(
        &self,
        page: &Url,
        hoster: &str,
        timeout: Duration,
        cancelled: impl Fn() -> bool,
    ) -> Option<BrowserDownload> {
        let (reply, mut answer) = oneshot::channel();
        let id = {
            let mut inner = self.lock();
            inner.next_id += 1;
            let id = inner.next_id;
            inner.handoffs.push(Handoff { id, hoster: hoster.to_owned(), page: page.clone(), reply: Some(reply) });
            id
        };
        let deadline = tokio::time::Instant::now() + timeout;
        let result = loop {
            tokio::select! {
                got = &mut answer => break got.ok(),
                _ = tokio::time::sleep(Duration::from_millis(500)) => {
                    if cancelled() || tokio::time::Instant::now() >= deadline {
                        break None;
                    }
                }
            }
        };
        self.lock().handoffs.retain(|h| h.id != id);
        result
    }

    /// Gives a browser download to the waiting task it belongs to. False
    /// when no task waits for it: the browser then keeps the download.
    pub fn deliver(&self, download: BrowserDownload) -> bool {
        let mut inner = self.lock();
        let candidates: Vec<(&str, &Url)> = inner.handoffs.iter().map(|h| (h.hoster.as_str(), &h.page)).collect();
        let Some(index) = match_handoff(&candidates, &download.url, download.referrer.as_deref()) else {
            return false;
        };
        let handoff = inner.handoffs.remove(index);
        drop(inner);
        handoff.reply.is_some_and(|reply| reply.send(download).is_ok())
    }
}

/// Which waiting page a download belongs to: same hoster (or same site) as
/// the download link or its referrer, the page itself as referrer first,
/// then the oldest wait.
fn match_handoff(waiting: &[(&str, &Url)], url: &str, referrer: Option<&str>) -> Option<usize> {
    let url = Url::parse(url).ok()?;
    let referrer = referrer.and_then(|r| Url::parse(r).ok());
    let related = |hoster: &str, page: &Url| {
        let mut links = std::iter::once(&url).chain(referrer.as_ref());
        links.any(|link| crate::hosters::hoster_of(link) == Some(hoster) || same_site(link, page))
    };
    let exact = referrer
        .as_ref()
        .and_then(|r| waiting.iter().position(|(hoster, page)| related(hoster, page) && same_page(r, page)));
    exact.or_else(|| waiting.iter().position(|(hoster, page)| related(hoster, page)))
}

fn same_page(a: &Url, b: &Url) -> bool {
    a.host_str() == b.host_str() && a.path().trim_end_matches('/') == b.path().trim_end_matches('/')
}

/// Same registrable domain, roughly: the last two labels of the host.
fn same_site(a: &Url, b: &Url) -> bool {
    fn site(u: &Url) -> Option<String> {
        let host = u.host_str()?.to_ascii_lowercase();
        let labels: Vec<&str> = host.trim_end_matches('.').rsplit('.').take(2).collect();
        (labels.len() == 2).then(|| format!("{}.{}", labels[1], labels[0]))
    }
    site(a).is_some_and(|s| Some(s) == site(b))
}

fn normalize_code(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("system random generator");
    buf
}

fn random_hex(len: usize) -> String {
    random_bytes::<64>()[..len].iter().map(|b| format!("{b:02x}")).collect()
}

fn random_code() -> String {
    // 256 is not a multiple of the alphabet size: drop the top values to
    // keep every character equally likely.
    let limit = (256 / CODE_ALPHABET.len() * CODE_ALPHABET.len()) as u8;
    let mut chars = Vec::with_capacity(8);
    while chars.len() < 8 {
        for b in random_bytes::<16>() {
            if b < limit && chars.len() < 8 {
                chars.push(CODE_ALPHABET[b as usize % CODE_ALPHABET.len()] as char);
            }
        }
    }
    let code: String = chars.into_iter().collect();
    format!("{}-{}", &code[..4], &code[4..])
}

/// Runs until `cancel` fires. Fails if the port is taken.
pub async fn serve(bridge: Arc<Bridge>, port: u16, cancel: CancellationToken) -> std::io::Result<()> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    // After a port change the previous listener may still be closing.
    let mut attempt = 0;
    let listener = loop {
        match TcpListener::bind(address).await {
            Ok(listener) => break listener,
            Err(e) if attempt < 10 && e.kind() == std::io::ErrorKind::AddrInUse => {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(e) => return Err(e),
        }
    };
    tracing::info!(port, "browser bridge listening");
    bridge.running.fetch_add(1, Ordering::SeqCst);
    let result = loop {
        let (socket, peer) = tokio::select! {
            _ = cancel.cancelled() => break Ok(()),
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(e) => break Err(e),
            },
        };
        if !peer.ip().is_loopback() {
            continue;
        }
        let bridge = bridge.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(socket, port, &bridge).await {
                tracing::debug!(error = %e, "browser bridge request failed");
            }
        });
    };
    bridge.running.fetch_sub(1, Ordering::SeqCst);
    result
}

struct Request {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_request(socket: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let (head_end, content_length) = loop {
        let n = socket.read(&mut tmp).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]);
            let length = head
                .lines()
                .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")))
                .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if length > MAX_REQUEST {
                return Ok(None);
            }
            break (pos + 4, length);
        }
        if buf.len() > MAX_REQUEST {
            return Ok(None);
        }
    };
    while buf.len() < head_end + content_length {
        let n = socket.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let head = String::from_utf8_lossy(&buf[..head_end - 4]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or_default().split_whitespace();
    let method = first.next().unwrap_or_default().to_owned();
    let path = first.next().unwrap_or("/").split('?').next().unwrap_or("/").trim_end_matches('/').to_owned();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let body = buf[head_end..buf.len().min(head_end + content_length)].to_vec();
    Ok(Some(Request { method, path, headers, body }))
}

/// Origins allowed to call the bridge: browser extensions only.
fn extension_origin(origin: &str) -> bool {
    ["chrome-extension://", "moz-extension://", "extension://"].iter().any(|p| origin.starts_with(p))
}

fn local_host(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

async fn handle(mut socket: TcpStream, port: u16, bridge: &Bridge) -> std::io::Result<()> {
    let Ok(read) = tokio::time::timeout(READ_TIMEOUT, read_request(&mut socket)).await else { return Ok(()) };
    let Some(request) = read? else { return Ok(()) };
    let origin = request.headers.get("origin").cloned();
    let (status, body) = route(bridge, port, &request);
    let cors = match origin.as_deref() {
        Some(o) if extension_origin(o) => format!(
            "Access-Control-Allow-Origin: {o}\r\nAccess-Control-Allow-Headers: Authorization, Content-Type\r\nAccess-Control-Allow-Methods: GET, POST\r\nVary: Origin\r\n"
        ),
        _ => String::new(),
    };
    let body = body.to_string();
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\n{cors}Connection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(reply.as_bytes()).await?;
    socket.shutdown().await
}

fn route(bridge: &Bridge, port: u16, request: &Request) -> (&'static str, Value) {
    let host = request.headers.get("host").map(String::as_str).unwrap_or_default();
    if !local_host(host, port) {
        return ("403 Forbidden", json!({ "error": "host" }));
    }
    if request.headers.get("origin").is_some_and(|o| !extension_origin(o)) {
        return ("403 Forbidden", json!({ "error": "origin" }));
    }
    if request.method == "OPTIONS" {
        return ("204 No Content", Value::Null);
    }
    let token = request.headers.get("authorization").and_then(|a| a.strip_prefix("Bearer ")).map(str::trim);
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/v1/hello") => (
            "200 OK",
            json!({
                "app": "BDownloader",
                "version": env!("CARGO_PKG_VERSION"),
                "paired": bridge.authorized(token),
            }),
        ),
        ("POST", "/v1/pair") => match bridge.pair(body["code"].as_str().unwrap_or_default()) {
            Ok(token) => ("200 OK", json!({ "token": token })),
            Err(PairError::NoCode) => ("403 Forbidden", json!({ "error": "no-code" })),
            Err(PairError::Wrong) => ("403 Forbidden", json!({ "error": "wrong-code" })),
            Err(PairError::Locked) => ("403 Forbidden", json!({ "error": "locked" })),
        },
        _ if !bridge.authorized(token) => ("401 Unauthorized", json!({ "error": "token" })),
        ("GET", "/v1/status") => {
            tracing::debug!("browser extension status call");
            let waiting: Vec<Value> =
                bridge.waiting().iter().map(|(hoster, page)| json!({ "hoster": hoster, "page": page })).collect();
            ("200 OK", json!({ "waiting": waiting }))
        }
        ("POST", "/v1/handoff") => match serde_json::from_value::<BrowserDownload>(body) {
            Ok(download) => {
                // Hosts only: the full links and cookies may carry secrets.
                let host = |link: Option<&str>| {
                    link.and_then(|l| Url::parse(l).ok())
                        .and_then(|u| u.host_str().map(str::to_owned))
                        .unwrap_or_default()
                };
                let (url_host, referrer_host) = (host(Some(&download.url)), host(download.referrer.as_deref()));
                let accepted = bridge.deliver(download);
                tracing::info!(url_host, referrer_host, accepted, "browser download offered");
                ("200 OK", json!({ "accepted": accepted }))
            }
            Err(_) => ("400 Bad Request", json!({ "error": "body" })),
        },
        ("POST", "/v1/links") => {
            let text = match &body["links"] {
                Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"),
                Value::String(text) => text.clone(),
                _ => String::new(),
            };
            let links = extract_links(&text);
            let count = links.len();
            let on_links = bridge.on_links.read().unwrap_or_else(|e| e.into_inner()).clone();
            if let (Some(on_links), false) = (on_links, links.is_empty()) {
                let source = body["source"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
                on_links(Received { links, package: None, source, passwords: None, via: "BDownloader extension" });
            }
            ("200 OK", json!({ "added": count }))
        }
        _ => ("404 Not Found", json!({ "error": "not-found" })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::MemorySecrets;

    fn bridge() -> Arc<Bridge> {
        Bridge::new(Box::new(MemorySecrets::default()))
    }

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn pairing_codes_are_readable_and_random() {
        let a = random_code();
        assert_eq!(a.len(), 9);
        assert_eq!(&a[4..5], "-");
        assert!(a.chars().filter(|c| *c != '-').all(|c| CODE_ALPHABET.contains(&(c as u8))));
        assert_ne!(a, random_code());
        assert_eq!(random_hex(32).len(), 64);
    }

    #[test]
    fn pairing_trades_a_code_for_a_saved_token() {
        let b = bridge();
        assert_eq!(b.pair("ABCD-EFGH"), Err(PairError::NoCode));
        let code = b.start_pairing();
        let token = b.pair(&code.to_lowercase().replace('-', " ")).unwrap();
        assert!(b.is_paired() && b.authorized(Some(&token)));
        assert!(!b.authorized(Some("nope")) && !b.authorized(None));
        // The code is single use.
        assert_eq!(b.pair(&code), Err(PairError::NoCode));
        // The token survives a restart through the secret store.
        let saved = b.secrets.get(TOKEN_KEY).unwrap();
        assert_eq!(saved, token);
        b.unpair();
        assert!(!b.is_paired() && b.secrets.get(TOKEN_KEY).is_none());
    }

    #[test]
    fn too_many_wrong_codes_lock_pairing() {
        let b = bridge();
        let code = b.start_pairing();
        for _ in 0..MAX_PAIR_FAILURES - 1 {
            assert_eq!(b.pair("WRON-GCOD"), Err(PairError::Wrong));
        }
        assert_eq!(b.pair("WRON-GCOD"), Err(PairError::Locked));
        assert_eq!(b.pair(&code), Err(PairError::NoCode));
    }

    #[test]
    fn downloads_match_the_page_that_waits_for_them() {
        let (p1, p2) = (url("https://rapidgator.net/file/aaa/one.rar.html"), url("https://rapidgator.net/file/bbb"));
        let other = url("https://uploady.example/xyz");
        let waiting = [("Rapidgator", &p1), ("uploady.example", &other), ("Rapidgator", &p2)];
        // Referrer is the second page: exact match wins over the oldest.
        assert_eq!(
            match_handoff(&waiting, "https://pr12.rapidgator.net/dl/abc", Some("https://rapidgator.net/file/bbb/")),
            Some(2)
        );
        // Same hoster, unknown referrer: the oldest wait.
        assert_eq!(match_handoff(&waiting, "https://pr12.rapidgator.net/dl/abc", None), Some(0));
        // A site missing from the hoster table: same registrable domain.
        assert_eq!(match_handoff(&waiting, "https://s3.uploady.example/f.zip", None), Some(1));
        // A CDN link, the hoster page as referrer.
        assert_eq!(
            match_handoff(&waiting, "https://cdn.example.net/f", Some("https://www.uploady.example/xyz")),
            Some(1)
        );
        // Nothing related.
        assert_eq!(match_handoff(&waiting, "https://elsewhere.example.org/f", None), None);
        assert_eq!(match_handoff(&waiting, "not a url", None), None);
    }

    #[test]
    fn browser_downloads_become_resolved_links() {
        let d = BrowserDownload {
            url: "https://dl.example/f.zip".into(),
            referrer: Some("https://host.example/page".into()),
            cookies: Some("a=1; b=2".into()),
            file_name: Some("f.zip".into()),
        };
        let r = d.into_resolved("Host").unwrap();
        assert_eq!(r.url.as_str(), "https://dl.example/f.zip");
        assert_eq!(r.file_name.as_deref(), Some("f.zip"));
        assert!(r.headers.contains(&("Cookie".into(), "a=1; b=2".into())));
        assert!(r.headers.iter().any(|(k, _)| k == "Referer"));
        assert_eq!(r.via, "Host (browser)");
        // Header injection and other schemes are refused.
        let bad = BrowserDownload { cookies: Some("a=1\r\nX: y".into()), ..d_url("https://dl.example/f") };
        assert!(bad.into_resolved("Host").unwrap().headers.is_empty());
        assert!(d_url("file:///C:/x").into_resolved("Host").is_none());
    }

    fn d_url(u: &str) -> BrowserDownload {
        BrowserDownload { url: u.into(), ..BrowserDownload::default() }
    }

    #[tokio::test]
    async fn waits_until_the_browser_delivers() {
        let b = bridge();
        let page = url("https://rapidgator.net/file/aaa");
        let waiter = {
            let (b, page) = (b.clone(), page.clone());
            tokio::spawn(
                async move { b.wait_for_download(&page, "Rapidgator", Duration::from_secs(5), || false).await },
            )
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(b.waiting().len(), 1);
        assert!(!b.deliver(d_url("https://elsewhere.example.org/f")));
        assert!(b.deliver(BrowserDownload { referrer: Some(page.to_string()), ..d_url("https://cdn.example.net/f") }));
        let got = waiter.await.unwrap().unwrap();
        assert_eq!(got.url, "https://cdn.example.net/f");
        assert!(b.waiting().is_empty());
        // Cancelled waits end and leave nothing behind.
        let none = b.wait_for_download(&page, "Rapidgator", Duration::from_secs(5), || true).await;
        assert!(none.is_none() && b.waiting().is_empty());
    }

    #[tokio::test]
    async fn serves_only_paired_extensions() {
        let b = bridge();
        let received = Arc::new(Mutex::new(Vec::new()));
        let sink = received.clone();
        b.set_on_links(Arc::new(move |r| sink.lock().unwrap().push(r)));
        let cancel = CancellationToken::new();
        let port = 19667;
        tokio::spawn(serve(b.clone(), port, cancel.clone()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(b.is_active() == b.is_paired());

        let base = format!("http://127.0.0.1:{port}");
        let ext = "chrome-extension://abcdefghijklmnop";
        let client = reqwest::Client::new();
        let hello: Value = client.get(format!("{base}/v1/hello")).send().await.unwrap().json().await.unwrap();
        assert_eq!(hello["app"], "BDownloader");
        assert_eq!(hello["paired"], false);

        // A web page cannot call the bridge, even with a code.
        let code = b.start_pairing();
        let web = client
            .post(format!("{base}/v1/pair"))
            .header("Origin", "https://evil.example")
            .json(&json!({ "code": code }))
            .send()
            .await
            .unwrap();
        assert_eq!(web.status(), 403);
        assert!(web.headers().get("access-control-allow-origin").is_none());

        let paired: Value = client
            .post(format!("{base}/v1/pair"))
            .header("Origin", ext)
            .json(&json!({ "code": code }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let token = paired["token"].as_str().unwrap().to_owned();
        assert!(b.is_active());

        let unauthorized = client.get(format!("{base}/v1/status")).header("Origin", ext).send().await.unwrap();
        assert_eq!(unauthorized.status(), 401);

        // DNS rebinding: a foreign Host header is refused.
        let rebind = client
            .get(format!("{base}/v1/status"))
            .header("Host", "attacker.example")
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(rebind.status(), 403);

        let added: Value = client
            .post(format!("{base}/v1/links"))
            .header("Origin", ext)
            .bearer_auth(&token)
            .json(&json!({ "links": ["https://a.example/x.zip", "nope"], "source": "https://a.example/" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(added["added"], 1);
        assert_eq!(received.lock().unwrap()[0].via, "BDownloader extension");

        let handoff: Value = client
            .post(format!("{base}/v1/handoff"))
            .header("Origin", ext)
            .bearer_auth(&token)
            .json(&json!({ "url": "https://dl.example/f.zip" }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(handoff["accepted"], false);
        cancel.cancel();
    }
}
