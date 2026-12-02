//! Update check: asks GitHub Releases for the latest published version of
//! BDownloader and compares it with the running one.
//!
//! Nothing is downloaded or installed here. The app shows the release notes
//! and opens the installer (or the portable zip) in the browser, so the user
//! always decides. Drafts and pre-releases are never offered: GitHub's
//! "latest release" endpoint skips them.

use std::cmp::Ordering;
use std::fmt;

use serde_json::Value;

/// `owner/name` of the repository whose releases are checked.
pub const REPOSITORY: &str = "berguitta/BDownloader";

/// Page listing every release, opened when a release has no matching file.
pub const RELEASES_PAGE: &str = "https://github.com/berguitta/BDownloader/releases";

/// A Semantic Versioning number: `1.2.3`, `v1.2.3`, `1.2.3-beta.1`.
/// Build metadata (`+…`) is ignored, as SemVer says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// Pre-release identifiers (`beta.1`), empty for a normal release.
    pub pre: String,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let text = text.split_once('+').map_or(text, |(core, _)| core);
        let (core, pre) = text.split_once('-').unwrap_or((text, ""));
        let mut numbers = core.split('.').map(|n| {
            // No leading zeros, as SemVer says; "0" itself is fine.
            if n.is_empty() || (n.len() > 1 && n.starts_with('0')) || !n.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                n.parse::<u64>().ok()
            }
        });
        let version =
            Self { major: numbers.next()??, minor: numbers.next()??, patch: numbers.next()??, pre: pre.to_owned() };
        if numbers.next().is_some() || (text.contains('-') && pre.split('.').any(str::is_empty)) {
            return None;
        }
        Some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| compare_pre(&self.pre, &other.pre))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// SemVer pre-release precedence: a normal release is newer than any of its
/// pre-releases; identifiers compare one by one, numbers numerically and
/// before words; more identifiers win when all others are equal.
fn compare_pre(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// The latest published release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// Release notes as plain text (see [`plain_notes`]).
    pub notes: String,
    /// The release page on GitHub.
    pub page: String,
    /// Publication date, `YYYY-MM-DD`.
    pub published: String,
    /// The Windows installer (`.msi`).
    pub installer: Option<Asset>,
    /// The portable copy (`…portable….zip`).
    pub portable: Option<Asset>,
}

impl Release {
    /// Reads one release of the GitHub REST API. Drafts, pre-releases and
    /// tags that are not a version are left out.
    pub fn from_json(value: &Value) -> Option<Self> {
        if value["draft"].as_bool() == Some(true) || value["prerelease"].as_bool() == Some(true) {
            return None;
        }
        let tag = value["tag_name"].as_str()?.to_owned();
        let version = Version::parse(&tag)?;
        if !version.pre.is_empty() {
            return None;
        }
        let assets: Vec<Asset> = value["assets"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|a| {
                        Some(Asset {
                            name: a["name"].as_str()?.to_owned(),
                            url: a["browser_download_url"].as_str().filter(|u| u.starts_with("https://"))?.to_owned(),
                            size: a["size"].as_u64().unwrap_or(0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let lower = |a: &Asset| a.name.to_ascii_lowercase();
        let installer = assets.iter().find(|a| lower(a).ends_with(".msi")).cloned();
        let portable = assets
            .iter()
            .find(|a| lower(a).ends_with(".zip") && lower(a).contains("portable"))
            .or_else(|| assets.iter().find(|a| lower(a).ends_with(".zip")))
            .cloned();
        let page = value["html_url"]
            .as_str()
            .filter(|u| u.starts_with("https://github.com/"))
            .map_or_else(|| RELEASES_PAGE.to_owned(), str::to_owned);
        Some(Self {
            version,
            tag,
            notes: plain_notes(value["body"].as_str().unwrap_or_default()),
            page,
            published: value["published_at"].as_str().unwrap_or_default().chars().take(10).collect(),
            installer,
            portable,
        })
    }

    /// Whether this release is newer than the running `current` version.
    pub fn is_newer_than(&self, current: &str) -> bool {
        Version::parse(current).is_none_or(|current| self.version > current)
    }

    /// What to download: the portable zip for a portable copy, otherwise
    /// the installer; the release page when the file is missing.
    pub fn download_url(&self, portable: bool) -> &str {
        let asset = if portable { &self.portable } else { &self.installer };
        asset.as_ref().map_or(self.page.as_str(), |a| a.url.as_str())
    }
}

/// Turns Markdown release notes (a `CHANGELOG.md` section) into plain text
/// for the app: headings lose their `#`, list items get a bullet, links keep
/// their text, `**`, `__` and backticks go away, and blank lines collapse.
pub fn plain_notes(markdown: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for raw in markdown.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        let text = if let Some(heading) = trimmed.strip_prefix('#') {
            heading.trim_start_matches('#').trim().to_owned()
        } else if let Some(item) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            let indent = if line.len() - trimmed.len() >= 2 { "    " } else { "" };
            format!("{indent}• {item}")
        } else if line.starts_with("  ") && !trimmed.is_empty() && out.last().is_some_and(|l| !l.is_empty()) {
            // Continuation of a wrapped list item.
            let last = out.pop().unwrap_or_default();
            out.push(format!("{last} {}", strip_inline(trimmed)));
            continue;
        } else {
            trimmed.to_owned()
        };
        let text = strip_inline(&text);
        if text.is_empty() && out.last().is_none_or(String::is_empty) {
            continue;
        }
        out.push(text);
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out.join("\n")
}

/// `[text](url)` → `text`, and drops `**`, `__` and backticks.
fn strip_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|close| {
            let target = &after[close + 2..];
            target.find(')').map(|end| (&after[..close], &target[end + 1..]))
        });
        match link {
            Some((label, tail)) => {
                out.push_str(&rest[..open]);
                out.push_str(label);
                rest = tail;
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

/// Asks GitHub for the latest published release. `Ok(None)` when the
/// repository has no release yet.
pub async fn latest(client: &reqwest::Client) -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header(reqwest::header::USER_AGENT, concat!("BDownloader/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(format!("GitHub: HTTP {}", status.as_u16()));
    }
    let value: Value = response.json().await.map_err(|e| e.to_string())?;
    Ok(Release::from_json(&value))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|| panic!("valid version: {text}"))
    }

    #[test]
    fn parses_versions() {
        assert_eq!(v("1.2.3"), Version { major: 1, minor: 2, patch: 3, pre: String::new() });
        assert_eq!(v("v0.10.0").minor, 10);
        assert_eq!(v("V2.0.0+build.7").to_string(), "2.0.0");
        assert_eq!(v("1.0.0-beta.2").pre, "beta.2");
        for bad in ["", "1", "1.2", "1.2.3.4", "01.2.3", "1.x.3", "v", "1.2.3-", "1.2.3-a..b", " -1.2.3"] {
            assert!(Version::parse(bad).is_none(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn orders_versions_like_semver() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "1.10.0",
            "2.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(v("1.0.0+a").cmp(&v("1.0.0+b")), Ordering::Equal);
    }

    fn sample() -> Value {
        json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/berguitta/BDownloader/releases/tag/v0.2.0",
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-24T10:00:00Z",
            "body": "### Added\n\n- Update check\n",
            "assets": [
                { "name": "SHA256SUMS.txt", "size": 300, "browser_download_url": "https://github.com/x/SHA256SUMS.txt" },
                { "name": "BDownloader-0.2.0-x64-portable.zip", "size": 9, "browser_download_url": "https://github.com/x/p.zip" },
                { "name": "BDownloader-0.2.0-x64.msi", "size": 8, "browser_download_url": "https://github.com/x/i.msi" }
            ]
        })
    }

    #[test]
    fn reads_a_release() {
        let release = Release::from_json(&sample()).expect("release");
        assert_eq!(release.version, v("0.2.0"));
        assert_eq!(release.published, "2026-12-24");
        assert_eq!(release.notes, "Added\n\n• Update check");
        assert_eq!(release.download_url(false), "https://github.com/x/i.msi");
        assert_eq!(release.download_url(true), "https://github.com/x/p.zip");
        assert!(release.is_newer_than("0.1.0"));
        assert!(release.is_newer_than("0.2.0-rc.1"));
        assert!(!release.is_newer_than("0.2.0"));
        assert!(!release.is_newer_than("0.3.0"));
    }

    #[test]
    fn skips_drafts_prereleases_and_odd_tags() {
        for (key, value) in [("draft", json!(true)), ("prerelease", json!(true)), ("tag_name", json!("v0.3.0-beta.1"))]
        {
            let mut release = sample();
            release[key] = value;
            assert!(Release::from_json(&release).is_none(), "{key}");
        }
        let mut release = sample();
        release["tag_name"] = json!("nightly");
        assert!(Release::from_json(&release).is_none());
    }

    #[test]
    fn falls_back_to_the_release_page() {
        let mut release = sample();
        release["assets"] = json!([{ "name": "a.msi", "browser_download_url": "http://insecure/a.msi" }]);
        let release = Release::from_json(&release).expect("release");
        assert_eq!(release.installer, None);
        assert_eq!(release.download_url(false), release.page);

        let mut odd = sample();
        odd["html_url"] = json!("https://example.com/phish");
        assert_eq!(Release::from_json(&odd).expect("release").page, RELEASES_PAGE);
    }

    #[test]
    fn notes_become_plain_text() {
        let markdown = "## [0.2.0] - 2026-12-24\n\n### Added\n\n- **Update check** against\n  [GitHub Releases](https://github.com), shown in `Settings`.\n  - Nested item\n\n\n### Fixed\n\n* A [bracket] stays\n";
        assert_eq!(
            plain_notes(markdown),
            "[0.2.0] - 2026-12-24\n\nAdded\n\n• Update check against GitHub Releases, shown in Settings.\n    • Nested item\n\nFixed\n\n• A [bracket] stays"
        );
    }
}
