//! Public IP address and its country, shown in the status bar so the user
//! can check at a glance which address download sites see (for example that
//! a VPN is on).
//!
//! Two services are asked, in this order, and nothing else:
//!
//! 1. Cloudflare's trace page, `https://one.one.one.one/cdn-cgi/trace`: plain
//!    `key=value` lines with `ip=` and `loc=` (the country). No account or
//!    key, run by the same network as the 1.1.1.1 resolver.
//! 2. [country.is](https://country.is), an open-source service that answers
//!    `{"ip": "…", "country": "CH"}`. Used only when Cloudflare cannot be
//!    reached.
//!
//! The request carries nothing but what any HTTPS request carries (the
//! address itself and BDownloader's user agent). It goes through the
//! download engine's client, so it follows the proxy and secure DNS
//! settings: the address shown is the one downloads use.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use std::time::Duration;

use serde_json::Value;

/// Cloudflare's trace page, asked first.
pub const CLOUDFLARE_TRACE: &str = "https://one.one.one.one/cdn-cgi/trace";

/// country.is, asked when Cloudflare fails.
pub const COUNTRY_IS: &str = "https://api.country.is/";

/// Time allowed to each service.
const TIMEOUT: Duration = Duration::from_secs(8);

/// The public address and, when known, its country.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicIp {
    pub ip: IpAddr,
    /// ISO 3166-1 alpha-2 code in capitals (`CH`), `None` when unknown.
    pub country: Option<String>,
    /// Name of the service that answered, for the tooltip.
    pub source: &'static str,
}

/// Asks Cloudflare, then country.is. The error names the last failure.
pub async fn lookup(client: &reqwest::Client) -> Result<PublicIp, String> {
    let cloudflare = fetch(client, CLOUDFLARE_TRACE)
        .await
        .and_then(|text| parse_trace(&text).ok_or_else(|| "unexpected answer from Cloudflare".to_owned()));
    let error = match cloudflare {
        Ok(found) => return Ok(found),
        Err(e) => e,
    };
    tracing::debug!(error = %error, "Cloudflare trace failed, trying country.is");
    fetch(client, COUNTRY_IS)
        .await
        .and_then(|text| parse_country_is(&text).ok_or_else(|| "unexpected answer from country.is".to_owned()))
}

async fn fetch(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let response = client.get(url).timeout(TIMEOUT).send().await.map_err(|e| e.to_string())?;
    let response = response.error_for_status().map_err(|e| e.to_string())?;
    response.text().await.map_err(|e| e.to_string())
}

/// Reads Cloudflare's `key=value` trace page.
pub fn parse_trace(text: &str) -> Option<PublicIp> {
    let value =
        |key: &str| text.lines().find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('=').map(str::trim));
    let ip = value("ip")?.parse().ok()?;
    Some(PublicIp { ip, country: value("loc").and_then(country_code), source: "Cloudflare" })
}

/// Reads country.is' JSON answer.
pub fn parse_country_is(text: &str) -> Option<PublicIp> {
    let json: Value = serde_json::from_str(text).ok()?;
    let ip = json.get("ip")?.as_str()?.trim().parse().ok()?;
    Some(PublicIp {
        ip,
        country: json.get("country").and_then(Value::as_str).and_then(country_code),
        source: "country.is",
    })
}

/// Two ASCII letters, in capitals. `XX` (unknown) and codes with digits,
/// such as Cloudflare's `T1` for Tor, give `None`.
pub fn country_code(text: &str) -> Option<String> {
    let code = text.trim().to_ascii_uppercase();
    (code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase()) && code != "XX").then_some(code)
}

/// Local address of the route to the internet, or `None` without a
/// network. It changes when a VPN connects or the computer changes network,
/// which is the cue to look the public address up again.
///
/// Connecting a UDP socket only picks a route: no packet is sent.
pub fn local_route() -> Option<IpAddr> {
    let probe = |bind: IpAddr, target: IpAddr| {
        let socket = UdpSocket::bind((bind, 0)).ok()?;
        socket.connect((target, 53)).ok()?;
        socket.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified())
    };
    probe(Ipv4Addr::UNSPECIFIED.into(), Ipv4Addr::new(1, 1, 1, 1).into()).or_else(|| {
        probe(Ipv6Addr::UNSPECIFIED.into(), Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111).into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cloudflare_trace() {
        let text = "fl=1f1\nh=one.one.one.one\nip=203.0.113.7\nts=1.2\nloc=CH\ntls=TLSv1.3\nwarp=off\n";
        let found = parse_trace(text).unwrap();
        assert_eq!(found.ip, "203.0.113.7".parse::<IpAddr>().unwrap());
        assert_eq!(found.country.as_deref(), Some("CH"));
        assert_eq!(found.source, "Cloudflare");
    }

    #[test]
    fn reads_ipv6_and_unknown_country() {
        let found = parse_trace("ip=2001:db8::1\r\nloc=XX\r\n").unwrap();
        assert_eq!(found.ip, "2001:db8::1".parse::<IpAddr>().unwrap());
        assert_eq!(found.country, None);
        assert_eq!(parse_trace("ip=198.51.100.2\nloc=T1\n").unwrap().country, None);
    }

    #[test]
    fn rejects_pages_without_an_address() {
        assert_eq!(parse_trace("<html>blocked</html>"), None);
        assert_eq!(parse_trace("ip=not-an-ip\nloc=CH"), None);
        // `ipx=` is another key, not `ip=`.
        assert_eq!(parse_trace("ipx=203.0.113.7"), None);
    }

    #[test]
    fn reads_country_is() {
        let found = parse_country_is(r#"{"ip":"203.0.113.7","country":"de"}"#).unwrap();
        assert_eq!(found.ip, "203.0.113.7".parse::<IpAddr>().unwrap());
        assert_eq!(found.country.as_deref(), Some("DE"));
        assert_eq!(found.source, "country.is");
        assert_eq!(parse_country_is(r#"{"ip":"203.0.113.7"}"#).unwrap().country, None);
        assert_eq!(parse_country_is(r#"{"error":"x"}"#), None);
        assert_eq!(parse_country_is("not json"), None);
    }

    #[test]
    fn country_codes() {
        assert_eq!(country_code(" fr ").as_deref(), Some("FR"));
        assert_eq!(country_code("XX"), None);
        assert_eq!(country_code("T1"), None);
        assert_eq!(country_code("CHE"), None);
        assert_eq!(country_code(""), None);
    }
}
